## ADDED Requirements

### Requirement: Observable Reads Are Durable
The result of a call of a function or getter annotated `@ObservableRead` (standard-library, "Observable Reads") MUST be a durable root for composable arguments and the captures of kept closures, whatever its receiver, with the steps below it classified as for any durable place. A borrow returned by any other call MUST stay not durable (`E4037`).

#### Scenario: A getter without the annotation rejected
- **WHEN** `struct Box { var title: String }`, `fun Box.name(): &String = &title` and `compose fun Label(s: &String) { }` are declared and `compose fun A(b: &Box, s: &MutableState<String>) { Label(s.value); Label(b.name()) }` is checked
- **THEN** the type checker accepts `Label(s.value)` and emits `E4037` at `b.name()`, labelling a borrow returned by `name`

## REMOVED Requirements

### Requirement: Values Written Into a State Escape
**Reason**: A state's setter is a library function whose parameter is an ordinary by-value `T`, and type arguments hold no borrows, so the general rules already reject a value holding a borrow.
**Migration**: None.
