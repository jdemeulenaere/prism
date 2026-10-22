# Tasks

Fixtures go under `crates/prism-cli/tests/fixtures/<spec>/`, one case per scenario, named after it, as the header of `fixture_tests.rs` describes; executable cases run under `--check-allocations`.

## 1. Reconcile

- [x] 1.1 Re-read `compose`, `type-system`, `standard-library`, `typed-tree`, `mir`, `code-generation`, `references`, `syntax`, `formatting`, `compilation-and-abi`, `execution` and `system-invariants` in `openspec/specs/` and the landed code of every earlier C9 packet; re-base the MODIFIED blocks (compose "The Compose Runtime Module", standard-library "Library Annotations" and execution "Live Runtime Objects Are Reported" were modified by `composable-arguments-outlive`), and get `openspec validate library-state --strict` clean with no INFO lines.

## 2. Generic compiler pieces (D5 to D7)

- [x] 2.1 Add `structurallyEqual` to the intrinsic catalog (`crates/prism-typechecker/src/intrinsics.rs`) and `library/prism/core.prism`, lowered to the type's equality glue per instance (`crates/prism-codegen/src/equality.rs`), `false` for types without equality, closure code and captures for function values; fixture "Equality through a type parameter".
- [x] 2.2 Add the library annotations `@Embedded` (borrow conversion and lookup fallback in `checker.rs`, generalizing `read_only_handle` of `checker/state.rs`; `E4029` and `E3002` rules) and `@TrackCaller` (hidden location argument decided from the callee's ABI entry, `crates/prism-abi`; located errors and calls inside annotated bodies use it, `crates/prism-mir`, `crates/prism-codegen/src/lower.rs`); fixtures "Misused embedded fields in the library", "Adding caller tracking changes the ABI".

- [x] 2.3 Add the library annotation `@ObservableRead` (D13): recorded in ABI entries (`crates/prism-abi`), `E3002` in workspace files, and in `crates/prism-typechecker/src/durability.rs` the result of a call of an annotated function or getter is a durable root; fixture "A getter without the annotation rejected" (with the library, task 4.3).

## 3. The observation runtime (D9, D13)

- [x] 3.1 Rewrite `crates/prism-compose/src/state.rs` as observation records (generational words, readers registered once per scope, forgotten on write and when scopes leave), with `prism_compose_observable_create`, `_read`, `_write`, `_release`, `prism_compose_in_pass` and `prism_compose_in_remember` (honouring the program-code mark of top-level initializers) in `entry.rs`; keep the old state entry points until group 5.
- [x] 3.2 Add `keepForReaders` (D13): an intrinsic of `/prism/compose/runtime` lowered to a compose runtime entry taking the value's address and drop glue, which keeps it, tagged with the compositions of the record's current readers, until each has ended its next pass (after its releases) or is disposed, and drops it at once without readers; Rust test "A kept value outlives the write until its readers recompose".
- [x] 3.3 Rust tests: reads registering once, writes invalidating and forgetting, released records; `tests/runtime_timing.rs` and `tests/allocations.rs` on records ("Many readers of one state", "Steady-state reads allocate nothing").

## 4. The state library (D1 to D4, D6)

- [x] 4.1 Write `State<T>` (value as `Rc<T>`, a drop hook calling `keepForReaders`), `MutableState<T>`, `Observer`, `mutableStateOf`, the `value` properties, `update`, `SnapshotStateList<T>` and `mutableStateListOf` in `library/prism/compose/runtime.prism`, with `@TrackCaller` on every function and accessor that can raise a state error, the run-time checks of D6, the equality of D3 and `keepForReaders` before every replacement (D13), `@ObservableRead` on both `value` getters; remove the intrinsic state declarations from the catalog.
- [x] 4.2 Migrate `examples/apps/todo/model.prism` (`items: SnapshotStateList<Rc<Todo>>`, its `add`/`remove` over the list) and every fixture changing a state's value in place; remove the `.clone()`s `composable-arguments-outlive` added for states' values given to composables (`TextField(value = draft.value, ...)` in the todo app and the tour).
- [x] 4.3 Fixtures for every compose, standard-library, code-generation and execution scenario of this change; rerun the compose fixtures of states (reads, writes, equal writes, errors) unchanged.

## 5. Remove the compiler's state (D8)

- [x] 5.1 Remove `crates/prism-typechecker/src/checker/state.rs`, `IntrinsicStruct` and its catalog, `ExpressionKind::StatePlace`, `BuiltinFunction::State*` (`crates/prism-typed-tree`), `crates/prism-mir/src/build/state.rs` and `StateOperation`, the state guards' `E5006`/`E5008` paths in `crates/prism-borrowck`, state handles and cell records in `crates/prism-codegen`, `intrinsic struct` and `intrinsic var` in `crates/prism-parser`, `prism-formatter` and `prism-abi`, and the old state entry points and cells in `crates/prism-compose`.
- [x] 5.2 Remove or rewrite every fixture of a REMOVED requirement; run `cargo test --workspace`.

## 6. Records, timing and checks

- [x] 6.1 Update `openspec/specs/diagnostics/spec.md`: retire `E4031` and `E4032` ("do not reuse"), drop the state clauses of `E4017`, `E4029`, `E5006` and `E5008`; amend system invariant 6 in AGENTS.md §2 and `openspec/config.yaml`'s context, and the §3 lines of `compose`, `standard-library`, `type-system`, `typed-tree`, `mir` and `code-generation`.
- [x] 6.2 Replace the shapes `state-accesses` and `guarded-state-accesses` by `library-state-uses` in `crates/prism-cli/tests/compile_timing.rs` and run `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` on an idle machine.
- [x] 6.3 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism`, the headless UI entries and sessions; compare the 1,000-item frame benchmarks and `runtime_timing` with the numbers before the change.
- [x] 6.4 Add follow-ups to `ROADMAP.md` (`derivedStateOf`, snapshots, making `@Embedded` and `@TrackCaller` available to programs, a static lint for writes during composition); keep `docs/decisions-for-review.md` in step with `design.md`.
