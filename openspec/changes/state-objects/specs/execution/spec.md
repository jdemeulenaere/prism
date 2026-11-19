## MODIFIED Requirements

### Requirement: State Errors Are Located Where They Happen
`state created during composition outside remember` MUST be raised with the location of the program's call of `mutableStateOf` or `mutableStateListOf`. `state written during composition` is raised by a member of the state library and, until members track their caller, MUST be located at that member's check in the library's source. Uncaught, both MUST end the program as every runtime error does (execution, "Runtime Errors End the Program").

#### Scenario: Location of a write during composition
- **WHEN** `main.prism` declares `val Count: MutableState<Int> = mutableStateOf(0)`, `fun bump() { Count.value = 1 }` and `compose fun Screen() { bump() }`, and `fun main() { val c = composition { Screen() } }` runs
- **THEN** stderr is `panic: state written during composition` and `  at prism/compose/runtime/state.prism:` followed by the line and column of the setter's check, and the exit status is 101

#### Scenario: Location of a creation during composition
- **WHEN** `app/main.prism` creates a state during a pass outside `remember` with `val s = mutableStateOf(0)` in a composable on line 10, `mutableStateOf(0)` starting at column 13
- **THEN** stderr is exactly `panic: state created during composition outside remember` and `  at app/main.prism:10:13`, each followed by a newline, and the exit status is 101
