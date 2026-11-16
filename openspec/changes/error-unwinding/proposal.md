# Proposal: error-unwinding

## Why

Gate 2 of [`docs/north-star.md`](../../../docs/north-star.md) requires every run-time error to be recoverable: an error in an event handler must not end the app. `error-returns` built that behind `PRISM_ERROR_RETURNS=1` with an error word returned by every function and tested after every call, met its run-time bounds and missed its compile-time ones by two to three times (the borrow-checking stage +21% to +56%, code +34% on a large body, the todo app's cold first frame +5.8 ms). [D-018](../../../docs/decision-log.md) replaces that mechanism: errors unwind to a protected call over frames that record what they hold, which a spike measured at +0.6% to +0.8% of the pipeline with the borrow-checking stage unchanged ([study](../../../docs/design/studies/errors-unwinding.md)). This packet builds it properly, removes the error word and everything it needed from `main`, and makes raised errors the only mode. It replaces `error-returns`, which is withdrawn: the decisions of it that stand are carried into this packet's design.

## What Changes

- **Calls carry no error.** The error word leaves every signature, the test after each call goes, and MIR has no error edges: `raise.rs`' edges, the cleanup chains of `prism-borrowck/src/cleanup.rs`, the fourth initialization analysis (`MaybeUninitialized`), the backend's error blocks, cold chains, error slot and frame budget, the raising entries' second addresses, and the transition switch all go.
- **Frames record what they hold.** A body that holds a value needing a drop across a point that can raise keeps a shadow frame: a link, a static table, and one record per value, set when it is written and cleared when it is moved or dropped. Records are released in the order a `return` drops them.
- **A raise unwinds to the nearest protected call**, an assembly trampoline that saves the callee-saved registers: it releases what the records hold, ends the field accesses of the frames it leaves, and returns from the trampoline with the error. Every call of generated code from Rust is a protected call (a test lists them), and a runtime entry that fails raises as its last action.
- **Kept from `error-returns`** as it behaves today with the switch on: run-time errors raised rather than fatal; the error as a counted object with its location as creation site; `main` and the handler, composable, side-effect and measurement boundaries with their reports and the exit status 101; what a composition keeps when a pass raises; what stays fatal; top-level initializers that run again; stack overflow at a function's entry; `--inject-error`. **BREAKING** for programs and fixtures that rely on an error in an app ending the program.
- **Objects whose construction raises are freed safely.** An object that can be left half constructed is allocated zeroed and its drop skips a property not yet written. With the switch on today, such an object's error path releases garbage (a probe crashes under `--check-allocations`).
- **A raise never leaves a frame of the runtime**: checked runs (`--check-allocations`) verify the frames a raise leaves, and a raise on another thread than the program's is an internal error there.
- **Targets.** aarch64 on macOS (measured) and Linux (written in its ELF form, assembled here, run by CI on an arm64 Linux runner). Building the runtime for another target fails with a message naming the trampoline; x86-64 and Windows are a later packet.
- **Compile time and run time** are bounded from the spike's figures, in instructions where a benchmark counts them; a missed bound stops the flip.

Not in scope:

- `throw`, `try`, `catch`, `finally`, exception classes, stack traces: `exceptions-surface`, for which this packet leaves the protected call usable from generated code and the outlined-body contract.
- x86-64 System V, Windows (x86-64 and arm64), hardware shadow stacks (Intel CET, Arm GCS) and arm64e: `error-unwinding-targets`.
- Errors that escape glue (hooks, `equals` operators, overrides reached through descriptor entries): still fatal.
- Several program threads (isolates): the rule and its cost are stated, not built.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `execution`: run-time errors propagate and release what their frames hold, in a return's order; fatal errors; the allocation check after an error; exit statuses; top-level initializers that raise; stack overflow; injection; the frame check of checked runs; the measured targets.
- `code-generation`: calls without an error; shadow frames and their records; arguments recorded before the entry check; protected calls from the runtimes; the raise; runtime entries that raise last; glue and adapters calling user code through a protected call; accessors; the error object; the trampoline per target; one program thread; compile-time cost; failed casts.
- `mir`: a call's result is never written over a held value.
- `classes`: an object whose construction raises is freed whole; a conflicting access to a property is raised.
- `compose`: what a pass does when a composable raises, who gets the error, side effects of such a pass, scopes that never ended; state errors are raised.
- `ui`: errors in event handlers, composables, side effects and measurements under `runApp`; reloaded code that raises.
- `hot-reload`: a run that ends with an uncaught error; a reload applied while an error unwinds.
- `references`: a conflicting field access is raised.
- `diagnostics`: how an uncaught error is printed where the program goes on.

## Impact

- `crates/prism-runtime`: new `unwind.rs` (trampoline, records, walk, frame check), `errors.rs`, `function_value.rs`, `functions.rs`, `panic.rs`, `stack.rs`, `list.rs`, `string.rs`, `object.rs`.
- `crates/prism-codegen`: new `shadow.rs`; `lower.rs`, `lower/words.rs`, `errors.rs`, `representation.rs`, `glue.rs`, `equality.rs`, `adapters.rs`, `unit.rs`, `program.rs`, `link.rs`, `isa.rs`, `variables.rs`, `supported.rs`, `dump.rs`.
- `crates/prism-mir`: `raise.rs` (raise sites only), `mir.rs`, `dump.rs`, `codec.rs`, `instantiate.rs`, `validate.rs`, `build/place.rs`, `build/scope.rs` (each local's scope rank).
- `crates/prism-borrowck`: `cleanup.rs` deleted; `elaborate.rs`, `analyses.rs`, `location.rs`, `dataflow.rs` and the passes that name error edges.
- `crates/prism-compose-transform` (`rewrite.rs`, `restart.rs`), `crates/prism-compose` (`entry.rs`, `functions.rs`, `composition.rs`, `composer.rs`), `crates/prism-ui` (`app.rs`, `layout.rs`, `runtime.rs`), `crates/prism-typechecker` (`class_initialization.rs`).
- `crates/prism-cli`: `cache.rs`, `run.rs`; tests `fixture_tests.rs`, `compile_timing.rs`, `error_timing.rs`, `app_frame_timing.rs` (records re-written), `library_tests.rs`; fixtures: the 10 error-edge MIR cases deleted, the `.returns` snapshots and `// run-returns:` header renamed over, new fixtures for the scenarios and the adversarial shapes.
- `.github/workflows/ci.yml` (the second suite run goes; the Linux job moves to an arm64 runner), `nightly.yml` (injection with the frame check).
- `openspec/changes/error-returns/` is deleted by this packet's proposing commit; its last commit on `main` is `30e29b78`.
- Decision-log candidates, for the orchestrator: none beyond D-018; the status 101 after reported errors and the composition's behaviour when a pass raises (carried from `error-returns`) were already listed as candidates there.
