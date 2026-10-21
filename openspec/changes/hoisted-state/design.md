# Design: hoisted-state

## Context

See `proposal.md` for motivation. This change implements review item **C8** (`docs/milestone-2-review-notes.md`, "Candidate improvements" and "C8 plan"): the user's direction of 2026-10-20 to keep `MutableState` while composables take `T` and a change callback, as in Compose, and the plan's decisions (a), (b) and (d), which the user agreed on 2026-10-21. Decision (c), comparable borrowing lambdas, was agreed the same day as a separate change (`comparable-borrowing-lambdas`) and is not part of this one. Decisions the user took are marked **(user direction 2026-10-20)** or **(user, 2026-10-21)**; every other decision the user might take differently is **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Compile-time cost.** None of the decisions below changes the compiler, the runtime or the library; they rewrite example code and add tests. No stage or analysis is added, so `compile_timing.rs` gets no shape.

**Baseline.** The main specs as of `1900b99f` (`shareable-handlers` archived: attached function values are `Copy` handles, so a composable forwards and shares its callbacks). `openspec validate hoisted-state --strict` is clean.

Current state:

- **The toolkit** already takes values and `attached` callbacks: `Button(onClick)`, `Checkbox(checked, onCheckedChange)`, `TextField(value, onValueChange)`, `Modifier.clickable(onClick)`, `Modifier.toggleable(value, onValueChange)` (`ui`, "The toolkit's handler parameters in the ABI"). No public toolkit composable takes a state, but nothing checks it.
- **The todo app** (`examples/apps/todo`): `TodoApp` remembers `mutableStateOf<List<Todo>>(listOf())` and calls `TodoScreen(todos: &MutableState<List<Todo>>)`, which remembers the draft, the filter and `nextId` and calls `addTodo(todos, draft, nextId)` and `removeTodo(todos, id)` (`model.prism`); `LeftCount(todos: &State<List<Todo>>)`; `TodoRow(todo, onToggle, onRemove)` and `FilterRow(selected, onSelect)` already take values and callbacks.
- **The reference program** (`examples/run/main.prism`) composes `Counter(clicks)` over `Counter(count: &State<Int>)` and `CounterLabel(count: &State<Int>)`, clicks twice through `clicker(count: &MutableState<Int>)` (a weak reference), and prints `counter 1`, `count 0`, `count 2` and `true`.
- **The C8 probe** (the plan's 1,000-item app in the target shape, on the release binary, under `--check-allocations`): a toggle reruns one row and the count, typing skips every row and the count, an add reruns every row once, with no leak.

## Goals / Non-Goals

**Goals:**
- Every composable of the examples takes values (`T`, `&T`, model objects holding their own state) and `attached` callbacks; states live in state holders that ordinary functions change.
- The apps' behaviour and the recomposition counts their scenarios name stay the same.
- The toolkit's shape is stated as a requirement and checked.

**Non-Goals:**
- A compile error or warning for composables taking states (decision (b)).
- Deferred-read provider lambdas (`LeftCount(left: () -> Int)`) that skip: `comparable-borrowing-lambdas` (decision (c)).
- Immutable items (`Todo(id, title, done: Bool)` replaced in the list): decision (d) keeps the per-item state.
- Reading `todo.done` without `.value` through delegated properties (`by`, review item C3).

## Decisions

### D1: A state holder with ordinary functions (user direction 2026-10-20)

`model.prism` declares `package struct TodoList { val items: MutableState<List<Todo>>; val nextId: MutableState<Int> }`, as Compose's hoisted state classes, and three extension functions in place of `addTodo` and `removeTodo`: `TodoList.add(title: String)` (an empty title adds nothing), `TodoList.toggle(id: Int, done: Bool)` and `TodoList.remove(id: Int)`. `todoListOf(todos: List<Todo>): TodoList` builds a holder numbering new items after the given ones (`size + 1`, as `TodoScreen` did). The root composables remember a holder and give the screen the items' value and three callbacks: `TodoScreen(todos = list.items.value, onAdd = { list.add(it) }, onToggle = { id, done -> list.toggle(id, done) }, onRemove = { list.remove(it) })`. `nextId` moves from the screen into the holder, since it is model state; the draft and the selected filter stay remembered in the screen, as Compose keeps element state where it is used. The screen clears the draft after calling `onAdd`, so the holder takes a title rather than the draft's state.

- *Compile-time cost:* none (example code).
- *Rejected:* `TodoScreen(list: &TodoList)` taking the holder (keeps the root out of an add's recomposition, see D5, but ties the screen to one holder type; Compose screens take values and callbacks); the states as separate remembered locals of the root (no holder, which C8 asked for); `add` returning whether it added, for the screen to clear the draft only then (an empty draft is already empty).

### D2: Toggling goes through the holder (user, 2026-10-21, decision (a))

`TodoScreen` takes `onToggle: attached (Int, Bool) -> Unit` and gives each row `onToggle = { onToggle(todo.id, it) }`; the holder's `toggle` finds the item and writes its state. Unidirectional data flow, as the plan recommended; the forwarding handle per row costs about 7 ns per screen pass and keeps its handle across passes (equal captures), so rows still skip.

- *Rejected:* the screen writing `todo.done.value = it` itself (also common in Compose with model classes).

### D3: Guidance and tests, no new error (user, 2026-10-21, decision (b))

`ui` gains the requirement "Toolkit Composables Take Values and Callbacks": toolkit composables take values and `attached` event callbacks, never a `State` or `MutableState`. It is checked by tests rather than by the compiler, since a compile error would forbid Compose's own deferred-read pattern (a composable taking a state to read it as late as possible); a `ui` fixture pins that such a composable is accepted and recomposes alone when the state changes. Two tests check the shape **(autonomous)**:

- `library_tests.rs`, `toolkit_composables_take_no_state`: the public composables of `/prism/compose/{ui,foundation,layout,material3}`, read from their ABIs (parameters, receiver and context), name neither `State` nor `MutableState` anywhere in their types, including inside function types.
- `fixture_tests.rs`, `the_examples_composables_take_no_state`: every `compose fun` parsed under `examples/`, whatever its visibility, likewise.

- *Compile-time cost:* none; the tests run in `cargo test`.
- *Rejected:* a compiler warning (the compiler has no warnings, and it would be the rule (b) declined); checking only the toolkit (the examples are where the shape was missing); a text search of the sources (misses nothing today but reads comments and strings).

### D4: Items keep their own state (user, 2026-10-21, decision (d))

`Todo` keeps `done: MutableState<Bool>`, as Compose's `var done by mutableStateOf(false)` in a model class. Rows take the item (`&Todo`), not `done = todo.done.value`, so a toggle reruns the row and `LeftCount`, which read the item's state themselves, and not the screen.

- *Rejected:* immutable items replaced in the list, which would rerun every row per toggle, since skipping compares borrowed items by identity (`strong-skipping`).

### D5: The root reruns when the list changes (autonomous)

The root composable now reads `list.items.value`, so an add or a remove writes a state the root read: `adding-an-item-to-a-thousand-recomposes-every-row-once` lists `apps/todo/large::LargeTodoApp ran 1 skipped 0` in its second section, besides today's `TodoScreen ran 1`, `TodoRow ran 1001` and `LeftCount ran 1`. Every count the scenarios name is unchanged, and the toggle and typing sessions are byte-identical; the root is one call. The snapshot is regenerated with that line, which is how Compose behaves when a root reads hoisted state.

- *Rejected:* the screen taking the holder (D1), or the list through a provider lambda (`todos: () -> &List<Todo>`), which needs `comparable-borrowing-lambdas` and is not Compose's shape for a list.

### D6: The reference counter takes a value and no callback (autonomous)

`examples/run/compose/counter.prism` becomes `Counter(count: Int)` and `CounterLabel(count: Int)`: the composition's content reads the state (`composition { Counter(clicks.value) }`) and passes its value down. The C8 plan suggested `Counter(count: Int, onIncrement: attached () -> Unit)`, but the reference program has no input: nothing would call `onIncrement`, so the parameter would be dead code. The click stays the ordinary function `clicker`, whose weak reference shows how a handler kept outside a composition reaches a state. The output is unchanged: the second pass reruns `Counter` and `CounterLabel` with `2` and skips `CounterTitle(1)`.

- *Rejected:* an unused `onIncrement`; a `SideEffect` calling `onIncrement` (writes state from an effect and changes the program's output); moving the counter into a headless UI app (the reference program runs without `--headless`).

### D7: README (autonomous)

"Known limits" drops the stale sentence about passing state handles where Compose would pass `onSelect` (fixed by `shareable-handlers`) and the claim that rows recompose with their list (fixed by `strong-skipping`), keeping the limit that remains: an add or a remove reruns every row once, with no per-element versions. The vision bullet describing `State<T>` as a `Copy` ID (stale since `owned-state`) describes owned states in holders, composables taking values and callbacks, and generational handles as a runtime detail.

## Review Notes

Found by the review (2026-10-21), beside the decision each refines:

- **D2: one more environment per row.** The row's forwarding callbacks `{ onToggle(todo.id, it) }` and `{ onRemove(todo.id) }` each capture a handle and an identifier, two words, so each keeps an allocated environment, where `{ todo.done.value = it }` fitted in one word: the 1,000-item screen holds about 1,000 more live allocations (64,176 instead of 63,174 after each frame), still constant across frames, and its first frame allocates as many more. A toggle's `TodoList.toggle` scans the list until it finds the item and stops there; on 1,000 items that is a few microseconds, invisible beside the event's dispatch.
- **D3: reload copies are checked too.** The sessions' reload copies (`editing-the-row-layout-keeps-the-list.screen.prism.v2`, `relabelling-keeps-the-count.main.prism.v2`) are full example sources that a hot-reload session swaps in, so `the_examples_composables_take_no_state` reads them with the `.prism` files. Both tests were checked against regressions: a toolkit composable taking `attached (&State<Int>) -> Unit`, an example composable with a `MutableState<Int>` receiver, one taking `Heap<State<Int>>?` and a reload copy taking `&State<Int>` each fail them.
- **The `ui` requirement's wording.** Toolkit composables also take content lambdas, so the requirement names three kinds of parameter (values, composable content, `attached` callbacks) and states the rule as MUST NOT.

## Measurements

**Frames (review, release build, headless, the machine shared with another agent's builds).** An A/B of `large.prism` before (`764c20c4`) and after this change, alternating four times over 100 toggles and 100 keystrokes paced 30 ms apart, shows no difference beyond the run-to-run spread: toggle recomposition medians 0.11 to 0.20 ms either way, typing recomposition medians 1.2 to 2.4 ms either way, frame p99 4.1 to 6.1 ms either way. `app_frame_timing` meets the toggle recomposition, counter, idle, allocation, resize and first-frame targets (44.4 ms cold, 4.3 ms warm) and misses the paced toggle frame p99 and the typing targets, as `strong-skipping` did on a clocked-down core, with the same numbers before the change; back to back, a toggle's frame takes 0.18 ms median and 0.44 ms p99.

## Risks / Trade-offs

- [The add session's snapshot changes] → D5: one added line, explained; the scenario's counts hold.
- [The reload session's copy of `screen.prism`] → `editing-the-row-layout-keeps-the-list.screen.prism.v2` is regenerated from the new screen with the same row edit and the same reordered imports, so the reload still keeps the items, the check, the draft and the focus.
- [The window test `app_windows.rs` copies the todo files] → it copies them by name, which are unchanged.
