## MODIFIED Requirements

### Requirement: State Errors Are Located Where They Happen
`state created during composition outside remember` MUST be raised with the location of the program's call of `mutableStateOf` or `mutableStateListOf`. `state written during composition` from a write of a state's `value` MUST be located at the program's write: the setter is a member that tracks its caller (standard-library, "Library Annotations"). A change of a state list during a pass MUST be located at the check in the library's member until `MutableList`'s members track their caller. Uncaught, both MUST end the program as every runtime error does (execution, "Runtime Errors End the Program").

#### Scenario: Location of a write during composition
- **WHEN** `main.prism` declares `val Count: MutableState<Int> = mutableStateOf(0)`, `fun bump() { Count.value = 1 }` and `compose fun Screen() { bump() }`, and `fun main() { val c = composition { Screen() } }` runs
- **THEN** stderr is `panic: state written during composition` and `  at main.prism:` followed by the line and column of `Count.value = 1`, and the exit status is 101

#### Scenario: Location of a creation during composition
- **WHEN** `app/main.prism` creates a state during a pass outside `remember` with `val s = mutableStateOf(0)` in a composable on line 10, `mutableStateOf(0)` starting at column 13
- **THEN** stderr is exactly `panic: state created during composition outside remember` and `  at app/main.prism:10:13`, each followed by a newline, and the exit status is 101
