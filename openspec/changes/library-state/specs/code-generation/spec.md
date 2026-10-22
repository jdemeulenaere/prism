## ADDED Requirements

### Requirement: Caller-Tracking Functions Take Their Call's Location
A call of a function annotated `@TrackCaller` MUST pass the location of the call as a hidden last argument, and inside such a function every located run-time error (an external's error, a field access conflict) and every call of another `@TrackCaller` function MUST use that location instead of its own.

#### Scenario: A state written during composition is located at the program's write
- **WHEN** `fun reset(s: &MutableState<Int>) { s.value = 0 }` and `compose fun Bad(s: &MutableState<Int>) { reset(s) }` are declared in `app/main.prism`, `s.value = 0` starting at line 4, column 37, and `fun main() { val s = mutableStateOf(1); val c = composition { Bad(s) } }` runs
- **THEN** stderr is exactly `panic: state written during composition` and `  at app/main.prism:4:37`, each followed by a newline, and the exit status is 101

## REMOVED Requirements

### Requirement: State Handles Are One Word
**Reason**: States are library structs, laid out as any struct (their value inline, then their observation word).
**Migration**: None.

### Requirement: State Objects Travel as Words
**Reason**: There are no intrinsic state handles: a state object is a struct, passed as any struct of its layout.
**Migration**: None.

### Requirement: State Operations Call the Compose Runtime
**Reason**: The library's functions call the observation entry points as any external.
**Migration**: None.

### Requirement: Cell Records Compare by Equality Glue
**Reason**: There are no cells; the library compares values with `structurallyEqual`, whose code is the type's equality glue.
**Migration**: None.

### Requirement: Dropping a State Object Retires Its State
**Reason**: A state's drop glue drops its value and runs its observer's drop hook, which releases its record, as any struct's glue.
**Migration**: None.
