## MODIFIED Requirements

### Requirement: State Errors End the Program Where They Happen
The runtime errors of state, `state written during composition` and `state created during composition outside remember`, raised by the state library, and `field accessed while borrowed` for its values, MUST end the program as every runtime error does (execution, "Runtime Errors End the Program"), with the location of the program's access, write or creation that failed.

#### Scenario: Location of a write during composition
- **WHEN** `main.prism` declares `val Count: MutableState<Int> = mutableStateOf(0)`, `fun bump() { Count.value = 1 }` with the write on line 8 at column 5, and `compose fun Screen() { bump() }`, and `fun main() { val c = composition { Screen() } }` runs
- **THEN** stderr is exactly `panic: state written during composition` and `  at main.prism:8:5`, each followed by a newline, and the exit status is 101

#### Scenario: Location of a creation during composition
- **WHEN** `app/main.prism` creates a state during a pass outside `remember` with `val s = mutableStateOf(0)` in a composable on line 10, `mutableStateOf(0)` starting at column 13
- **THEN** stderr is exactly `panic: state created during composition outside remember` and `  at app/main.prism:10:13`, each followed by a newline, and the exit status is 101

### Requirement: States Owned by Data Run
A state object held by a struct, a list element or a local MUST be created, read, written and borrowed in place like any value, and when its owner drops it, its value MUST be dropped and its observation record released exactly once.

#### Scenario: Items holding their own states
- **WHEN** `struct Todo { val id: Int, val done: MutableState<Bool> }` is declared and `main` builds `val todos = mutableStateListOf(Todo(1, mutableStateOf(false)), Todo(2, mutableStateOf(true)))`, runs `todos[0].done.value = true`, `val removed = todos.removeAt(1)`, `println(removed.done.value)`, `var left = 0`, `for (t in todos) { if (!t.done.value) { left += 1 } }` and `println(left)`, with `--check-allocations`
- **THEN** stdout is `true` and `0`, one per line, and the exit status is 0

#### Scenario: A state holding a composition
- **WHEN** `compose fun Empty() { }` and `fun main() { val s = mutableStateOf(composition { Empty() }) }` run with `--check-allocations`
- **THEN** the program exits with status 0: dropping the state disposes the composition before live compositions are counted

#### Scenario: A top-level state
- **WHEN** `val Count: MutableState<Int> = mutableStateOf(1)` and `fun main() { Count.value += 1; println(Count.value) }` run with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: Live Runtime Objects Are Reported
Under `--check-allocations`, when `main` returns with no live composition, the program thread's live groups, slots, observation records, handlers (registrations) and nodes MUST be reported after the composition report and before the live allocations, one line per non-zero count in that order: `allocation check: groups still live at exit: <n>`, then `slots`, `observation records`, `handlers` and `nodes` alike. Any line MUST make the exit status 102. With a live composition, or without the option, none MUST be.

#### Scenario: A leaked group, cell and node are reported
- **WHEN** a Rust test leaks one group, one observation record and one node through the runtime's test hooks, with no composition live, and runs the program's finish report
- **THEN** the report is exactly the lines `allocation check: groups still live at exit: 1`, `allocation check: observation records still live at exit: 1` and `allocation check: nodes still live at exit: 1`

#### Scenario: A leaked handler is reported
- **WHEN** a Rust test keeps one value for a group through the runtime's test hooks and never releases it, with no composition live, and runs the program's finish report
- **THEN** the report is exactly the line `allocation check: handlers still live at exit: 1`

#### Scenario: An app that ends cleanly reports nothing
- **WHEN** `fun main() { runApp(width = 200, height = 100) { val c = remember { mutableStateOf(0) }; Text("n = ${c.value}") } }` runs with `import /prism/compose/ui` and `import /prism/compose/material3` under `prism run --check-allocations --headless`
- **THEN** stderr is empty and the exit status is 0

## REMOVED Requirements

### Requirement: Retired Cells Are Freed Before the Allocation Check
**Reason**: There are no retired cells: a dropped state drops its value at once. Top-level states are dropped with the top-level values before the check.
**Migration**: The scenarios "A state holding a composition" and "A top-level state" move to "States Owned by Data Run" and hold through the ordinary release of top-level values and locals.

