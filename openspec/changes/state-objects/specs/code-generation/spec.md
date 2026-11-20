## MODIFIED Requirements

### Requirement: Caller-Tracking Functions Take Their Call's Location
A call of a function annotated `@TrackCaller`, or of a member that tracks its caller (standard-library, "Library Annotations"), MUST pass the location of the call as a hidden last argument, and inside such a function every located run-time error (an external's error, a field access conflict) and every call of another function or member that tracks its caller MUST use that location instead of its own. A call through a class or an interface table MUST pass it as the last argument of the indirect call, a register argument where the platform's convention gives one: no store to memory, and nothing more for a call of a member that does not track its caller.

#### Scenario: A state written during composition is located at the program's write
- **WHEN** `fun reset(s: MutableState<Int>) { s.value = 0 }` and `compose fun Bad(s: MutableState<Int>) { reset(s) }` are declared in `app/main.prism`, `s.value = 0` starting at line 7, column 35, and `fun main() { val s = mutableStateOf(1); val c = composition { Bad(s) } }` runs
- **THEN** stderr is exactly `panic: state written during composition` and `  at app/main.prism:7:35`, each followed by a newline, and the exit status is 101: the write is a call of `MutableState.value#set` through the interface's table, which passes its location to `SnapshotMutableStateImpl`'s setter
