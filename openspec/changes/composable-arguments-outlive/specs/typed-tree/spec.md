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
