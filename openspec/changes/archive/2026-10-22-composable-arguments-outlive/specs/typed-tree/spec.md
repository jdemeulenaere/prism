## ADDED Requirements

### Requirement: Kept Arguments and Captures Are Recorded
The typed tree MUST record, for each reference argument of a composable call, whether it is durable, passed through a share (with the `Rc` place shared) or moved into the composition, and for each capture of a closure the composition keeps, whether it is copied, a pointer, a share or moved. `prism dump-typed-tree` MUST print them (`durable`, `share`, `moved`; `copy`, `pointer`, `share`, `move`).

#### Scenario: A row's argument and its callback's captures
- **WHEN** `prism dump-typed-tree` runs on a file declaring `struct Todo { val id: Int, var done: Bool }`, `compose fun Row(t: &Todo, onClick: &() -> Unit) { }` and `compose fun Rows(items: &MutableState<List<Rc<Todo>>>) { for (t in items.value) { Row(t, onClick = { t.done = true; println(t.id) }) } }`
- **THEN** the first argument of `Row` is printed as `share`, the closure as `moved`, and its capture of `t` as `share`

## REMOVED Requirements

### Requirement: Weak Captures Are Recorded
**Reason**: Weak captures are removed.
**Migration**: See "Kept Arguments and Captures Are Recorded".

### Requirement: Attaching and Lending Handlers Are Coercions
**Reason**: `attached` is removed; a function reference needs no coercion, and a closure given to a composable is recorded as moved.
**Migration**: See "Kept Arguments and Captures Are Recorded".

## MODIFIED Requirements

### Requirement: State Built-Ins Are Identified
Calls of `mutableStateOf` and `update` MUST be calls of their built-ins, with their declared type arguments, the value type first. A call of `SideEffect` MUST be a call of its declaration.

#### Scenario: An update call
- **WHEN** `fun f(s: &MutableState<List<Int>>) { s.update { v -> v } }` is checked and its typed tree dumped
- **THEN** the call is a call of the built-in `update` with type argument `List<Int>`, a shared receiver borrow of `*s` as its receiver and the closure as its argument

#### Scenario: A side effect in the tree
- **WHEN** `compose fun C() { SideEffect { } }` is checked and its typed tree dumped
- **THEN** the call is a call of the declaration `prism/compose/runtime::SideEffect` with the closure, kept by the composition, as its argument
