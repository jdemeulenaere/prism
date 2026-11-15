# Proposal: error-returns

## Why

Gate 2 of [`docs/north-star.md`](../../../docs/north-star.md) requires every run-time error to be recoverable: an error in an event handler must not end the app. Today any run-time error flushes the output, prints `panic:` and exits with status 101 without running a drop, so one bad index in a click handler closes the window and, under `--watch`, loses the app's state. [D-010](../../../docs/decision-log.md) decided the mechanism (an error word returned by every function and tested by its caller, with shared cleanup paths) from a measured prototype ([`docs/design/studies/errors.md`](../../../docs/design/studies/errors.md)); this packet turns that prototype into the design and builds it.

It is the mechanism half of packet 14 of [`docs/design/surface.md`](../../../docs/design/surface.md). The surface half (`throw`, `try`/`catch`/`finally`, Kotlin's exception classes, `require` and `check`) needs classes and inheritance and comes later as `exceptions-surface`. The split is drawn so that this packet is useful and testable alone, and the surface packet adds syntax and classes without touching the convention, the cleanup paths or the runtime's boundaries.

## What Changes

- **Every function returns an error word.** Functions, extensions, closures, default generators, top-level initializers and accessors, hooks, composables and restart functions return one more word after their result: null, or the error. A caller tests it after each call of generated code. "May raise" is in no signature, ABI hash, slot contract or check key.
- **Run-time errors are raised, not fatal.** Integer overflow (while it exists), division by zero, an index out of range, `removeLast()` on an empty list, a failed cast, a conflicting field access, a top-level value read during its own initialization, a state written or created during a pass, and a stack overflow at a function's entry make an error object and return it.
- **Cleanup paths.** An error leaves each function through a chain of cold blocks that drops exactly what the function holds there, in reverse order of creation, sharing blocks between the error edges of a body. Drop elaboration builds the chains from the analyses it already runs; the borrow checker judges the same graph as today.
- **Boundaries.** Where the runtime calls program code, it handles what comes back:
  - `main`: the same `panic:` message and status 101 as today, after the frames were cleaned up, so `--check-allocations` now also checks a run that ends with an error.
  - an event handler, a side effect, a measure policy or layout step, and a composable run by `runApp`: the error is reported and the app keeps running. **BREAKING** for programs and fixtures that rely on such an error ending the program.
  - a composable during a pass: the pass ends at the scope that raised, which keeps what it composed and, for what the error skipped, what it had before; the pass's driver gets the error (`recompose()`, `setContent` and `composition { }` raise it in their caller).
- **What stays fatal.** Out of memory; an error escaping a drop hook, a clone hook or an `equals` operator run by glue; misuse of the composition and UI protocols; event script and display failures; internal errors. Each with its reason in the design.
- **The error object** is a counted object with the standard header, made by the runtime, holding the error's kind, location and detail. The surface packet replaces what is raised (instances of Kotlin's classes), not how it travels.
- **Exit status.** A run in which an error went uncaught exits with status 101, also when `main` returns after the app reported it.
- **Hot reload** needs no unwind tables: a reload applied while an error propagates leaves the propagating frames in their code. A scope that raised is recomposed by the reload that fixes it, with its state.
- **A test facility**, `prism run --inject-error=<n>`, raises an error at the n-th function entry of a run. The fixture suite runs every executable fixture with injected errors under the allocation check: a count that does not balance on an error path is a reported leak or invalid free.
- **Compile time.** A scalar live across very many blocks of a very large body is kept in the frame, which keeps the two shapes the prototype found quadratic linear. New `compile_timing` shapes, an `error_timing` benchmark, and stated bounds for run time, code size and the pipeline.

Not in scope:

- `throw`, `try`, `catch`, `finally`, exception classes, stack traces, `require` and `check`, a replaceable handler for uncaught errors: `exceptions-surface`.
- Raising the misuse errors an app can reach (`IllegalStateException` in Compose): with `exceptions-surface`, which has the class to raise.
- Errors across the Rust boundary (`Result`, panics): `rust-data-and-errors`, which uses the C form defined here.
- The cold-start work D-010 asks for beside the mechanism (the todo app's cold first frame is already past its 50 ms target on `main`): its own packet; this one states and bounds what it adds.

## Capabilities

### New Capabilities

None. The behaviour belongs to capabilities that exist.

### Modified Capabilities

- `execution`: run-time errors propagate and release what their frames hold; what an uncaught error does at `main`; fatal errors; the allocation check after an error; exit statuses; top-level initializers that raise; stack overflow; error injection; the measured targets.
- `code-generation`: the error word in every signature, the test after calls, cold raise blocks, cleanup blocks, raising runtime entry points, glue without an error word, scalars of large bodies in the frame, the compile-time bound.
- `mir`: error edges and cleanup blocks in elaborated and composed MIR, the returning-with-an-error terminator, well-formedness and the verifier.
- `compose`: what a pass does when a composable raises, who gets the error, side effects of such a pass, scopes that never ended; state errors are raised.
- `ui`: errors in event handlers, composables, side effects and measurement steps under `runApp`; reloaded code that raises.
- `hot-reload`: a run that ends with an uncaught error; a reload applied while an error propagates.
- `references`: a conflicting field access is raised instead of ending the program.
- `diagnostics`: how an uncaught error is printed where the program goes on.

## Impact

- `crates/prism-runtime`: new `errors.rs` (the error object, raise entry points, reporting, the fatal entry for glue), `panic.rs`, `stack.rs`, `access.rs`, `function_value.rs`, `functions.rs`, `string.rs`, `list.rs`, `word.rs`.
- `crates/prism-mir`: `mir.rs` (a statement, a terminator, a field of `Call`), new `raise.rs`, `validate.rs`, `dump.rs`, `codec.rs`, `instantiate.rs`, `build/place.rs`.
- `crates/prism-borrowck`: new `cleanup.rs`, `elaborate.rs` (chains and the verifier).
- `crates/prism-compose-transform`: `rewrite.rs`, `restart.rs`.
- `crates/prism-codegen`: `representation.rs`, `lower.rs`, `lower/words.rs`, `unit.rs`, `glue.rs`, `equality.rs`, `externals.rs`, `variables.rs`, `isa.rs`, `program.rs`.
- `crates/prism-compose`: `composition.rs`, `composer.rs`, `entry.rs`, `functions.rs`.
- `crates/prism-ui`: `app.rs`, `layout.rs`, `runtime.rs`, `entry.rs`.
- `crates/prism-cli`: `run.rs`, `watch.rs`, `cache.rs`; tests `fixture_tests.rs`, `compile_timing.rs`, `app_frame_timing.rs`, a new `error_timing.rs`; about 60 new fixtures, the 45 elaborated, composed and instance MIR snapshots re-blessed, and the fixtures of app errors that now go on.
- Compile time: one statement per group of raise sites and one cold block per local that holds a value at one, built in drop elaboration from existing analyses; one more Cranelift block and branch per call. Measured by the prototype at 4% to 8% of the pipeline on ordinary functions; bounds in the design.
- Run time: one not-taken branch per call and one move per return (about 1% on call-heavy code in the prototype); frame instruction records move and are re-recorded.
- Other packets: `numeric-tower` removes integer overflow from the errors raised and modifies two `code-generation` requirements this packet also modifies; `classes` adds `uninitialized property`, which is raised like the others. Whichever is applied second reconciles.
- Decision-log candidates, for the orchestrator: what the composition does when a composable raises (design D13), which amends section 9, item 5 of `surface.md`; and status 101 for a run that reported an uncaught error (D11).
