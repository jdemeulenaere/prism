# Design: exceptions-surface

## Context

**Baseline.** `main` at `74b9b872` (2026-11-20). What exists (`crates/prism-runtime/src/errors.rs`, D-018): a raised error is an object of the runtime's descriptor `prism::RuntimeError` holding a kind (`PanicKind`), the location record that raised it and a detail (a static text, two words, or a string); its message is formatted only when it is reported. A raise unwinds over the frames' shadow records to the nearest protected call, an assembly trampoline of 44 instructions, which returns the error as an `ErrorWord` owned by whoever handles it. The runtime's boundaries (the program's entry, an event handler, a composable, a side effect, a measurement, a posted callback) report it and go on; the program exits with 101 if anything was reported. The collections already raise with Kotlin's class names and messages (`IndexOutOfBoundsException: Index 5 out of bounds for length 3`, `NoSuchElementException: List is empty.`, `ConcurrentModificationException`); older errors do not (`division by zero`). Nothing in a signature or an ABI hash says a function may raise. The grammar has no `throw` and no `try`.

D-018 on this packet: "A `try` body is outlined into a local function called through a protected call; `catch` and `finally` are ordinary code after it."

## Goals / Non-Goals

**Goals.** Kotlin's `throw` and `try` to the letter, including what `finally` does to a `return`. The runtime's errors catchable as Kotlin's classes. No cost for a function that neither throws nor tries, and none at start-up for a program that handles nothing.

**Non-Goals.** A call trace (`stackTraceToString`, `printStackTrace` beyond the first line and the location); `Result` and `runCatching`; coroutine cancellation; `suppressed` exceptions; checked exceptions (Kotlin has none); making a stack overflow or the memory ceiling catchable (they stay fatal).

## Decisions

### D1. The classes are the library's

`/prism/core/exceptions` declares `open class Throwable(message: String? = null, cause: Throwable? = null)` with `message`, `cause` and Kotlin's `toString()` (`<class name>: <message>`, the class name alone without one), then `Exception`, `RuntimeException`, `Error` and the subclasses Kotlin code names: `IllegalArgumentException`, `IllegalStateException`, `IndexOutOfBoundsException`, `NullPointerException`, `ClassCastException`, `ArithmeticException`, `NoSuchElementException`, `ConcurrentModificationException`, `UnsupportedOperationException`, `NumberFormatException`, `UninitializedPropertyAccessException`, `NotImplementedError`, `AssertionError`, each with Kotlin's constructors and parent. A program declares its own under any of them. The file is imported like any other (`import /prism/core/exceptions`); an unresolved exception name gets the import in its help. One file, since the hierarchy is one concept and about sixty lines.

A `Throwable` records where it was constructed, the location of the outermost constructor call as written, which is what a report prints after the first line. Kotlin records its trace at construction too.

### D2. `throw`

`throw e` is an expression of type `Nothing` whose operand's type is under `Throwable`; anything else is an error. It gives the object to the runtime's raise entry, which owns it from there. Code after it is unreachable, with the flow facts that follow (`val x = y ?: throw …`).

*Compile time:* a call.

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

Every report's first line is `<class>: <message>`, the text of `toString()`. For a thrown object it is the result of its `toString()`, called behind a protected call (a `toString` that raises is reported by its class name). The runtime's older messages take Kotlin's form: `ArithmeticException: / by zero`, `NullPointerException`, `ClassCastException: <a> cannot be cast to <b>`, `UninitializedPropertyAccessException: …`. The second line is the location, and the boundary's line and the exit status are unchanged.

### D6. What stays fatal

Running out of stack, the memory ceiling, an error inside the runtime's own reporting, and a thread that runs Prism code without the role (D-018). They end the program as today and no `catch` sees them, `catch (e: Throwable)` included. The spec says so, because on the JVM a `StackOverflowError` can be caught.

### D7. The helpers

`/prism/core/preconditions`: `require(value) { message }`, `requireNotNull`, `check`, `checkNotNull`, `error(message)`, `TODO()`, with Kotlin's exceptions and default messages (`Failed requirement.`, `Check failed.`, `Required value was null.`, `An operation is not implemented.`), and the facts they give the flow analysis through the library's `@Asserts`. `use` on a closeable resource, written with `try` and `finally`.

### D8. A composable call inside a `try` is rejected

As Compose's compiler rejects it: the outlined body would need the composer and its groups across the protected call. The error says to compute the value outside, or to catch inside a non-composable function.

### D9. Bounds

| What | Bound |
|---|---|
| A function with no `try` and no `throw` | the instructions and the compile-time figures it has today; no `compile_timing` shape heavier |
| A program with no `catch` | `/prism/core/exceptions` not linked; cold start equal |
| A `try` whose body does not raise | one protected call (44 instructions) and 12 more |
| `throw` of an object caught one frame up | one allocation, the unwind of one frame, one class test: 150 instructions over the allocation |
| A runtime error caught and not bound to a name that is read | no object made |
| `compile_timing`: a new shape `try-blocks` | linear in every stage |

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

1. Whether the standard exception classes should be in scope without an import, as Kotlin's collection interfaces are (D-021, the user's choice). It would add a file to the member files of founding invariant 2, so it is the user's to decide. Recommended: start with the import, and ask if ports stumble on it.
