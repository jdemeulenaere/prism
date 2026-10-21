# Tasks

Commit one group at a time, each passing `cargo test --workspace` ("Implement hoisted-state: <group>"), and read every `test result:` line before trusting a run. Session snapshots are regenerated only where their text changes; a changed recomposition count is investigated before it is accepted (D5 names the one expected line).

## 1. Reconcile

- [x] 1.1 Re-read the main `ui` and `example-apps` specs and check that every MODIFIED block keeps all of its main requirement's scenarios and that no ADDED requirement exists yet; check that the files named below exist. Get `openspec validate hoisted-state --strict` clean with no INFO lines.

## 2. The todo app (D1, D2, D4, D5)

- [x] 2.1 In `examples/apps/todo/model.prism`, add `TodoList { items, nextId }`, `todoListOf(todos)` and the extension functions `add(title)`, `toggle(id, done)` and `remove(id)`; remove `addTodo` and `removeTodo`; make `activeCount` take `&List<Todo>`; describe the holder in the file's comment.
- [x] 2.2 In `examples/apps/todo/screen.prism`, make `TodoApp` remember `todoListOf(listOf())` and call `TodoScreen(todos = list.items.value, onAdd = { list.add(it) }, onToggle = { id, done -> list.toggle(id, done) }, onRemove = { list.remove(it) })`; make `TodoScreen(todos: &List<Todo>, onAdd: attached (String) -> Unit, onToggle: attached (Int, Bool) -> Unit, onRemove: attached (Int) -> Unit)` keep the draft and the filter remembered and give each row `onToggle = { onToggle(todo.id, it) }` and `onRemove = { onRemove(todo.id) }`; make `LeftCount(todos: &List<Todo>)`; update the comments.
- [x] 2.3 Make `LargeTodoApp` in `examples/apps/todo/large.prism` remember `todoListOf(sampleTodos(1000))` and call `TodoScreen` as `TodoApp` does.
- [x] 2.4 Regenerate `examples/apps/todo/sessions/editing-the-row-layout-keeps-the-list.screen.prism.v2` from the new `screen.prism` with the same row edit and the same reordered imports.
- [x] 2.5 Run every todo session headless under `--check-allocations` (`example_app_sessions`); regenerate `adding-an-item-to-a-thousand-recomposes-every-row-once.stdout.snap`, whose second section gains `LargeTodoApp ran 1 skipped 0` (D5), and check that no other snapshot changes.

## 3. The reference program's counter (D6)

- [x] 3.1 Make `Counter(count: Int)` and `CounterLabel(count: Int)` in `examples/run/compose/counter.prism`, and compose `Counter(clicks.value)` in `examples/run/main.prism`; update both files' comments. `the_reference_program_runs` keeps its expected output.

## 4. Checks of the shape (D3)

- [x] 4.1 Add `toolkit_composables_take_no_state` to `crates/prism-cli/tests/library_tests.rs` (ui: "Toolkit composables take no state").
- [x] 4.2 Add the fixture `crates/prism-cli/tests/fixtures/ui/a-composable-taking-a-state-is-accepted` (ui: "A composable taking a state is accepted"), its `stdout.snap` read against the scenario's THEN.
- [x] 4.3 Add `the_examples_composables_take_no_state` to `crates/prism-cli/tests/fixture_tests.rs` (example-apps: "The examples' composables take no state").

## 5. README and records (D7)

- [x] 5.1 Rewrite the README's stale "Known limits" sentence and its vision bullet on state handles.
- [x] 5.2 Log the autonomous decisions in `docs/decisions-for-review.md`, mark C8 done in `docs/milestone-2-review-notes.md` (except (c), which `comparable-borrowing-lambdas` implements) and tick its `ROADMAP.md` line if it has one.

## 6. Verify

- [x] 6.1 Run the apply checks of `openspec/config.yaml`: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` on every file under `examples/`, `prism fmt --check examples/`, `prism run --check-allocations examples/run/main.prism`, and each UI entry under `prism run --check-allocations --headless`.
