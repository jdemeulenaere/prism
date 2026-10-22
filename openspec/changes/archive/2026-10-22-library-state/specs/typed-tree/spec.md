## MODIFIED Requirements

### Requirement: Kept Arguments and Captures Are Recorded
The typed tree MUST record, for each reference argument of a composable call, whether it is durable, passed through a share (with the `Rc` place shared) or moved into the composition, and for each capture of a closure the composition keeps, whether it is copied, a pointer, a share or moved. `prism dump-typed-tree` MUST print them (`durable`, `share`, `moved`; `copy`, `pointer`, `share`, `move`).

#### Scenario: A row's argument and its callback's captures
- **WHEN** `prism dump-typed-tree` runs on a file declaring `struct Todo { val id: Int, var done: Bool }`, `compose fun Row(t: &Todo, onClick: &() -> Unit) { }` and `compose fun Rows(items: &SnapshotStateList<Rc<Todo>>) { for (t in items) { Row(t, onClick = { t.done = true; println(t.id) }) } }`
- **THEN** the first argument of `Row` is printed as `share`, the closure as `moved`, and its capture of `t` as `share`

## REMOVED Requirements

### Requirement: State Values Are Identified
**Reason**: State is library code (user direction 2026-10-21): `s.value` is a call of the library's getter or setter, typed as any property.
**Migration**: None.

### Requirement: State Built-Ins Are Identified
**Reason**: `mutableStateOf`, `value` and `update` are library functions and properties, no built-ins.
**Migration**: None.
