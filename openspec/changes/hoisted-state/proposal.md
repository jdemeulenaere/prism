# Proposal: hoisted-state

## Why

The user asked for Compose's `value` plus `onValueChange: (T) -> Unit` shape while keeping `MutableState` (review item C8, `docs/milestone-2-review-notes.md`, 2026-10-20): composables take values and event callbacks, and states live in state holders that ordinary functions change, never in composable parameters. The toolkit already has that shape (`Button(onClick)`, `Checkbox(checked, onCheckedChange)`, `TextField(value, onValueChange)`), and `shareable-handlers` made callbacks forwardable and shareable. A state parameter is left only in the examples: `TodoScreen(todos: &MutableState<List<Todo>>)`, `LeftCount(todos: &State<List<Todo>>)`, the model's `addTodo` and `removeTodo` over three states, and `Counter(count: &State<Int>)` in `examples/run/compose/counter.prism`. The C8 plan's probe, a 1,000-item todo app written fully in the target shape and run on the release binary under `--check-allocations`, gave today's recomposition counts with no language or runtime change. The user agreed the plan's decisions (a), (b) and (d) on 2026-10-21; (c), comparable borrowing lambdas, is a separate change (`comparable-borrowing-lambdas`).

## What Changes

- **The todo app hoists its state into a holder** (user direction 2026-10-20). `model.prism` declares `TodoList { items: MutableState<List<Todo>>, nextId: MutableState<Int> }` with the extension functions `add(title)`, `toggle(id, done)` and `remove(id)`, which replace `addTodo` and `removeTodo`. The root composables (`TodoApp`, `LargeTodoApp`) remember a holder and call `TodoScreen(todos = list.items.value, onAdd = { list.add(it) }, onToggle = { id, done -> list.toggle(id, done) }, onRemove = { list.remove(it) })`.
- **Composables take values and `attached` callbacks.** `TodoScreen(todos: &List<Todo>, onAdd, onToggle, onRemove)`, `TodoRow(todo: &Todo, onToggle, onRemove)`, `FilterRow(selected, onSelect)` and `LeftCount(todos: &List<Todo>)`. The draft and the selected filter stay remembered in the screen, as element state. Toggling goes through the holder (decision (a), agreed 2026-10-21). Items keep `done: MutableState<Bool>` (decision (d), agreed 2026-10-21), so a toggle still reruns only its row and the count.
- **The reference program's counter takes its count as a value**: `Counter(count: Int)`, its label `CounterLabel(count: Int)`; the composition's content reads the state and passes its value; the click handler stays an ordinary function. Its output is unchanged.
- **A "state hoisting" requirement in `ui`**: toolkit composables take values and `attached` event callbacks, never a `State` or a `MutableState`. Guidance, checked by a library test; no new error (decision (b), agreed 2026-10-21), so Compose's deferred reads (a composable taking a state to read it late) stay accepted.
- **`example-apps` states the apps' shape**: the todo app's holder and value-taking composables, and a test that no composable under `examples/` takes a state.
- **README**: the stale "Known limits" sentence (state handles passed where Compose would pass `onSelect`) and the vision bullet describing states as `Copy` handles are rewritten.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `ui`: a new requirement, "Toolkit Composables Take Values and Callbacks" (state hoisting), with its library test and a scenario accepting a composable that takes a state.
- `example-apps`: the todo app holds its state in a `TodoList` holder; its composables take values and callbacks; no example composable takes a state.

## Impact

- `examples/apps/todo/{model,screen,large}.prism` and the reload copy `sessions/editing-the-row-layout-keeps-the-list.screen.prism.v2`; `examples/run/compose/counter.prism` and `examples/run/main.prism`.
- One session snapshot gains a line: `adding-an-item-to-a-thousand-recomposes-every-row-once` lists `LargeTodoApp ran 1` after `Add`, because the root now reads the hoisted list (D5); every count the scenarios name is unchanged.
- Tests: `crates/prism-cli/tests/library_tests.rs` (toolkit composables), `crates/prism-cli/tests/fixture_tests.rs` (example composables) and one `ui` fixture.
- No compiler, runtime or library change, and no compile-time cost.
