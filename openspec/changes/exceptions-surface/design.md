# Design: exceptions-surface

## Context

**Baseline.** Originally drafted at `74b9b872` (2026-11-20); reconciled against `main` at `ae7f6961` (2026-11-29), after `state-objects` (D-026), `rust-packages` (D-027), `count-optimizer` (D-028), `kotlin-collections` (D-029) and `shared-function-values` Group 2 step 2. What exists (`crates/prism-runtime/src/errors.rs`, `panic.rs`, D-018): a raised error is an object of the runtime's descriptor `prism::RuntimeError` holding a kind (`PanicKind`, 28 variants up to `RustPanic = 33`), the location record that raised it and a detail (a static text, two words, or a retained string); its message is formatted only when it is reported. A raise unwinds over the frames' shadow records to the nearest protected call, an assembly trampoline of 44 instructions, which returns the error as an `ErrorWord` owned by whoever handles it. The runtime's boundaries (the program's entry, an event handler, a composable, a side effect, a measurement, a posted callback) report it and go on; the program exits with 101 if anything was reported. `IndexOutOfBounds`, `NoSuchElement`, `ConcurrentModification`, `UnsupportedOperation`, `IllegalState`, `IllegalArgument` (string-bearing form), `NoWhenBranchMatched` and `RustPanic` already format Kotlin's class names and messages (still prefixed with `panic: ` until Task 5.1); older errors (`DivisionByZero`, `ClassCast`, `UninitializedProperty`, `NumberFormat`, `StringIndexOutOfRange`, `StringRangeOutOfRange`, `IllegalArgument` negative-count) still use pre-Kotlin texts until Task 5.1. Under `count-optimizer` (D-028), parameters and receivers are lent by default while constructors and `#init` own their parameters (`OwnedParameters`), and shadow frames record only owned values. Every class constructor already receives its call's `Location` (`creation_site`) as a hidden last `@TrackCaller` parameter (`crates/prism-mir/src/build/mod.rs`). Word `equals`/`hashCode`/`toString` overrides dispatch through class-table adapters behind protected calls (`crates/prism-codegen/src/adapters.rs`, `crates/prism-runtime/src/pending.rs`). Nothing in a signature or an ABI hash says a function may raise. The grammar has no `throw` and no `try`.

D-018 on this packet: "A `try` body is outlined into a local function called through a protected call; `catch` and `finally` are ordinary code after it."

## Goals / Non-Goals

**Goals.** Kotlin's `throw` and `try` to the letter, including what `finally` does to a `return`. The runtime's errors catchable as Kotlin's classes. No cost for a function that neither throws nor tries, and none at start-up for a program that handles nothing.

**Non-Goals.** A call trace (`stackTraceToString`, `printStackTrace` beyond the first line and the location); `Result` and `runCatching`; coroutine cancellation; `suppressed` exceptions; checked exceptions (Kotlin has none); making a stack overflow or the memory ceiling catchable (they stay fatal).

## Decisions

### D1. The classes are the library's

`/prism/core/exceptions` declares `open class Throwable(message: String? = null, cause: Throwable? = null)` with `message`, `cause` and Kotlin's `toString()` (`<class name>: <message>`, the class name alone without one), then `Exception`, `RuntimeException`, `Error` and the subclasses Kotlin code names: `IllegalArgumentException`, `IllegalStateException`, `IndexOutOfBoundsException`, `NullPointerException`, `ClassCastException`, `ArithmeticException`, `NoSuchElementException`, `ConcurrentModificationException`, `UnsupportedOperationException`, `NumberFormatException`, `UninitializedPropertyAccessException`, `NotImplementedError`, `AssertionError`, each with Kotlin's constructors and parent. A program declares its own under any of them. The file is imported like any other (`import /prism/core/exceptions`); an unresolved exception name gets the import in its help. One file, since the hierarchy is one concept and about sixty lines.

A `Throwable` records where it was constructed, the location of the outermost constructor call as written, which is what a report prints after the first line. Kotlin records its trace at construction too. Concretely, `Throwable` stores `internal var location: Long` right after `message` and `cause` (pinned by `prism_object::ThrowableContents` like `ArrayListContents`). When `ObjectAllocate` allocates any class whose superclass chain reaches `/prism/core/exceptions::Throwable`, codegen writes `creation_site` into `[object + THROWABLE_LOCATION_OFFSET]` (zero cost for non-`Throwable` classes), and `Throwable#init` preserves it via `prism_rt_throwable_location(this)`. D4's factory sets `e.location` directly from the `RuntimeError` record.

`Throwable.toString()` formats `<simple class name>: <message>` (or `<simple class name>` when `message == null`) dynamically from the object's descriptor via `prism_rt_simple_class_name(this)`. `NoWhenBranchMatched` and `RustPanic` stay as runtime kinds until Group 3 / `rust-data-and-errors`.

### D2. `throw`

`throw e` is an expression of type `Nothing` whose operand's type is a non-null subtype of `/prism/core/exceptions::Throwable`; anything else is `E4050` (`NotAThrowable`). Under counted MIR (D-028), `throw` takes an owned reference to `e` (retaining lent parameters/stable places or moving owned locals) and passes it directly to `prism_rt_throw(object)`, which unwinds with that object reference as the `ErrorWord` (zero wrapper allocation). Code after it is unreachable, with the flow facts that follow (`val x = y ?: throw …`).

*Compile time:* one call.

### D3. `try` is an outlined body behind a protected call

The body of a `try` becomes a local function of its enclosing body, a borrowing closure over the frame (it reads and writes the enclosing locals in place and allocates nothing), called through the protected call. It returns how it ended: normally, with the block's value in a slot of the frame, or by one of the exits written inside it (`return` with its value, `break` or `continue` of an enclosing loop), which the code after the call performs. A raise inside it, at any depth of calls, returns from the protected call with the error.

Then, in the enclosing body, as ordinary code: each `catch (e: T)` in order tests the error against `T` (D4); the first match binds `e` and runs; with no match the error is raised again, unchanged. A `try` is an expression whose type joins its block's and its catches' types.

With a `finally`, the `try` and its catches together are outlined once more, so that the `finally` block runs after them however they ended: normally, by an exit, or by a raise from the body or from a catch. Then the pending exit or error is performed, unless the `finally` block itself exits or throws, which wins, as in Kotlin.

*Compile time:* one more function per `try` (two with `finally`), each small; a body without `try` is lowered as before.

### D4. A run-time error is a class without being an object until someone looks

The runtime keeps raising its record: nothing is constructed, the library file is not needed, a program without handlers pays nothing. A fixed table in the runtime gives each kind the name of its class and of its ancestors (`IndexOutOfBounds`: `IndexOutOfBoundsException`, `RuntimeException`, `Exception`, `Throwable`).

- **Matching.** A `catch (e: T)` tests a thrown object by its class, as `is` does. It tests a runtime record by asking the runtime whether the kind's class is `T` or under it, by the type id of `T` (ids come from names, D-019). No object is made to answer.
- **Binding.** When a clause matches a record, the handler replaces it by the object the library's factory makes for that kind: the same class, the message Kotlin gives, the location the record held. A catch names a class of the file, so the file is linked wherever this can happen.
- **Uncaught.** A record that reaches a boundary is reported from the record, as today.

So `e is IndexOutOfBoundsException`, `e.message` and a rethrown `e` behave as Kotlin's, and the cost of an object is paid by the handler that wanted one.

### D5. Messages and reports are Kotlin's

Every report's first line is `<class>: <message>`, the text of `toString()`. For a thrown object (any `ErrorWord` whose descriptor is not `ERROR_DESCRIPTOR`), `report_text` invokes slot 2 (`toString()`) of its class table behind `protected_call1` with a re-entrant `REPORTING` guard; if `toString()` raises a catchable error, that error is released and the report falls back to the thrown object's simple class name (if `toString()` overflows the stack or reporting recurses, the error stays fatal per D6). While `WALKING` is active (a fatal error raised during unwind), `report_text` formats from the descriptor's simple name and `ThrowableContents.message` without running user code. The runtime's older `RuntimeError` messages take Kotlin's form in Task 5.1: `ArithmeticException: / by zero`, `NullPointerException`, `ClassCastException: <a> cannot be cast to <b>`, `UninitializedPropertyAccessException: …` (keeping `panic: ` on `RuntimeError` until Task 5.1 edits the existing `execution` snapshots in place). The second line is the location, and the boundary's line and the exit status are unchanged.

### D6. What stays fatal

Running out of stack, the memory ceiling (`PRISM_MEMORY_LIMIT_MB`, exit 137), `OutOfMemory`, an error inside the runtime's own reporting (`REPORTING` recursion), and a thread that runs Prism code without the role (`THREAD_MESSAGE`, D-018). They end the program as today (stack overflow still unwinds to runtime boundaries such as event handlers as `execution` specifies, and stays fatal in glue and in `main`) and no `catch` sees them, `catch (e: Throwable)` included. The spec says so, because on the JVM a `StackOverflowError` can be caught.

### D7. The helpers

`/prism/core/preconditions`: `require(value) { message }`, `requireNotNull`, `check`, `checkNotNull`, `error(message)`, `TODO()`, with Kotlin's exceptions and default messages (`Failed requirement.`, `Check failed.`, `Required value was null.`, `An operation is not implemented.`), and the facts they give the flow analysis through the library's `@Asserts`. `use` on a closeable resource, written with `try` and `finally`.

### D8. A composable call inside a `try` is rejected

As Compose's compiler rejects it: the outlined body would need the composer and its groups across the protected call. The error says to compute the value outside, or to catch inside a non-composable function.

### D9. Bounds

Measured on release builds (`aarch64-apple-darwin`, `crates/prism-cli/tests/exception_timing.rs`, `compile_timing.rs`, `cold_start_timing.rs`, `app_frame_timing.rs`, 2026-12-01):

| What | Bound | Measured (release) | Status |
|---|---|---|---|
| A function with no `try` and no `throw` | the instructions and the compile-time figures it has today; no `compile_timing` shape heavier | 0 instruction-growth misses across all 129 `compile_timing` shapes; 9/10 construct records within −1.23%..+0.76% (`statements` +0.43%, `while-loop` −1.23%, `range-loop` −0.71%, `array-list-loop` +0.52%, `list-loop` +0.40%, `class-list-loop` +0.44%, `string-list-loop` +0.27%, `class-objects` −0.61%, `many-composables` +0.76%); `many-closures` +20.83% pre-existing from `shared-function-values` Group 4 | Met |
| A program with no `catch` | `/prism/core/exceptions` not linked; cold start equal | `/prism/core/exceptions` not linked for plain (`false`) or `try`/`finally` without `catch` (`false`); `cold_start_timing`: `println` 43.1 M (bound 45.0 M), `map-set` 239.2 M (bound 250.0 M); `todo` 211.8 M (pre-existing `main` miss above 207.0 M); `exception_timing`: plain 46.4 M vs `try`/`finally` 46.9 M | Met |
| A `try` whose body does not raise | one protected call (44 instructions) and 12 more (56 instructions/iter, 0 allocs) | **+71.1 insns/iter** (+3.82 ns/iter, total 95.1 vs baseline 24.0), **0 extra allocs** (`exception_try_no_raise` vs `exception_try_no_raise_baseline`, 10 M iters, 9 runs) | **Missed (+15.1 insns; 0 allocs met)** — see note below |
| `throw` of an object caught one frame up | one allocation, the unwind of one frame, one class test: 150 instructions over the allocation | **+116.2 insns/iter** over allocation baseline (+9.39 ns/iter, total 704.7 vs alloc baseline 588.5), identical allocations (1,000 vs 1,000 for 1,000 iters) | Met (−33.8 insns under bound) |
| A runtime error caught and not bound to a name that is read | no object made | **0 exception objects allocated** (`materializeRuntimeError` absent from CLIF IR; 10,000 allocs for 10,000 iters = 1.0 `RuntimeError` record/iter at 378.6 insns/iter vs 30,000 allocs = 3.0/iter at 1,566.8 insns/iter when reading `e.message`, 4.1× faster) | Met |
| `compile_timing`: a new shape `try-blocks` | linear in every stage | `type` x3.43 insns (x3.50 time), `mir` x4.00 insns (x4.44 time), `borrow` x4.00 insns (x4.14 time), `lower` x4.00 insns (x4.16 time), `clif` x4.00 insns (x4.04 time) per x4 (`256 → 1024 → 4096`); 0 misses | Met |

**Why the non-raising `try` row measures +71.1 insns instead of ≤ 56 (bound kept intact):** D9's estimate took `error_timing`'s `PROTECTED` figure (44 instructions, which cancels out the callee's prologue/stack-check/epilogue because its baseline calls the same function) and added 12 instructions for caller setup. Under D3's outlining in Cranelift JIT, `try { work(acc) }` introduces an additional JIT function `main#try0` that the baseline `work(acc)` does not call: 37 instructions in `prism_rt_protected_call1` + ~10 instructions for JIT 64-bit address materialization (`prism_rt_protected_call1`, `#try0#slot`) and `cbnz` + ~15 instructions for `#try0`'s own prologue, epilogue, and `prism_rt_stack_limit` stack check (required for stack overflow and `--inject-error` inside `try` bodies) + ~9 instructions for packing/dereferencing the 2-pointer stack env `[&acc, &result]` = 71.1 instructions (+3.82 ns/iter, 0 heap allocations).

**Verification against Kotlin 2.1.10 and error injection (Group 6, 2026-12-01):**
- **Offline Kotlin 2.1.10 differential (`crates/prism-cli/tests/exception_programs.rs`):** 2,000 generated seeds (`1..=2000`: 1,500 returning normally + 500 ending with uncaught exceptions across `throw`, multi-`catch` hierarchy matching, user subclasses, `finally` overrides, nested 2–3 deep `try`/`catch`/`finally`, `return`/`break`/`continue` exits, runtime errors, `/prism/core/preconditions`, and `Closeable.use`) compiled and run offline against Kotlin 2.1.10 (`K2JVMCompiler` + JDK 21) and against `prism run --check-allocations` in both default and `PRISM_COUNTS=naive` count modes: **2,000/2,000 matched** across all **46,207 stdout lines** and all **500 uncaught `<Class>: <message>` reports**, with **0 leaks**, **0 double-frees**, and **0 discrepancies**.
- **Error injection (`PRISM_COUNTS_SAMPLE=all PRISM_INJECT=all`):** all **48/48 `exceptions/` fixtures** (35 executable cases, 3,234 injected runs) and all **3/3 `preconditions` fixtures** (324 injected runs) passed with 0 leaks, 0 double-frees, and 0 internal errors. Dedicated test `error_injection_inside_try_catch_finally_and_materialize` verified all **43/43 entries × 2 count modes** across `try`, `catch` (including `materializeRuntimeError`), `finally`, and `Closeable.use` (20 injections caught inside `try`, 21 unwound cleanly uncaught, 2 inside `close()` superseded by the block's exception; 0 leaks).

### D10. Staging

1. Deltas. 2. The classes and `throw`; reports through `toString()`. 3. `try` and `catch`: outlining with exits, matching, binding (D3, D4). 4. `finally`, and the exits and raises through it. 5. Messages (D5) and the helpers (D7). 6. A generator of programs that throw and catch at every boundary and exit, compared with Kotlin run offline; error injection inside `try` bodies. 7. Measurements.

## Risks / Trade-offs

- **The exits of an outlined body** are where this can go wrong: a `return` inside a `try` inside a loop inside a `finally`. D10's generator against Kotlin is the guard, with the fixtures' injection.
- **No call trace.** A report shows where the exception was made and where it was caught by the runtime, not the calls between. The shadow frames could give a partial trace later.
- **An import for `Exception`.** Kotlin has it in scope everywhere. Kept explicit, as `println` is; see the open question.

## What a reviewer should attack

1. Every exit out of a `try`, a `catch` and a `finally`, nested, against Kotlin's result, values and order of side effects.
2. Ownership of the error across match, bind, rethrow and a `finally` that throws: under the allocation check nothing leaks and nothing is released twice.
3. D4: a record matched by an ancestor, by a user's subclass of the kind's class (never), and bound in a program whose library file is linked only through that catch.
4. A raise in a `toString()` during a report; an exception thrown from a drop hook.
5. Hot reload of a function whose `try` body changes.

## Open Questions

1. **Resolved (2026-11-29):** Keep `import /prism/core/exceptions` explicit rather than adding it to the implicit member files of founding invariant 2. Unresolved standard exception class names suggest `import /prism/core/exceptions` in their `E4001` help text (`diagnostics`, "Unresolved Library Names Suggest Their Import").
