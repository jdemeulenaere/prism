# Proposal: examples-with-model-objects

## Why

C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21: "Please plan for it, implement it and adapt the examples accordingly") ends with the examples written in the style the change enables: "the counter with a remembered model and methods, the todo list over `List<Rc<Todo>>` with `{ todo.toggle() }` in its rows". The earlier packets keep the examples running with the least change; this one rewrites them as the model objects Kotlin and Compose code would use, and updates the documents that describe them.

Last C9 packet, after all seven others.

## What Changes

- **The counter** (user direction 2026-10-21) keeps its count in a remembered model object with methods: `struct CounterModel { val count: MutableState<Int> = mutableStateOf(0) }`, `fun CounterModel.inc()`, `fun CounterModel.reset()`, and `Counter()` remembers `CounterModel()` and calls `counter.inc()` and `counter.reset()` from its buttons.
- **The todo app** (user direction 2026-10-21): `Todo` holds `val done: MutableState<Bool> = mutableStateOf(false)` and has `toggle()`; `TodoList` holds `val items: SnapshotStateList<Rc<Todo>> = mutableStateListOf()` and `var nextId: Int = 1`, with `add(title)` and `remove(id)`; the screen remembers `TodoList()`; rows toggle in place (`onCheckedChange = { todo.toggle() }`) and forward `onRemove`; `FilterRow` shares `onSelect`; `LeftCount(list)`. The 1,000-item screen builds its sample list with the same model.
- **The tour and the reference program** use model objects where they keep state, and callbacks as references.
- **Documents**: README (the vision bullet on states and `attached` callbacks, the examples list, the allocation check's wording), AGENTS.md §3 (`example-apps`, `ui`), `docs/milestone-2-review-notes.md` (C9 done), `ROADMAP.md` (the C9 item and its follow-ups), and the review summary of `docs/decisions-for-review.md`.
- **Not in scope**: new example apps; delegated properties (`var count by remember { ... }`, C3).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `example-apps`: the counter's model object, the todo app's model objects and holder, and the rule that the examples' state lives in model objects with methods.

## Impact

- `examples/apps/counter/main.prism`, `examples/apps/todo/{model,screen,large}.prism` and the sessions' reload copies, `examples/demo/ui/ui.prism`, `examples/run/compose/counter.prism`, `examples/run/main.prism`; session snapshots whose output names composables or lines that move.
- `README.md`, `AGENTS.md`, `ROADMAP.md`, `docs/milestone-2-review-notes.md`, `docs/decisions-for-review.md`.
- No compiler, runtime or library change and no compile-time cost.
