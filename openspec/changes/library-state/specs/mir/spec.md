## REMOVED Requirements

### Requirement: State Operations Are Calls
**Reason**: State operations are calls of library functions, lowered as any call; the library's own bodies call the compose runtime's observation entry points.
**Migration**: None.

### Requirement: Flags Outside Composition End With Their Scope
**Reason**: State flags are removed; a borrow of a state's value is a borrow of a guarded field, whose accesses follow mir "Field Accesses Are Calls Around Their Scope".
**Migration**: None.
