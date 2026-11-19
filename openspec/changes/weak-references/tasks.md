# Tasks

Each group is one commit or a few, green on its own (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` read from its `test result:` lines), and ends with `compile_timing` and `app_frame_timing` run with `PRISM_ASSERT_TIMING=1`.

## 1. Reconciliation
- [ ] 1.1 Reread `design.md` against `main`; write the MODIFIED deltas the proposal lists, each requirement under 500 characters; verify `openspec validate weak-references --strict`

## 2. The runtime
- [ ] 2.1 The weak cell, its descriptor, the table from an object to its cell, `WEAK_BIT` set and tested (`prism-object`, `prism-runtime`); the entries: make or find a cell, read through one, clear
- [ ] 2.2 Destruction clears the cell before the drop entry; Rust tests for every order of target, holders and `clear`

## 3. `@Weak` properties and locals
- [ ] 3.1 The annotation accepted in workspace files on properties and locals (D5), its type rules and `E4029`; the ABI's marker
- [ ] 3.2 Reads and writes lowered through the entries; a weak property is not a stable value, with its help
- [ ] 3.3 The trace entry and the leak report skip weak properties

## 4. `WeakReference`
- [ ] 4.1 `/prism/core/weak_reference.prism`; cases against Kotlin twins for `get`, `clear`, a referent that is gone, a number

## 5. `@Weak` lambdas (after `shared-function-values`)
- [ ] 5.1 The form, its `Unit` result, the weak capture of `this`, the call that holds the object

## 6. The study's shapes and the figures
- [ ] 6.1 A parent link, a callback in a state held by its owner, two models that name each other: each as a fixture that frees everything under `--check-allocations` with `@Weak`, and leaks with its report without
- [ ] 6.2 D7's table in `design.md`; the guide's page on cycles
