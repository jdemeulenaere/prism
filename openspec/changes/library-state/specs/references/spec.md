## ADDED Requirements

### Requirement: Observable Reads Are Durable
The result of a call of a function or getter annotated `@ObservableRead` (standard-library, "Observable Reads") MUST be a durable root for composable arguments and the captures of kept closures, whatever its receiver, with the steps below it classified as for any durable place. A borrow returned by any other call MUST stay not durable (`E4037`).

#### Scenario: A getter without the annotation rejected
- **WHEN** `struct Box { var title: String }`, `fun Box.name(): &String = &title` and `compose fun Label(s: &String) { }` are declared and `compose fun A(b: &Box, s: &MutableState<String>) { Label(s.value); Label(b.name()) }` is checked
- **THEN** the type checker accepts `Label(s.value)` and emits `E4037` at `b.name()`, labelling a borrow returned by `name`

## MODIFIED Requirements

### Requirement: Arguments Reached Through an Rc Keep a Share
A reference argument that is not durable, but whose path dereferences an `Rc` after its last step that is not durable and is durable from there on, MUST be passed as the contents of a share the composition keeps for the call: the group open at the call MUST keep a share of that `Rc` until the call runs again with another one, released at the end of that pass, and keep the same share when the call runs again with a share of the same allocation.

#### Scenario: Rows given shared items of a state's list
- **WHEN** `struct Todo { val id: Int, val title: String }`, `compose fun Row(t: &Todo) { println("row ${t.title}") }` and `compose fun Rows(items: &SnapshotStateList<Rc<Todo>>) { for (t in items) { key(t.id) { Row(t) } } }` are declared and `fun main() { val items = mutableStateListOf(Rc(Todo(1, "a")), Rc(Todo(2, "b"))); val c = composition { Rows(items) }; items.add(Rc(Todo(3, "c"))); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `row a`, `row b`, `row c` and `true`, one per line, and the exit status is 0: the first two rows keep their shares and skip, and only the new one runs

## REMOVED Requirements

### Requirement: Values Written Into a State Escape
**Reason**: A state's setter is a library function whose parameter is an ordinary by-value `T`, and type arguments hold no borrows, so the general rules already reject a value holding a borrow.
**Migration**: None.
