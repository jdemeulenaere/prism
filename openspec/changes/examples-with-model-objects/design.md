# Design: examples-with-model-objects

## Context

See `proposal.md`. Last packet of C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21), which lists "examples adapted (the counter with a remembered model and methods, the todo list over `List<Rc<Todo>>` with `{ todo.toggle() }` in its rows)". Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990` plus the seven earlier C9 packets, which change `example-apps` too (`composable-arguments-outlive` rewrote "Rows Toggle and Remove Their Item", "Filtering Items", "The Examples Hoist Their State" and the 1,000-item rows requirement). The MODIFIED blocks here were copied from the current main text and are re-based on the landed packets before applying.

**Dependencies.** All seven earlier packets: field defaults (`CounterModel()`), writable fields and shares (`Rc<Todo>`, `var nextId`), the outlives rule (`{ todo.toggle() }` in rows), and the state library (`mutableStateListOf`).

**Reconciliation (apply, 2026-10-22).** Re-based on `e292d0f2` (all seven earlier packets archived). `composable-arguments-outlive` and `library-state` had already moved most of the todo app: `Todo` with `toggle`, `TodoList` over `SnapshotStateList<Rc<Todo>>` with `add` and `remove`, rows toggling in place, `TodoRow(todo, onRemove: &() -> Unit)`, `FilterRow(selected, onSelect: &(Filter) -> Unit)`, `LeftCount(list)`, and `TextField(value = draft.value, ...)` without a copy. What remained, and what this change does: the counter's `CounterModel` (D1); field defaults in the todo model (`done = mutableStateOf(false)`, `items = mutableStateListOf()`), `nextId` as a plain `var` field instead of a state, and `remember { TodoList() }` in `TodoApp` (D2); the reference program's handler writing `count.value += 1` (D3); the `ui` scenarios that still copied a state's string (D5) and the user's counter sketch as a `ui` scenario (D6); the documents (D4). The MODIFIED blocks of `example-apps` were copied again from the main text: "The Todo App Adds Items From Its Text Field" no longer names `toggle` as a function of the list, and "The Examples Hoist Their State" names the remembered `TodoList` instead of "the holder". The tour keeps its single-value states (D3), and `todoListOf` stays for the 1,000-item screen. Every example session passed unchanged, recomposition counts included (no snapshot moved).

## Goals / Non-Goals

**Goals:**
- Examples that read as Kotlin and Compose code with model objects: remembered models, methods on them, callbacks that call methods of the items they were given.
- The same sessions, recomposition counts and frame targets as after `composable-arguments-outlive` and `library-state`.

**Non-Goals:**
- New apps or new toolkit composables; `by` delegation (C3).

## Decisions

### D1. The counter remembers a model object (user direction 2026-10-21)

```
struct CounterModel { val count: MutableState<Int> = mutableStateOf(0) }
fun CounterModel.inc() { count.value += 1 }
fun CounterModel.reset() { count.value = 0 }

compose fun Counter() {
    val counter = remember { CounterModel() }
    Column(...) {
        Button(onClick = { counter.inc() }) { Text("Count: ${counter.count.value}") }
        Button(onClick = { counter.reset() }, enabled = counter.count.value > 0) { Text("Reset") }
    }
}
```

The callbacks capture a pointer to the remembered model (durable); its sessions are unchanged.

### D2. The todo app's model objects (user direction 2026-10-21 for `List<Rc<Todo>>` and `{ todo.toggle() }`; the rest autonomous)

`Todo` holds `val id: Int`, `val title: String` and `val done: MutableState<Bool> = mutableStateOf(false)`, with `fun Todo.toggle()`. `TodoList` holds `val items: SnapshotStateList<Rc<Todo>> = mutableStateListOf()` and `var nextId: Int = 1` (a plain field: nothing shows it, so it needs no state), with `add(title)` and `remove(id)`; `todoListOf(todos)` and `sampleTodos(count)` build lists for the 1,000-item screen. `TodoApp` remembers `TodoList()` and composes `TodoScreen(list)`; `TodoScreen` keeps the draft and the filter as remembered states, shows `TextField(value = draft.value, onValueChange = { draft.value = it })` with no copy (`library-state` D13), adds through `list.add(draft.value.clone())` (the list owns its titles), and shows `TodoRow(todo, onRemove = { list.remove(todo.id) })` per shown item, keyed by its identifier; `TodoRow` toggles in place (`Checkbox(checked = todo.done.value, onCheckedChange = { todo.toggle() })`); `FilterRow(selected, onSelect)` and `LeftCount(list)` stay.

Rejected: **`nextId` as a state**: a state is for values a composable shows; Kotlin code would keep a plain counter.

### D3. The tour and the reference program (autonomous)

The tour's remembered states become model objects only where it keeps more than one related value; its callbacks are references since `composable-arguments-outlive`. The reference program keeps its `Rc`-shared counter, which shows the share an escaping closure takes.

The reference program's click handler writes `count.value += 1` through its `Rc` share instead of `count.update { it + 1 }`, as Kotlin code would; `update` stays in the library.

### D4. Documents (autonomous)

README: the vision bullet becomes (as applied, with the `CounterModel` declaration as its example) "State objects (`MutableState<T>`) are ordinary library values that model objects own; composables take references to them and event callbacks (`onClick: &() -> Unit`), and whatever a composable is given outlives it"; the allocation check's list names observation records; the examples list describes the model objects. AGENTS.md §3 lines of `example-apps` and `ui` follow. `docs/milestone-2-review-notes.md` marks C9 done with the packets' names; `ROADMAP.md` ticks the C9 item and lists the packets' follow-ups.

### D5. The `ui` scenarios read a state's string without a copy (autonomous)

"Text of a state's string", "Typing into a text field" and "A text field is hit where it is drawn" (and the fixtures sharing their apps, and the window input test) wrote `name.value.clone()`, the workaround from before `library-state`: a state's getter is durable and a written value is kept for the compositions that read it, so `Text(name.value)` and `TextField(value = name.value, ...)` are what Compose code writes. Rejected: leaving the scenarios as they were, which would teach a copy that is no longer needed.

### D6. The user's counter sketch is a `ui` scenario (autonomous)

The sketch from the C9 discussion (`CounterModel` with `count`, `inc()` and `dec()`, `val counter = remember { CounterModel() }`, `Button(onClick = { counter.inc() })` in a `Row`, the count shown through `counter.count.value`) becomes "A remembered model's methods in callbacks" under "Toolkit Composables Take Values and Callbacks", run headless under the allocation check, so it keeps compiling. The counter app keeps `inc` and `reset` in a `Column` (D1), since its sessions and scenarios click `Count: <n>` and `Reset`. Rejected: rewriting the counter app as the sketch (`-`, the count, `+`), which would change its scenarios and the README's screenshot for no gain in coverage.

The sketch as written in Kotlin differs from Prism in three places, all outside this change: a field declares its type (`val count = mutableStateOf(0)` is `E2001`), methods are extension functions (`fun inc()` inside the struct body is `E2001`, and there is no `class`), and there is no `++` (`E2001` with help for `+= 1`).

## Risks / Trade-offs

- **[Session snapshots]** → dumps keyed by text and kind are unchanged; `dump recompositions` sections name the same composables, and the counts are those `composable-arguments-outlive` pinned. Confirmed at apply: every session passed without a snapshot change.
- **[Frames]** → `app_frame_timing` on an idle machine, against the examples at `e292d0f2` with the same binary run right before: frames that change nothing allocate nothing and live allocations stay constant (met); the counter's frame 0.003 ms median; the paced toggle's frame p99 4.08 ms (4.23 ms before), typing's recomposition median 2.089 ms (2.089 ms before) and frame p99 5.1 ms (5.3 ms before), the same three paced misses as before the change (the `ROADMAP.md` follow-up of `strong-skipping`); the first frame 48.8 ms cold (49.7 ms before), 5.2 ms warm.

## Migration Plan

Examples, fixtures and documents only. Compile-time cost: none; no compiler, runtime or library code changes, so `compile_timing` gains no shape.

## Open Questions

None.
