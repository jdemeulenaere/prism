# Design: error-returns

## Context

See `proposal.md`. This is the mechanism half of [D-010](../../../docs/decision-log.md) and of packet 14 of [`docs/design/surface.md`](../../../docs/design/surface.md). Every decision here is the owner's ([D-003](../../../docs/decision-log.md)). The measurements it starts from are the spike's, in [`docs/design/studies/errors.md`](../../../docs/design/studies/errors.md) (arm64, Apple M4 Pro, Tier 1), whose throwaway prototype is on the branch `worktree-agent-ad0570b146aa1ff8c`. Nothing was measured for this design: every figure below is the spike's unless it says "bound", and every bound is the implementer's to check.

**Baseline.** `main` at `04656d51` (2026-11-15). `classes` and `numeric-tower` are proposed and unapplied; `explicit-file-imports` is being implemented in a worktree. Samples here use the path imports of [D-013](../../../docs/decision-log.md). Two probes on the release binary of that day confirmed what the design says of today: a division by zero in an `onClick` ends a headless app with status 101 and no dump; and `var p = Point(1, 1); p = compute(0)` lowers to a call whose destination is `p` itself, already holding a value (D3).

What the code does today, where this packet touches it:

- **A run-time error is a call that never returns.** Generated code tests a condition and, in a cold block, calls `prism_rt_panic` or one of its kin (`prism_rt_list_index_out_of_range`, `prism_rt_list_empty`, `prism_rt_class_cast_failed`), which print `panic: <message>` and `  at <file>:<line>:<column>` and exit with status 101 (`crates/prism-runtime/src/panic.rs`). No drop runs. Under `--watch` the program's thread is parked instead and the run's memory abandoned. A few errors are raised inside the runtime: a string index (`string.rs`), the state errors at their caller's location (`prism-compose/src/entry.rs`), misuse of the composition and UI protocols (`or_misuse`, `prism-ui/src/error.rs`), out of memory.
- **MIR** has no error edge. A call is a terminator with one successor. The builder emits each scope's drops on every path that leaves the scope (`build/scope.rs`); the borrow checker's drop elaboration removes the drops of moved values and guards the uncertain ones with drop flags (`prism-borrowck/src/elaborate.rs`), from two analyses it solves for the move check (`MaybeInitialized`, `ReachingUninitializations`). The exclusivity passes (liveness, loan flow, conflicts, escapes, returns) then run on the elaborated body. `verify_elaborated` proves, in tests, that every drop finds a value and no value is lost.
- **The backend** lowers a run of calls into one Cranelift block (`continued_blocks`), keeps scalars in Cranelift variables shared between locals whose live blocks never meet (`variables.rs`), and compiles functions over 2,048 instructions with the single-pass register allocator (`isa.rs`).
- **The runtime calls program code** in seven places, all through `FunctionValue::call*` (`prism-runtime/src/function_value.rs`) or a transmuted `main`: the program's entry (`prism-codegen/src/program.rs`), root content and restart functions (`run_pass`, `prism-compose/src/composition.rs`), side effects (`run_effects`), event handlers (`App::perform`, `prism-ui/src/app.rs`), measure policies and layout steps (`call_policy`, `call_step`, `prism-ui/src/layout.rs`). Every one returns `Unit` or writes its result through an address. Glue (drop, clone, equality, index-of, trace, environment entries) is called by both generated code and the runtimes, and calls hooks and `equals` operators through their slots.
- **Reload points** are function and glue entries, through the cold path of the stack check, except while `runApp` runs, when they are the top of the frame loop.

## Reconciliation

Re-read on `main` at `5c7681de` (2026-11-15), before the first change of the implementation.

- **The main specs this change touches are as the packet was written against.** Since `70a73d78` (the proposal) only `diagnostics` changed on `main`, in its catalog table, not in "Stable Diagnostic Codes", which this packet modifies. Every MODIFIED block keeps every scenario of its main requirement (checked by script); the RENAMED requirements exist under their old names.
- **`classes` is merged (4c92952e) and not archived.** Its delta specs are not in the main specs, so nothing here modifies them. What it adds to this packet's code: `PanicKind::UninitializedProperty` and `StatementKind::CheckInitialized`, a raise site (the D5 row "uninitialized property" applies, and `raise.rs` lists the statement); class objects are shares of their contents (`Rc`), so their counts on error paths are the share drops the chains already release; offset cells and naive counts add no raise site.
- **`numeric-tower` landed during group 8** (merged on `main` at 1313ea7b, archived at a7196b5c), and this branch was rebased over it: integers wrap, so integer overflow is no longer raised, and only division and remainder of `Byte`, `Short`, `Int` and `Long` raise among the operators (`raise.rs`); `Rvalue::Convert` raises only through its operand; `PanicKind::IntegerOverflow` is gone from the error object's kinds. "Aggregates Are Passed by Address" and "External Functions Are Called by Symbol" are re-based on the main spec's text after that archive, so they carry its widths (a 32-bit `n` and `status`); the deltas' other wordings of an `Int` as 64 bits were corrected.
- **`overloads` and `frame-measurement` are archived.** `app_frame_timing` now compares each scenario's median frame with an instruction record (D-014); D20's row on instructions is judged against those records, and the flipping commit re-records them with the before and after figures in its message.
- **`explicit-file-imports` is being implemented in a worktree.** Fixtures use the imports `main` accepts today; they follow the library's split when it lands.
- **Functions the tasks name.** All exist under the names given, except: `check_run` and `run_session` live in the harness (`crates/prism-cli/tests/fixture_tests.rs`) as named; `accessor` is the method `UnitContext::accessor` (`unit.rs`); the fatal entry for runtime crates is `errors::fatal` (task 3.3) beside `prism_rt_fatal` for generated code. `open_scope`, `skip_rest` and `finish_frame` are in `prism-compose` (`composition.rs`, `composer.rs`) as the tasks say.

## Goals / Non-Goals

**Goals:**
- An error in an event handler, a composable, a side effect or a measurement step is reported and the app keeps running, with nothing leaked and nothing freed twice.
- Every error a program can hit today that Kotlin would throw is raised through one convention, with today's message and location.
- A program that does not raise runs within the spike's figures: about 1% slower on call-heavy code, 5.5% more code for the todo app.
- The surface packet adds `throw`, `try` and classes without changing a signature, a cleanup path or a boundary.
- No new verdict of the borrow checker and no new cost in it.

**Non-Goals:**
- Syntax to raise or catch, exception classes, stack traces, a user-set handler for uncaught errors.
- Raising misuse of the composition and UI protocols (D6).
- Errors that propagate out of drop hooks, clone hooks and `equals` operators run by glue (D15).
- Skipping the test for callees that cannot raise (D9).
- The count pass of stage 5, under which callers release their argument temporaries on the error edge too. This packet builds for today's ownership; D8 says what carries over.

## Decisions

### D1. The split: this packet raises, propagates, cleans up and reports; the surface packet names and catches

This packet contains everything that is the same whatever the surface looks like: the convention, the cleanup paths, the raise sites of the errors that exist, the error as an object, and the boundaries where Rust calls generated code. After it, a program cannot raise or catch by writing something, but every run-time error it hits behaves as an uncaught Kotlin exception will: it unwinds with cleanup to the runtime, which reports it and goes on, or to `main`, which ends the run.

`exceptions-surface` then adds: `throw e` (a jump to the innermost cleanup chain with `e`), `try` (chains that end at a handler block instead of the function's exit, D7), `finally`, the classes (`Throwable` and Kotlin's subclasses, which need `classes` and `interfaces-and-inheritance`), what each run-time error is an instance of, stack traces, `require` and `check`, and the handler for uncaught exceptions as a value a program can set.

Why here: gate 2's sentence about event handlers is met by this packet alone, and it is the part with the risk (an unbalanced count on an error path), so it should be reviewed without 2,000 lines of grammar and class library beside it. The fixture corpus needs no syntax to exercise it: 114 executable fixtures already raise, and injection (D19) raises in all the others.

Rejected: **waiting for classes and doing packet 14 whole** (L-sized, the mechanism unreviewed until stage 2's tail, apps fragile meanwhile); **a spike-style `catching { }` built-in** to make errors catchable now (a second surface to delete, and it would need D13's rule for `try` around composable calls before that rule has a design).

### D2. The convention: the error word is the last value every function returns

Every function with a function-table slot returns one more machine value, a 64-bit word, after its result: zero for a normal return, otherwise the error (D4). That covers functions and extensions, closure code, default generators, top-level initializers and accessors, drop and clone hooks, `equals` operators, composable functions and restart functions, and `main`.

- With the platform's C calling convention the word is in the first integer return register the result does not use: the second (`x1`, `rdx`) when the result is an integer, a pointer or a `Boolean`; the first (`x0`, `rax`) when the result is a `Double`, is in memory or is `Unit`. This is "the second return register" of D-010 wherever there is a first.
- **A function whose result is in memory or is `Unit` already has the C form** that [`interop.md`](../../../docs/design/interop.md) asks for at foreign boundaries: the result through an address passed first, the error as the C return value. Every function value the runtime calls today has that shape, so Rust reads the error as the return value of an `extern "C"` function and needs no two-register struct. A function value with a scalar result is not called from Rust today; `rust-objects-and-callbacks` adds the entry it needs (request 4 of `interop.md` section 9).
- The word is fixed by the convention. No signature, ABI hash, check key, slot contract or type fingerprint mentions it, and adding a raise to a body recompiles and relinks nothing else.
- Glue has no error word (D15), and neither have runtime entry points, except the few marked as raising (D5).

**Run-time cost.** One `mov` of zero before each return and one compare-and-branch after each call of generated code (4 bytes on arm64). The spike: +1.1% on `fib(40)`, within noise on two call loops, +9.5% on a 1.6 ns loop around a function value (0.15 ns: the loop's value can no longer stay in the register that now returns the error).

**Compile-time cost.** One value in each signature; D9 for the calls.

Rejected, with the spike's figures: **a flag in memory** (24 bytes per call in the JIT, +13% on `fib`); **a pinned register** (a register taken from all generated code and a stub at every entry from Rust, for no gain); **landing pads** (`try_call`: nothing on the normal path, but the same compile cost, an unwinder with register-restore tables on three operating systems and through hot reload, and runtime frames written in Rust that cannot be unwound through); **`throws` in signatures** (not Kotlin, and it would enter ABI hashes and binding records).

### D3. What a callee guarantees when it returns an error

1. **Its owned arguments are released.** Parameters passed by value belong to the callee, as today; its cleanup chain starts with them (D8). The caller's error edge therefore releases nothing the call moved.
2. **Its result is unspecified.** A scalar result register holds anything; result memory may have been written or not. The callee has dropped whatever value it had completed there (the return place is a local of its chain).
3. **Every access it began is ended** (the field guard, D8), and nothing is handed over to the caller with the result.
4. **It leaves groups it started open.** A composable that raises ends no group: the composer does (D13).
5. **Nothing else is undone.** Assignments, state writes and output it made before the error stand, as after a Kotlin exception.

For point 2 to be invisible, **a caller never passes as the result address memory that holds a value**. Today it can: a `var` of a `Copy` aggregate type is assigned by passing its own address (`p = compute(0)`), which is correct only while nothing reads the variable after a failed call. No program of this packet can: the closures the runtime calls cannot capture a `var` (`E4028`), so a local assigned this way dies with the error. `try` will make it readable, and the callee's guarantee must not change then, so the rule is fixed with the convention. `lower_assign` (`crates/prism-mir/src/build/place.rs`) evaluates the value of such an assignment into a temporary and copies it, as it already does for types that need a drop; the verifier of elaborated MIR (`verify_elaborated`) rejects a call whose destination is a place in memory that may hold a value there. Scalar results are written in the block after the test, so they need nothing.

**Run-time cost.** One copy of the aggregate per assignment of a `Copy` struct from a call, not per declaration. **Compile-time cost.** A temporary and a statement at those assignments.

Rejected: **the callee builds its result in its own frame and copies it out on success** (a copy on every aggregate return, to protect the few call sites that assign over a value).

### D4. The error is a counted object the runtime makes; the word is a reference to it

The error word is a reference to an object with the standard 16-byte header (`prism-object`), as a share or a class instance is: the address of its contents. Null means no error. Whoever handles the error owns the reference and releases it.

In this packet there is one kind of error object, made by the runtime with a descriptor the runtime defines (`prism::RuntimeError`, flagged as holding no reference, so it is never traced): its contents are the error's kind (`PanicKind`), its location (the address and length of the file text, which is static data of the unit that raised and stays mapped, the line and the column; absent for an error without one), and up to three words of detail (an index and a size; the operator's static text; a cast's word tag or descriptor and its type name). The message is formatted from them **when the error is reported**, not when it is raised: the spike's 190 ns per raised error was almost all formatting.

It is allocated as any object is, so the allocation check counts it, and one that leaks is named in the leak report with its type and, as its creation site, the location that raised it.

Why an object now, when a kind and a message in a runtime cell would do for this packet: it is what `interop.md` requests ("an exception is an ordinary object that Rust can hold and rethrow"), it makes the error word an ordinary `Any` word that `is` and `as` already test, and it means the convention is final. The surface packet changes which object is raised (an instance of a library class, built by a library function the cold block calls), and how an uncaught one is printed (through the class's text); the word, the test, the chains and the boundaries stay.

**Run-time cost.** Raising: an allocation of about 64 bytes (3 ns) and a few stores; bound 60 ns to raise and report-free release, against the spike's 190 ns. Each frame an error leaves costs what a return costs (3.5 ns against 4.0 ns in the spike). **Compile-time cost.** None.

Rejected: **an error code and a pending message held by the runtime** (the spike's form: a second representation to replace, and two errors in flight, which `finally` will allow, need a stack); **a class written in Prism now** (needs `classes`, and the runtime would have to call a constructor from inside allocation-sensitive code).

### D5. Raising: cold blocks call a raise entry and jump to the cleanup chain

Each run-time check keeps its cold block. The block calls a runtime entry that makes the error object and returns it, then jumps to the cleanup chain of its site (D7) with the word.

| Error | Raised where | Entry |
|---|---|---|
| division by zero (integer overflow until `numeric-tower`, which made integers wrap) | inline check | `prism_rt_raise` |
| list index out of range, `removeLast()` on an empty list | inline check | `prism_rt_raise_list_index`, `prism_rt_raise_list_empty` |
| failed cast, failed checked unbox | inline check | `prism_rt_raise_class_cast` |
| conflicting field access | inline check after `prism_rt_access_begin` | `prism_rt_raise` |
| top-level value read during its own initialization, or after the allocation check dropped it | inline check on the accessor's result | `prism_rt_raise` |
| stack overflow at a function's entry | the stack check's cold path | `prism_rt_raise` (D17) |
| uninitialized property (when `classes` has landed) | inline check | `prism_rt_raise` |
| string index out of range | inside `prism_rt_string_character`, which the backend calls for `s[i]` | the entry is marked raising |
| state written, state created during a pass | inside `prism_compose_check_write`, `prism_compose_check_create` | the entries are marked raising |

Locations are what they are today: the failing operation's span, the caller's location in a `@TrackCaller` body, the declaration for a stack overflow.

**Raising entry points.** A runtime entry that can fail is marked in the runtime's table (`RuntimeFunction::raises`). It is called in the C form: its result, if any, through an address passed first, and the error word as its return value; the call is tested like a call of generated code. Entries not marked are not tested: the spike's upper bound for testing every external and composer operation is +12.9% of code for the app against +5.5%. The marked entries are the three above and the composition's driving functions (D13). A raising entry the backend calls for a built-in (`s[i]`) consumes nothing, so its error goes to the `OnError` in effect, like an inline check's. The compiler reads the flag from the table, whether an `external fun` names the entry or the backend calls it for a built-in, so no annotation and no ABI holds it. Elaboration cannot see the table, so it gives every call of an `external fun` an error edge and the backend uses it only for a raising entry.

**Compile-time cost.** As today per check, plus a jump. **Run-time cost.** None on the path that does not fail.

### D6. What stays fatal, and why

A fatal error ends the program as today: output flushed, `panic:` and its location, status 101 (the program's thread parked under `--watch`), no cleanup, no allocation check.

| Error | Why it is not raised |
|---|---|
| out of memory | It is met inside the runtime, under its locks and with values half built, and making an error object would allocate. Kotlin's `OutOfMemoryError` is not recoverable in practice either. |
| an error escaping a drop hook, a clone hook, or an `equals` operator run by glue or by the equality expansion; a stack overflow or a field-access conflict inside glue | D15: glue has no error word. |
| composition misuse, UI misuse | They are raised from about a hundred entry points. Testing after the composer operations alone costs the app 7 points of code (D5), and the operations the compiler emits can only fail through a compiler or library bug. The ones an app can reach (`recompose()` during a pass, `measure` called twice) are Compose's `IllegalStateException`; they are raised by `exceptions-surface`, which has the class, through the raising-entry mechanism of D5. Until then they end the program as today. Not in gate 2's list. |
| event script failures, display failures | Failures of the run's environment, not of the program. |
| unreachable code entered, unlinked function called | Internal errors. |
| `exitProcess` | Not an error. Unchanged: no cleanup, no hook. |

### D7. Elaborated MIR carries the error edges; drop elaboration builds them; the borrow checker judges the graph it judges today

Three additions to `prism_mir`, present only in elaborated and composed MIR:

- `StatementKind::OnError(BlockId)`: from here to the end of the block, a run-time check that fails in a statement, in evaluating the terminator's operands, or in a built-in the terminator calls (which checks before it consumes anything) continues at that block. A block with no raise site has none; a later `OnError` in the block replaces an earlier one. Every body starts `bb0` with one, for its entry check (D17); its block releases the owned arguments.
- `error: Option<BlockId>` on `TerminatorKind::Call`: where the call continues when its callee returns an error. Present on every call of a function, a function value, a default generator and an `external fun`. Its target differs from the `OnError` in effect, because the callee owns the operands the call moved and has released them (D3).
- `TerminatorKind::ReturnError`: returns from the body with the error in flight. It ends the accesses the body holds (D8).

A **cleanup block** is an ordinary block of the body reached only through these edges: a `Drop` of one local (under its flag's switch when it has one) continuing at the next older one, down to a block that is only `ReturnError`. `TerminatorKind::successors` is unchanged and does not list error edges; `error_successors` does.

**Who builds them: `elaborate_body`.** At each raise site it already has, from the move check, which locals may hold a value and which certainly do. It computes the chain for each site (D8), appends the cleanup blocks, and inserts the markers. Which statements and callees can raise is one table in `prism_mir` (`raise.rs`: division and remainder of integers, checked arithmetic while it exists, `Unbox`, a place or operand with an `Index` projection, an operand reading a top-level value, `BeginAccess`, and the callees above).

**The exclusivity passes see nothing new.** They run after elaboration, over `successors`, so cleanup blocks are unreachable for them: no loan, liveness or conflict is computed there, no verdict can change, and their cost is unchanged. This is sound because a cleanup path does only what a `return` at the raise site would do, and nothing a drop does reads through a borrow held by another local: drop glue frees what the value owns; a drop hook receives the value and can reach only it and top-level values, since a struct holds no reference; an owned environment's drop entry releases its owned captures and never dereferences a pointer capture; a composition's hook releases what the composition owns. So the order in which a frame's locals are dropped cannot make one of them read freed memory, on the error path as on the normal one. The order is still fixed (D8), for hooks' output.

**The compose transform** copies cleanup blocks like any block and remaps the two kinds of edge (`replay`, `rewrite.rs`). It ends no group on a cleanup path. The call it writes itself, a restart function's call of its composable (`restart.rs`), gets an error edge to a `ReturnError` block. Its composer operations cannot raise.

**For `try`, later.** A chain inside a `try` ends at the handler block instead of at `ReturnError`: the representation needs no change.

**Compile-time cost.** In elaboration, per raise site: a comparison of two bit sets (words = move paths / 64), which the flows already pay per block. One statement per run of raise sites with the same set, one block per chain node. Nothing in the builder's control flow, nothing in the exclusivity passes. Downstream stages see those blocks, which are few: in the spike's app at most 2 values were live at an error edge, and none at 86% of the edges.

Rejected:
- **Edges emitted by the MIR builder**, refined by elaboration as rustc does. Every analysis of the borrow checker would run over one more successor per call and a chain per scope (the judge is about 37% of checking time on UI code), MIR as lowered would change in 149 snapshots, and the judge would report conflicts on paths the user cannot see. The memory-model migration deletes that judge; nothing should be added to its input meanwhile.
- **A flow in the backend**, the spike's: a set of thousands of locals per block, 19 points of `lower`'s 26% growth on `ui-calls`, recomputing what the move check knows, and invisible to the verifier.
- **Every raise site a terminator**: thousands more blocks for every stage, to avoid one marker statement.

### D8. Cleanup chains: exactly what holds a value, newest first, shared, and a drop flag where two sites disagree

For a raise site, the **set** is the locals whose type needs a drop and that may hold a value there: for a statement, before the statement; for a call's error edge, after the call's operands moved and without its destination. Candidates are every local but captures (their environment owns them), drop flags and access records; the return place and the arguments are candidates.

The **chain** of a site drops its set from the newest local (highest number, which is creation order) to the oldest, then returns the error. This is the order a `return` at that point would use.

**Sharing.** Each local has at most one cleanup block. Sites are visited in block order with the last site's chain at hand; the bit sets of the two sites are compared from the oldest local where they differ:
- a local newer than the chain's top is pushed on it (its block continues at the old top);
- a local at the top that the site no longer holds, with nothing newer still held, is popped (the next push skips it, which is how a temporary moved into a call disappears from later chains without a flag);
- a local below the top that the site does not hold, or may not hold (it is in the "may" set and not in the "certainly" set), or that enters below the top, is a **hole**: it stays in the chain, or is spliced in at its place, and its block tests its drop flag. Flags are exact ("true exactly when the local holds a value"), so a flagged block is right for every site that passes through it, earlier ones included.

So a body's error paths hold at most one drop per local that needs one (two blocks when it is under a flag), plus the block that returns. Chains never fork per site: the pattern that would (a thousand locals moved out one by one, in creation order, between raising calls) gets flags instead of a thousand copies of the chain. Flags cost the normal path two stores per flagged local; they are needed today for conditional moves, and new ones appear only for a hole.

**Accesses.** The field guard's accesses are not chain members. `ReturnError`, in a body that has access records, truncates the thread's access stack to the lowest position its records hold, and pops the ended accesses this leaves on top (each record is -1 unless it holds a position or a depth; a frame's records are never below the stack's depth at its entry, and everything above the lowest belongs to the frame, since every frame above it has returned and ended its own). So a frame's accesses end when it returns the error, after its drops. A drop hook run by the chain that begins a conflicting access meets the stale one: that is an error in a hook, fatal (D15), and the price of not interleaving.

**Framed closures.** A keepable closure built in the frame for the composition (`framed_closures`, `lower.rs`) is moved into the composition by the statement after the one that builds it. The validator checks that no raise site lies between, so the frame never owns its captures across one. The spike leaked there.

**How it is checked.** Three ways, the first two automatic:
1. `verify_elaborated` follows error edges (a call's error edge applies its moves and not its initialization) and requires, at every `ReturnError`, that no local that needs a drop may still hold a value, as it requires at `Return` for arguments today; and that every drop on a chain finds a value or is under a flag that says so. It runs over every passing fixture and example.
2. The allocation check with injected errors (D19) over every executable fixture.
3. The 114 fixtures that raise today now reach `main` through their frames and are checked for leaks, where they were exempt.

**What carries over to the count pass** (stage 5): the three MIR additions, the backend's lowering and the boundaries. The pass will build the chains from scopes, with a release per counted local and a cleared reference instead of a flag, and add the caller's argument temporaries to a call's error edge (the spike: 34 to 69 blocks for the app, +5.5% to +6.8% code).

**Compile-time cost.** Per site, a comparison of two bit sets and work proportional to the locals that changed since the last site. Linear in sites times locals / 64, the cost the flows already have. The shape `error-edges` (D20) covers the hole pattern.

Rejected: **one chain per scope with a node for every local** (rustc's tree): a temporary moved into an inner call sits below the next temporary, so every nested call would need a flag; **a chain per distinct set, hash-consed** (the spike's): no flags, quadratic blocks for the pattern above; **ending each access in order among the drops**: needs each record's pairing in elaborated MIR and a flow over records, for machinery stage 7 deletes.

### D9. The backend: a test after each call of generated code, cold chains, one error exit

- `signature` (`representation.rs`) appends the error word to the returns of every function with a slot; `Return` returns zero in it.
- A call with an error edge is followed by `brif error, cleanup, resume`. The run of calls that shared a Cranelift block is now one block per call. The error word reaches the chain's exit as a block argument or an SSA variable defined at the call, never through memory on the path that does not fail.
- Cleanup blocks are cold and are lowered only when a site branches to them.
- `ReturnError` returns a zero of the result's type and the word. A body has one such block, so one error epilogue.
- A raise site jumps to the `OnError` target in effect with the word its entry returned.
- Calls of entries not marked raising, of composer operations, of built-ins that cannot raise and of glue are not tested.

**Skipping the test is not built.** Where it would be safe: a call whose callee is in the same code unit, is known from its body to raise nothing and call nothing that can, and is called directly. That is a per-file fact from bodies, so it could never enter an ABI hash, and in Tier 1 it is unsafe anyway: calls go through slots, and a reload can give a callee a body that raises while a frame of the old caller, compiled without the test, is still running; it would ignore the error and use a garbage result. Making it safe needs the fact in the slot contract, so that an edit that adds a division changes a slot. What it would save: the spike counted 21 of the app's 287 calls (7%) and none in the UI shapes, whose calls go to the library; 4 bytes and a not-taken branch each. An ahead-of-time build, with direct calls and no reload, can revisit it.

**Compile-time cost.** One more block and one conditional branch per call of generated code. The spike: `lower` +10% to +14% and `clif` +4% to +10% on ordinary shapes; 4% to 8% of the pipeline.

### D10. The two compile-time pathologies

**Scalars live across very many blocks.** A Cranelift variable costs the SSA builder and the allocators every block it is live in. With a block per call, `live-borrows` and `template-computed-parts` (thousands of values live across thousands of calls) grew ×11 per ×4 in the spike; keeping in the frame every scalar live in more than 16 blocks restored linear growth, with a run-time cost the spike did not measure. A threshold of 16 blocks would put a composable's composer word and change bits in memory in every body with 17 calls. So the rule is by body: **when the number of a body's blocks times the number of its scalars live in more than 16 blocks exceeds a budget (2^18), those scalars live in frame slots; otherwise nothing changes.** Ordinary bodies keep their variables, so the rule's run-time cost falls only on bodies of that size: 512 long-lived scalars across 512 blocks is at the budget. `variables.rs` already finds the long-lived locals (`SHARED_LIVE_BLOCKS`).

Bound: both shapes grow at most ×4.6 per ×4 from 1,024 to 4,096, and no body of the reference apps or the library is over the budget (a test lists them). The budget is the implementer's to tune within that bound.

**The single-pass allocator.** On `ui-calls` (one function of 53,000 calls and 5 MB) code grew 27% and the backend's time 30%, because functions over 2,048 instructions get the single-pass allocator, which often spills the error word between the call and its branch in a frame too large to address in one instruction. Forcing the backtracking allocator gave +7% at 256 items and +16% to +19% beyond, and is slower. This packet accepts it: the shape is a stress test with no hand-written counterpart, its growth stays linear, and the fix belongs in the allocator (keep a call's result in its return register up to a branch that ends the block). Bound: `ui-calls-4096` at most +30% code and +18% of the pipeline. A `ROADMAP.md` line carries the follow-up. Would change this: a real body over 2,048 instructions on a frame path.

### D11. `main`, the report, the exit status and `--watch`

- **`main` is a boundary.** When it returns an error, the entry reports it exactly as today, `panic: <message>` and `  at <file>:<line>:<column>`, releases it, and the run ends as a run whose `main` returned, with status 101: output flushed, the end-of-run steps run, and under `--check-allocations` the check runs. A leak after an uncaught error is reported and gives status 102: it is this mechanism's bug.
- **Where the program goes on**, the report has a third line naming the boundary: `  uncaught in an event handler`, `a composable`, `a side effect` or `a measurement`.
- **A run in which an error was reported exits with status 101** when `main` returns, unless the allocation check fails. An interactive app keeps running until it is closed; a scripted headless run used as a test fails, where status 0 with a `panic:` on stderr would pass a shell's `&&`.
- **Under `--watch`**, an uncaught error at `main` ends the run and the session prints `watch: the program stopped with a runtime error; waiting for changes`, as today, but the thread ends instead of being parked and the run's memory was freed. A fatal error parks the thread as today.
- One error propagates at a time on a thread: cleanup paths run only drops, and an error in a hook is fatal.

Rejected: **status 0 when `main` returns after reported errors** (the JVM's behaviour for another thread's exception; it hides failures of scripted runs); **ending the app** (Compose's behaviour; gate 2).

### D12. Event handlers, side effects and the frame loop

`App::perform` calls a handler and gets the error word. When it is not null it reports the error (D11) and the loop continues: it recomposes what the handler invalidated before it failed, lays out, and takes the next event. State the handler wrote stands (D3). The handler's own frames were cleaned up by their chains; a `String` passed to `onValueChange` belongs to the callee, which released it.

A side effect is called the same way, after its pass. The first effect that raises ends the run of effects (the others are dropped: they are closures their groups keep) and its error is the pass's (D13), so `runApp` reports it and a program driving the composition gets it.

A callback posted from another thread does not exist yet (`interop.md` section 3). The rule it will follow is stated here so that nothing new is needed: the loop calls it through the same function as an event handler, and an error it returns is reported as `uncaught in a posted callback`.

**Run-time cost.** One comparison per handler call.

### D13. A composable that raises: the pass ends at that scope, which keeps what it composed and what it had; the driver gets the error

When root content or a restart function returns an error to `run_pass`:

1. **The open groups are closed as if the rest of each had been skipped.** From the innermost open frame out to the frame of the scope being recomposed: `skip_rest`, then `finish_frame`. What the pass composed in those groups stays. What the error skipped (the rest of the raising body and of each caller's body up to the scope) keeps the children, slots, nodes and handlers it had from the last composition, or has none in a first composition. A restart group that had not ended keeps its old restart function, or has none. `remember` windows opened in those frames are closed.
2. **The pass ends.** Scopes it had not reached stay invalid and are queued for the next pass. Removals are released as at the end of any pass. The side effects the pass queued are dropped.
3. **The scope that raised is not invalid.** It is recomposed when something invalidates it: a state it read (reads made before the error are registered), its parent, or a reload that changes its body. So a deterministic error is reported once, not once per frame.
4. **A scope with no restart function** (it raised in its first composition) cannot be recomposed alone: invalidating it invalidates the nearest enclosing scope that has one.
5. **The driver gets the error.** `Composition::recompose`, `set_content` and `start` return it. `runApp`'s loop reports it (`uncaught in a composable`) and goes on. The library's `composition { }`, `setContent` and `recompose()` are raising entries (D5), so the error continues in the program that called them, to `main` if nothing stops it: every fixture that drives a composition from `main` and raises in a composable prints what it prints today and exits with 101. A composition whose first pass raised under `composition { }` is disposed before the error is returned, since its caller never gets the value.

**What the screen shows:** the parts composed before the error as they now are, the parts the error skipped as they were. The app's state, remembered values included, is intact.

Why this: the composer writes groups, slots and nodes in place and defers only releases, so the choices are what to do with a half-written scope. Keeping it costs nothing on the passes that do not raise, loses no state, and is safe for the same reason skipping is: `skip_rest` already keeps unvisited children after visited ones, and a group's slots are a prefix of a fixed sequence whatever part of the body ran.

This decides item 5 of section 9 of `surface.md`, which left it to the toolkit. The toolkit can still add policy on top (an error boundary composable); the mechanism no longer forces one.

For `exceptions-surface`: `try` around a call of a composable must be an error, as in Compose, since a caught error would leave the callee's groups open in a composer that goes on.

**Run-time cost.** None unless a pass raises. **Compile-time cost.** None.

Rejected:
- **Roll the scope back to the last complete frame.** Needs an undo log of every slot write, node property and placement, paid by every pass (a 1,000-item toggle is 0.19 ms).
- **Empty the scope that raised.** Deterministic and never stale, but it drops the remembered state of everything in the scope, and with the callers' groups it would blank the screen up to the recomposition root.
- **Discard the composition and compose again from the root.** Loses all remembered state and repeats a deterministic error forever.
- **Continue the pass with the other invalid scopes.** Several errors per pass, and a driver that gets one of them.
- **Hand every error to a handler, never to the driver.** `recompose()` would return normally after an error, and `try` around it would catch nothing, unlike Kotlin.

### D14. Measure policies and layout steps

`call_policy` and `call_step` get the error word. On an error: the error is reported (`uncaught in a measurement`); the node, or the step, measures 0 × 0 clamped into its constraints and places nothing, as if it had called `layout(0, 0) { }` (the `NO_LAYOUT` and `NOT_PLACED` checks are skipped); the measurement counts as done, so the policy runs again only when the node is measured again (new constraints, a recomposition, a reload). Layout goes on with the rest of the tree. A child whose policy raised inside its parent's `measure` call gives its parent a 0 × 0 placeable; the parent's policy continues.

Rejected: **propagating a child's error into the parent's policy** (one bad node would take out every layout above it); **leaving the node dirty** (the error would be reported on every frame).

### D15. Glue has no error word: an error escaping code that glue runs is fatal

Drop, clone, equality, index-of, trace glue and environment entries keep their signatures. Where glue or the equality expansion calls a hook or an `equals` operator (`call_hook` in `glue.rs`, `call_equals` in `equality.rs`), it tests the returned word and, when it is not null, calls `prism_rt_fatal`, which reports the error with its location and ends the program as today. So "A Runtime Error in a Hook Ends the Program" stands, and now covers clone hooks and `equals` operators reached this way.

Why: glue is called from everywhere, including the runtime's release walk at the end of a pass and its comparisons of kept values, and from cleanup chains themselves. Propagating through it means an error word and a test at every glue call, cleanup of half-cloned aggregates inside hand-built IR, and a rule for an error raised while another propagates. All three callers of user code from glue leave the language: hooks become the library's (memory model, point 7), and `==` becomes a call of `equals` from generated code or from collections written in Prism, where it propagates like any call. Building propagation for them now is building for code with months to live.

Would change this: a destructor mechanism for app code that survives stage 7.

### D16. Top-level values, default generators, closures

- **A top-level initializer** is a function; its accessor is too. When the initializer returns an error, the accessor ends the program-code window (`prism_compose_end_program`), leaves the value uninitialized and returns the error to the reader. The next read runs the initializer again. A read is a raise site twice over: for the accessor's error and for the two sentinel results (read during its own initialization, read after the check dropped it).
- **A default generator** is called by the caller as any function is, and its error edge is the call's.
- **A closure's code** has the convention; a call of a function value is tested. A closure value that owns captures is a local that needs a drop, in the chains like any other.

Rejected for initializers: **remembering the failure** and raising it again on every read (Kotlin's `NoClassDefFoundError` after a failed static initializer; it turns one bad read into a permanently broken value, and needs somewhere to keep the error).

### D17. Stack overflow at a function's entry is raised

The stack check's cold path, when `prism_rt_stack_check_failed` returns 1, raises `stack overflow` at the declaration and jumps to the chain in effect at the start of `bb0`, which releases the function's owned arguments. While that error propagates, the limit is lowered by half of `STACK_RESERVE` (128 KiB), so that the cleanup of the deepest frames can call glue and hooks; it is restored when a boundary takes the error. A second overflow below the lowered limit is in a hook or in glue, and fatal. A stack overflow inside glue stays fatal (D15).

Why raise it: an unbounded recursion in a click handler is the kind of bug gate 2 is about, the check already runs before the body, and unwinding 100,000 frames costs under a millisecond.

### D18. Hot reload

- **A reload applied while an error propagates** (possible outside `runApp`, at the entry of glue or of a hook called by a cleanup chain) repoints slots as always. The frames the error is returning through continue in the code they entered and test and clean up as that code was compiled. The error object belongs to the runtime; its location text is data of a module that stays mapped. Nothing is registered, retired or looked up.
- **While `runApp` runs**, reloads wait for the top of the loop, so none is applied while an error propagates through a handler, a pass or layout.
- **A scope that raised is healed by the reload that fixes it**: the reload invalidates the scopes of the bodies it changed (D13, point 3), and the next pass recomposes them with their state.
- **A run that ends with an uncaught error** ends as a run whose `main` returned (D11); the session's next change runs `main` again in a fresh program, as today.
- **Code of the two conventions never mixes.** The convention is one fact of the compiler. During the transition (D19) the switch is read once per process, is part of the target identity that keys code entries and of the compiler identity that keys check entries and records, and a watch session never changes it. After the transition, the executable's hash already keys every cache entry.

### D19. The transition switch and error injection

**The switch.** Until the last group, the mechanism is behind `PRISM_ERROR_RETURNS=1`, read once per process by the runtime (`prism_runtime::errors::enabled`) and used by the builder's one change (D3), elaboration, the backend and every boundary. Unset, the compiler and runtime behave as today, byte for byte in every dump. Set, a boundary that its group has not converted yet treats an error as fatal, so each group leaves the behaviour of the others' fixtures as it was. The fixture harness runs each executable case, session and CLI test a second time with the variable set on the child process, against the same snapshots unless the case holds `stdout.returns.snap`, `stderr.returns.snap` or a `// run-returns:` status (the cases whose behaviour changes by design); in-process tests follow the variable of the `cargo test` run, and the suite is run both ways before each group's commit. The last group makes the mechanism unconditional, deletes the off path and the variable, and renames the `.returns` snapshots over the old ones.

**Injection.** `prism run --inject-error=<n>` makes the n-th function entry of the run raise `injected error` at the function's declaration: the runtime keeps the stack limit at its interrupt value, so every entry takes the stack check's cold path, which counts the entries of bodies (glue passes a flag and is not counted, since it cannot raise). No code is generated for it. `--inject-error=count` runs the program and prints how many entries it made. The harness runs each executable case with a sample of `n` (the first, the last, and two chosen by the case's name; all of them, capped at 2,000 per case, in the nightly workflow) under `--check-allocations` and requires that no run reports a leak, an invalid free or a crash; statuses and outputs are not compared.

Injection raises at entries, with the callee's owned arguments live, and exercises every call's error edge at every depth, the boundaries, the composition's abort and the accessors. It does not raise at inline checks; those share the chains and have their own fixtures (task group 3).

### D20. Costs, bounds, and what must be measured

The implementer measures on the reference machine, idle, release build, switch off against on, interleaved, and records the figures in this file. A missed bound is reported, not tuned around.

| Measure | Spike | Bound |
|---|---|---|
| `fib(40)`, 500 million small calls, 20 million allocate-and-call iterations | +1.1%, −0.1%, −0.8% | each within 2% |
| 300 million calls of a function value | +9.5% | at most +12% |
| `app_frame_timing`: instructions of each session's median frame | not measured (times unchanged) | at most +3%; the records are rewritten in the flipping commit. Over 3% is D-010's own reversal criterion and stops the flip |
| frame allocations | unchanged | exactly unchanged |
| code size, todo app with its library | +5.5% | at most +7% |
| code size, `kept-callbacks-4096`, `many-functions-4096` | +6.5%, +8.1% | at most +8%, +10% |
| code size and pipeline, `ui-calls-4096` | +27%, +15% | at most +30%, +18% (D10) |
| pipeline, `kept-callbacks-4096`, `many-functions-4096` | +4.1%, +8.4% | at most +6%, +10% |
| pipeline, `moves-and-drops-4096` | +24%, of which the spike's flow | at most +20% |
| every `compile_timing` shape | two quadratic without D10 | all keep their growth assertions |
| borrow-checking stage, every shape | not applicable | within 3%, elaboration included |
| raising and reporting-free release of one error; per frame left | 190 ns; 3.5 ns | at most 60 ns; at most 5 ns |
| cold first frame of the todo app | 49.5 to 51.1 ms | at most +2.0 ms |

New benchmark `error_timing` (ignored, asserting under `PRISM_ASSERT_TIMING=1`) holds the first, second and tenth rows. New `compile_timing` shapes: `error-edges` (many droppable locals live across many raising calls, moved out in creation order: D8's hole pattern) and `raise-sites` (many inline checks with live locals).

**The cold first frame.** The spike took it from about 49.5 ms to 51.1 ms, past the 50 ms target, and D-010 asked for the cold-start work beside the mechanism. Since then `main` has moved: the todo app's cold start is 57 to 63 ms after the library's split into files, for reasons `ROADMAP.md` lists with their sizes (cache entries written before `main` runs, 15.3 ms of 62.7 ms; the library compiled whole). So this packet cannot be what takes the figure past the target, and cannot bring it back under. What it owes is its own bound (+2.0 ms, about 4% of code generation) and the figures. What pays, beside it: writing cache entries after `main` has started, which alone is seven times this packet's cost, then the precompiled library. Both are the orchestrator's to schedule; neither blocks the flip.

**x86-64 is unmeasured.** The convention is expressible there (two integer return values). The Linux job runs the suite with the switch on from group 1, and the nightly workflow runs `error_timing` there; D-010 names "x86-64 much worse than arm64" as a reason to reverse. Windows is unverified.

### D21. What the next packets get

- **`exceptions-surface`**: D1's list. It replaces the error object's class (D4), raises through the same chains, adds chain ends at handlers (D7), must reject `try` around composable calls (D13), raises the reachable misuse errors (D6), and makes the uncaught handler a value.
- **`rust-data-and-errors`**: a shim returns the thrown object as its C result and is called as a raising entry (D5); the object is one Rust can hold (D4).
- **`rust-objects-and-callbacks`**: posted callbacks use D12's rule; a Rust caller of a function value with a scalar result gets its C-form entry (D2).
- **Stage 5's count pass**: D8's last paragraph.

## Implementation notes

What the implementation decided where the decisions above left room, and where it departs from them.

- **Groups 2 to 7 landed as one commit**, and group 1's benchmark (1.6) with group 8: each group's tests needed the next group's backend or boundaries to run end to end, and splitting the work afterwards would have cost more than it shows. Every commit builds and passes the suite with the switch off and on.
- **The certainty of a site's set** comes from a fourth analysis, `MaybeUninitialized` (`analyses.rs`), solved only with the switch on: a local the site holds for certain is in `MaybeInitialized` and not in it. Reading `ReachingUninitializations` per local and site would have cost the events times the sites. It is one more forward solve over move paths per body, the main part of what the borrow-checking stage gains (Measurements).
- **A site's work is the words it holds locals in** (`cleanup.rs`): the sets of a site are read from the analysis's chunks as the words that are not zero, and the holes are looked for in the words the chain's stack spans. A first version compared whole words over all of the body's locals at every site, which made `ui-calls` (53,000 sites in one body) quadratic in that stage.
- **The error word reaches the cold entry through a frame slot in a body of more than 256 error edges** (`ERROR_SLOT_EDGES`, `lower.rs`): the call stores it in the body's first slot before its branch, and the entry loads it. D10 did not foresee this pathology. A cold entry that one call reaches has that call's word as its value once Cranelift removes its constant parameter, and the block order puts the entry after the rest of the body. The single-pass allocator, which compiles functions over 2,048 instructions, treats a value as live in every block laid out between its definition and its use, so `moves-and-drops`, `error-edges`, `live-borrows` and `struct-fields` compiled in quadratic time (`clif` ×12 to ×20 per ×4). The store replaces the spill that allocator makes in that case anyway, at an address one instruction reaches. Bodies under the threshold keep the word in registers, so no reference app or library body changes.
- **The error variable is a Cranelift variable, not a frame slot.** A first version kept the word in a slot, which gave every body with an error edge a frame and made `fib` 47% slower. As a variable it costs nothing on the path that does not fail.
- **The chain algorithm** (`crates/prism-borrowck/src/cleanup.rs`) keeps D8's stack, popping and splicing, and adds one rule D8 left implicit: a node put back on the stack with a parent other than the one it has first puts its old parent back, so that a path never loses a node; the nodes this adds to earlier paths are flagged. Every path only grows, so every earlier site stays right. The verifier checks the outcome on every passing fixture and example.
- **Flags at statements that raise.** A raise site that has not consumed what it moves when it raises (a checked unbox, `insert` with an index out of range) clears the flags of its moves after it rather than before, so that a flag is exact where the site's chain reads it. A call with an error edge keeps them before: its edge is taken with its operands gone.
- **An operand that raises inside a call that moves something** (an element read or a top-level value's accessor as an argument beside a moved value) raises without the call's moved operands, as the call's own edge does. Those operands are then neither dropped nor released: a leak on that path, never a double free. The builder evaluates top-level values and most element reads into temporaries by statements, so the case needs a `Copy` element read as a direct argument beside a moved one. Not seen in the corpus under the verifier or the allocation check; a follow-up hoists such operands in elaboration.
- **`remember` and `key` have error edges** in elaborated MIR (`raise::call_has_error_edge`): the compose transform calls their calculation and content, and gives those calls an error block that drops the closure they call in place and continues at the intrinsic's error block, from which elaboration took what the intrinsic moved.
- **Raising entries during the transition.** An entry's C form differs from its old form, so the table gives a raising entry a second address (`RuntimeFunction::raising`) that the JIT resolves the symbol to while the switch is on (`resolved_address`); a string's character has an entry of its own, `prism_rt_string_character_raising`. At the flip the C forms replace the old ones.
- **A pass's error reaches its driver through the thread's state** (`Composition::take_error`), not through the return value of `start`, `set_content` and `recompose`, whose callers in the toolkit and the Rust tests would all have changed for a value only two of them read. The raising entries of the program's composition functions and `runApp`'s loop take it; a debug assertion catches a second error left untaken.
- **A restart group that raised before it first ended** is marked (`Group::never_ended`), and only such a group passes its invalidation to the nearest enclosing restart group with a restart function (D13, point 4). Every restart group without a restart function cannot be treated so: the protocol's hand-written groups have none and invalidate themselves.
- **Inline checks raise from blocks filled after the body** (`DeferredRaise`), and their location records are a namespace of their own (`#error-location`), so that the code and data of the path that does not fail are numbered as they were without the switch. Every block an error path makes is cold, the blocks a drop's lowering makes inside it included.
- **A call without an error block** (MIR that elaboration did not see, which no program of the corpus has) branches to a block that ends the program through `prism_rt_fatal`, rather than ignoring the word.
- **Injection skips** the cases that leak by design (`// run: 102`) and those that drive compositions through the protocol's `Int` handles, which their code disposes by hand: an error between the start and the disposal leaves the composition live whatever the mechanism does. It also skips watch cases and cases that set `// inject:` themselves.
- **What injection found** (task 7.3, `PRISM_INJECT=all` over the corpus and the app sessions). Two faults, each with a fixture that fails without its fix:
  - The entry check raises before `bb0` runs, so the drop flags `bb0` sets first did not hold yet, and an argument whose drop is flagged was skipped or dropped by garbage (`collections/filtering-strings-frees-the-rest` leaked its consumed receiver). The backend now sets those flags before the check, the compose transform puts them at the start of a composable's prologue, and the verifier checks the entry site from that state, which found six more bodies of the corpus with the same fault. Fixture `execution/injecting-at-the-second-entry--a-conditionally-moved-argument`.
  - A pass that raised after replacing a kept value of an open group (a handler closure that owns its captures, kept by `keep_value`) released the old value at the end of the pass, while the callee the error skipped kept its old handler naming it by address: the next click called freed memory. The open groups now keep the values they replaced in such a pass (`Group::parked`) until they next end in a pass that does not raise, or are removed. Fixture `ui/a-recomposition-that-raises-keeps-the-old-content--a-handler-that-owns-its-captures`. This is the fragility of D13 that "The decisions I am least sure of" names; parking keeps D13 rather than falling back to emptying the scope.
- **A defect of the field guard** that the allocation check now sees: `references/a-returned-composition-keeps-its-content-s-accesses-in-the-caller` hands an access over with a composition its caller does not bracket, so the access is still held at exit, after an error as after a normal return. The case records it (`// run-returns: 102`); the memory model's migration deletes the guard.

## Measurements

Release build, Apple M-series (aarch64), at `2027c10e` on `main` 9698905a, switch off against on in the same binary, interleaved. The machine was not idle: other agents kept the load average between 12 and 31 and the cores 76% to 96% busy throughout (`top`, `uptime` at each run). The baseline of task 1.2 was not taken before group 1; the switch-off column is that baseline, since the switch off runs the code of before. Instruction counts and code sizes do not depend on the load; times are the fastest or the median of interleaved runs, as each row says.

| Measure | Off | On | Change | Bound | |
|---|---|---|---|---|---|
| `fib(40)` (fastest of 16) | 400.4 ms | 399.9 ms | −0.1% | within 2% | met |
| 500 million small calls | 1,034.1 ms | 1,027.2 ms | −0.7% | within 2% | met |
| 20 million allocate-and-call iterations | 271.1 ms | 276.5 ms | +2.0% | within 2% | at the bound |
| 300 million calls of a function value | 606.1 ms | 653.4 ms | +7.8% | at most +12% | met |
| raise and release through 2 frames; per frame left | | 4.7 ns; 1.2 ns | | at most 60 ns; 5 ns | met |
| frame instructions, median frame of each session | 75,996; 3,855,514; 6,795,360; 3,879,760; 6,798,087; 9,838; 1,491,826; 17,728,884 | 76,365; 3,859,664; 6,801,632; 3,882,020; 6,841,628; 9,838; 1,492,256; 17,876,698 | +0.5%, +0.1%, +0.1%, +0.1%, +0.6%, 0, +0.0%, +0.8% | at most +3% | restated below |
| allocations per frame | | | unchanged in every session | exactly unchanged | met |
| code, todo app with its library | 157,732 B | 168,108 B | +6.6% | at most +7% | met |
| code, `kept-callbacks-4096`, `many-functions-4096` | 14,079,360 B; 1,246,552 B | 14,488,528 B; 1,279,372 B | +2.9%, +2.6% | at most +8%, +10% | met |
| code, `ui-calls-4096` | 6,070,080 B | 8,132,828 B | +34.0% | at most +30% | **missed** |
| code, `moves-and-drops-4096` | 850,492 B | 1,641,072 B | +93% | none | |
| todo app to `main`, cold (fastest of 15) | 46.0 ms | 51.2 ms | +5.2 ms: code generation +3.5 ms (+12%), front end +0.8 ms (+5%) | | |
| todo app's first frame, cold (median of 30) | 48.5 ms | 54.3 ms | +5.8 ms (+4.5 ms between the fastest) | at most +2.0 ms | **missed** |
| todo app's first frame, warm (median of 30) | 7.6 ms | 7.9 ms | +0.4 ms | | |

**Frame instructions, restated (merge check of `a2446e92`).** The row above compared the switch on with a switch-off column that was itself heavy: with the switch off, the frames of `main` ran up to 2.7% more instructions than `numeric-tower`'s records, written at `f55a2a64` just before this branch's rebase, so "the switch off runs the code of before" was wrong for the runtimes. Measured per commit: the generated code is the same with the switch off (every compiled function of the counter and the 1,000-item app has the same CLIF as before this packet, the stack check's cold call aside), and the bulk was the parking of replaced values (Implementation notes, D13), which looked up every group's record at its end and recorded every replaced slot: counter click +1,104 instructions, typing +116,000. `054663d0` keeps parked values in one list that a group's end reads only after a pass raised, and records replaced slots, reads a pass's windows, stores its error, walks invalidations and reports a pass's error only with the switch on. A pure layout change shows the precision of the records: the commit before this packet with one unused function added runs counter click +0.34%, toggle +0.86% and typing +0.99%, so differences under about 1% on these sessions cannot be told from where the linker puts the runtimes' code.

Fastest of 3 runs each, at `054663d0`, against the records (load average 7 to 12):

| Session | Record | Switch off | Switch on | On, the runtimes' error state left out |
|---|---|---|---|---|
| counter click | 69,543 | 69,942 (+0.57%) | 70,314 (+1.11%) | 70,180 (+0.92%) |
| todo toggle | 3,808,894 | 3,842,251 (+0.88%) | 3,845,843 (+0.97%) | 3,845,847 (+0.97%) |
| todo typing | 6,604,623 | 6,670,225 (+0.99%) | 6,674,702 (+1.06%) | 6,674,622 (+1.06%) |
| counter empty click | 9,832 | 9,846 (+0.14%) | 9,821 (−0.11%) | 9,809 (−0.23%) |
| todo empty click | 1,491,955 | 1,491,538 (−0.03%) | 1,491,662 (−0.02%) | 1,491,524 (−0.03%) |
| todo resize | 17,528,395 | 17,669,592 (+0.81%) | 17,824,377 (+1.69%) | 17,824,372 (+1.69%) |

The paced sessions share their back-to-back records. The switch-on frames are within D20's +3% of the records in every session: at most +1.69%, on the resize, which calls a measure policy or a step for every row. Split against the switch-off column:

- **What any error mechanism pays, the boundaries and the compose state** (the last column against the switch-on one, the runtimes' checks of the switch made false while generated code keeps the word): 134 instructions on the counter click (0.19%: the replaced slots a pass records, the pass's error taken at the UI's boundary), nothing measurable elsewhere. With the switch off the runtimes still pay the test of the switch on each call of program code and the boundaries' tests of the word: about 0.4% of the resize (a build that drops the test entirely runs it 0.43% lower) and 0.2% of the counter click.
- **What the error word and its tests pay** (the last column against switch off): 238 instructions on the counter click (+0.34%), 3,600 on the toggle (+0.09%), 4,400 on the typing (+0.07%) and 155,000 on the resize (+0.88%): a test and a not-taken branch after every call of generated code and the word's register read after every call from the runtimes. The resize's share is its thousands of policy and step calls per frame, each through several Prism functions.

**`ui-calls-4096`'s code**, +34% against +30%. Its one body of 53,000 calls is compiled by the single-pass allocator (D10). Without the frame slot of the error word (Implementation notes) the code grows 61%; with it, each call stores its word and branches (8 bytes), and each call's cold entry loads it and joins its chain. The spike's +27% was measured on a library and a backend of before `explicit-file-imports`, `classes` and `uniform-words`. The fix D10 names, a call's result kept in its register up to the branch, is in the allocator.

**The cold first frame**, +5.8 ms against +2.0 ms. Code generation is 12% slower, 3.5 ms of the 5.2 ms to `main`: one more block and branch per call, and the cold blocks of the error paths, which Cranelift compiles like any other (the todo app's code grows 6.6%, its blocks more). The front end's 0.8 ms is drop elaboration's error paths, with the fourth initialization analysis. The bound assumed the spike's cost (49.5 to 51.1 ms); this packet does not meet it. What would: compiling the error paths' cold blocks lazily, or the library precompiled, which takes most of code generation off a cold start.

**The pipeline of the named shapes**, after the rebase over `numeric-tower` (`94b6d0fc`), the fastest of 4 interleaved `prism run --timings --no-cache` of each, load average 30 to 37:

| Shape at 4,096 | Front end | Code generation | To `main` | Bound | |
|---|---|---|---|---|---|
| `kept-callbacks` | 698.5 → 799.7 ms (+14.5%) | 2,484.0 → 2,757.0 ms (+11.0%) | 3,395.2 → 3,845.7 ms (+13.3%) | at most +6% | **missed** |
| `many-functions` | 41.2 → 47.5 ms (+15.4%) | 95.6 → 118.4 ms (+23.9%) | 144.0 → 173.7 ms (+20.6%) | at most +10% | **missed** |
| `ui-calls` | 438.5 → 502.5 ms (+14.6%) | 679.9 → 884.6 ms (+30.1%) | 1,154.6 → 1,461.1 ms (+26.5%) | at most +18% | **missed** |
| `moves-and-drops` | 57.2 → 76.6 ms (+34.0%) | 38.5 → 77.1 ms (+100%) | 98.4 → 157.4 ms (+59.9%) | at most +20% | **missed** |

The front end's share is the borrow-checking stage, which the `compile_timing` columns put at +20% to +60% on these shapes (for example `live-borrows-4096` 66.3 → 80.9 ms, `error-edges-4096` 68.1 → 132.1 ms): the bound of "within 3%" is missed on every shape with error edges. Its causes are the fourth initialization analysis, the chains' sites, the error blocks elaboration appends and the flags they need; the spike had none of them, since it built no chains. Code generation pays a block and a branch per call, the cold error paths and, in bodies over the threshold, the error slot's store.

**Growth.** The suite with the switch on under `PRISM_ASSERT_TIMING=1` ran at a load average of 15 to 34, and its failures include `lex` and `parse` steps and shapes this packet does not touch (`overload-sets`' type check ×12), so the run decides nothing; the switch-off run of the same shapes under the same load shows the same kind of steps (`ui-calls-1024`'s `mir` ×81). Before `2027c10e`, a run showed the two pathologies that commit fixes: `clif` growing ×12 to ×20 per ×4 on `moves-and-drops`, `error-edges`, `live-borrows` and `struct-fields`, and the borrow-checking stage ×9.4 per ×4 on `ui-calls`. After it, those shapes grow as their switch-off runs do within the noise, and a probe confirms the first: a body of 16,384 strings, each made by a call, ran in 3,616 ms before and runs in 356 ms after (×4.7 from 4,096). The growth assertions want a quiet machine to be decided.

**Injection.** `PRISM_INJECT=all` over the corpus and the example sessions at `94b6d0fc` (`PRISM_INJECT_LOG` counts it): 866 cases and sessions with entries to inject at (1,662,187 entries in all, 15 cases capped at 2,000), 57,292 injected runs, every one balanced under the allocation check and none ending on a signal. Among them the 38 `classes` cases (3,100 runs) and the 14 example sessions (23,642 runs).

**What this means for the flip.** Four bounds are missed: `ui-calls`' code, the cold first frame, the pipeline of the four named shapes, and the borrow-checking stage. Task 8.3 says a missed bound stops the group, so the mechanism stays behind its switch and group 9 is not applied. The run-time bounds (calls, function values, the raise, frame instructions and allocations) all hold. The compile-time cost is the decision left: accept it with new bounds, or reduce it first. Elaboration builds every body's error paths eagerly, and code generation compiles every cold block with the rest, so both could be cut by building and compiling error paths only where a body can raise past a value that needs a drop.

## Risks / Trade-offs

- **[A count that does not balance on an error path]** is a leak or a use after free → the verifier over every fixture, injection over every executable fixture, and the allocation check now applied to runs that end with an error (D8).
- **[The judge does not see cleanup paths]** → the argument of D7, which rests on what drops can read; a reviewer's first target.
- **[A scope that raised shows a mix of new and old content]** → reported on stderr; state intact; healed by the next invalidation or reload (D13).
- **[Frame instruction records move]** → bounded at 3% and rewritten once, in the flipping commit, with the figures (D20).
- **[One huge function compiles 15% to 18% slower]** → accepted, bounded, follow-up in the allocator (D10).
- **[Errors in hooks, clone hooks and `equals` under glue, and misuse, still end the program]** → stated with the change that ends each (D6, D15).
- **[Two packets modify the same `code-generation` requirements]** (`numeric-tower`: "Aggregates Are Passed by Address", "External Functions Are Called by Symbol") → the second to apply re-bases its blocks (task 1.1).
- **[The corpus runs twice during the transition]** → about 25 s more per suite run until the last group; injection's default sample adds about 8 s for good.

## What a reviewer should attack

1. **D8, the balance.** A local in a chain that the site does not hold and that has no flag (a double drop); a local the site holds that is not in its chain (a leak). Shapes to try: a value moved in one branch before a raising call; a `var` moved and reassigned in a loop around a raising call; a temporary moved into an inner call with a sibling argument that raises; a destructured value; a closure that owns captures, built before a raising argument; a value moved into the composition (`Keep`) next to a raising argument; a default generator's inputs; a `when` subject taken apart under a guard that raises.
2. **D7, the judge's blind spot.** A drop that reads through a borrow of another local of the frame: a keeper's hook, a kept closure with a pointer capture, a state object's hook, a library struct with `@Embedded`.
3. **D3, the result.** A place that holds a value passed as a result address: compound assignment through an operator function, an `if` or `when` whose branches call into the target, a `for` loop variable, a field of a `Copy` struct.
4. **D8, accesses.** A frame that returns an error with an access still on the stack; a frame that truncates an access belonging to its caller (a bracket around a call that handed a borrow over, then a later raise).
5. **D13.** After an aborted scope: a slot whose type no longer matches its position; a handler registration released twice or never; a node placed twice; a `remember` window left open; an invalid scope that is never recomposed; a first composition that raises inside `key`, inside a loop with `continue`, inside a `remember` calculation; the same under `--watch` with a reload that changes the raising body's signature.
6. **D14.** A policy that raises after measuring some children and placing none; a `Modifier.layout` step that raises; the frame count of a node whose policy raises on every measurement.
7. **D16, D17.** An initializer that raises while another initializer's read of it is on the stack; a stack overflow whose cleanup overflows the lowered limit; the limit after an overflow was caught by a handler boundary (the next deep recursion must still raise, not crash).
8. **D5.** A raising entry called without a test; an entry that raises after taking ownership of an argument.
9. **D10.** A body just under and just over the budget: same output, and `error_timing` unchanged.
10. **D19.** A cache directory filled with the switch off and read with it on.
11. **The error slot (Implementation notes).** A body just over `ERROR_SLOT_EDGES` whose error path raises again before its entry has loaded the slot (a drop that raises is fatal, so none should); a closure body and a composable body over the threshold; a raise inside the compose transform's prologue of such a body.
12. **The sparse error paths.** A site whose held locals lie in a chunk the analysis keeps `Ones`; a stack whose span crosses a word with no local on it; a local of index 63 or 64.

## The decisions I am least sure of

1. **D13, keeping a half-composed scope.** It is cheap and loses no state, but it shows content no single run of the program produced, and it leans on `skip_rest` being right in the middle of a group, where it has only ever run at a body's start. The alternative I would fall back to is emptying the scope.
2. **D7 and D8, chains built in elaboration from sets, with holes as flags.** It keeps the judge and the builder untouched, and bounds the blocks; but it is new code in a crate the migration deletes, and its rule for holes is subtler than rustc's tree. If it proves fragile, builder edges with the judge skipping them is the fallback.
3. **D15 and D6, what stays fatal.** Each has a reason and an owner, but gate 2 says "each is recoverable", and an `equals` that divides by zero inside a list search still ends the app until stage 3.
4. **D11, status 101 after reported errors.** Useful for scripted runs, surprising for an app the user closed normally.
5. **D17, the lowered stack limit.** 128 KiB is a guess with no measurement behind it.

## Migration Plan

Nine task groups, each committed with the suite green both ways (D19). Groups 1 to 8 are behind the switch and change nothing with it unset, so any of them can be reverted alone in reverse order. Group 9 flips: it is the one commit that changes snapshots (the 45 elaborated, composed and instance MIR snapshots, and the fixtures whose behaviour changes by design), frame records and the specs' fixtures, and it deletes the off path. Rollback after the flip is a revert of group 9 alone, since groups 1 to 8 are inert without it.

## Open Questions

None that changes what is built. For the orchestrator: whether D13 and D11's status get decision-log entries, and when the cold-start packets of D20 are scheduled.
