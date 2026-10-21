# Design: examples-with-model-objects

## Context

See `proposal.md`. Last packet of C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21), which lists "examples adapted (the counter with a remembered model and methods, the todo list over `List<Rc<Todo>>` with `{ todo.toggle() }` in its rows)". Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990` plus the seven earlier C9 packets, which change `example-apps` too (`composable-arguments-outlive` rewrote "Rows Toggle and Remove Their Item", "Filtering Items", "The Examples Hoist Their State" and the 1,000-item rows requirement). The MODIFIED blocks here were copied from the current main text and are re-based on the landed packets before applying.

**Dependencies.** All seven earlier packets: field defaults (`CounterModel()`), writable fields and shares (`Rc<Todo>`, `var nextId`), the outlives rule (`{ todo.toggle() }` in rows), and the state library (`mutableStateListOf`).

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

### D4. Documents (autonomous)

README: the vision bullet becomes "State objects (`MutableState<T>`) are ordinary library values that model objects own; composables take references to them and event callbacks (`onClick: &() -> Unit`), and whatever a composable is given outlives it"; the allocation check's list names observation records; the examples list describes the model objects. AGENTS.md §3 lines of `example-apps` and `ui` follow. `docs/milestone-2-review-notes.md` marks C9 done with the packets' names; `ROADMAP.md` ticks the C9 item and lists the packets' follow-ups.

## Risks / Trade-offs

- **[Session snapshots]** → dumps keyed by text and kind are unchanged; `dump recompositions` sections name the same composables, and the counts are those `composable-arguments-outlive` pinned.

## Migration Plan

Examples only.

## Open Questions

None.
