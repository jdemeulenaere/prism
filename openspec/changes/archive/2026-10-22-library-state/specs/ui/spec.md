## MODIFIED Requirements

### Requirement: Handlers Run Outside Composition
Handlers MUST run as handlers of the app's composition, outside any pass, so they may write states and create them; a state a handler creates belongs to whatever holds its state object.

#### Scenario: A handler creates and writes a state
- **WHEN** a headless app composes `Button(onClick = { val s = mutableStateOf(41); s.value += 1; println(s.value) }) { Text("go") }` under `--check-allocations`, and its script is `click "go"`
- **THEN** stdout is `42` and a newline, and the exit status is 0: the state, dropped with the handler's local, drops its value and releases its observation record at once

### Requirement: A Removed Item's Handlers Never Reach Its Freed State
When a pass removes the groups of an item whose handlers captured the item's states, their nodes and the handlers those groups own MUST be released before the item's states are freed, so no event reaches a handler of a freed state.

#### Scenario: Removing an item with its own state
- **WHEN** the app of "A row's checkbox writes its item's own state" with its items in `remember { mutableStateListOf(...) }` iterated by `for (item in items)`, also composes `Button(onClick = { items.removeAt(0) }) { Text("remove first") }` below its rows, runs under `--check-allocations`, and its script is `click checkbox 1`, `click "remove first"`, `click checkbox 1` and `dump`
- **THEN** stderr is empty, the exit status is 0, and the dump shows one row, `b`, with its checkbox checked
