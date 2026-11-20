# Spec Delta: typed-tree

## ADDED Requirements

### Requirement: Lambdas Record Their Kind and Their Cells
The typed tree MUST record whether each lambda borrows its captures (the argument of an inline parameter) or owns them, and, for each local `var` an owning lambda captures and that is assigned after its declaration, that the variable is a cell. `prism dump-typed-tree` MUST print the kind (`borrowing`, `owning`) and `cell` on such a variable and on its captures.

#### Scenario: A counter's variable is a cell
- **WHEN** `prism dump-typed-tree main.prism` runs on a file holding `fun counter(): () -> Int { var n = 0; return { n += 1; n } }`
- **THEN** it prints `n` as a `cell`, and the lambda as `owning` with the capture `cell n`

## MODIFIED Requirements

### Requirement: Kept Arguments and Captures Are Recorded
The typed tree MUST record, for each reference argument of a composable call, whether it is durable, passed through a share (with the `Rc` place shared) or moved into the composition, and for each capture of an owning lambda, whether it is copied, a share, a cell or moved. `prism dump-typed-tree` MUST print them (`durable`, `share`, `moved`; `copy`, `share`, `cell`, `move`). No capture of a lambda MUST be recorded as a pointer into the composition.

#### Scenario: A row's argument and its callback's captures
- **WHEN** `prism dump-typed-tree` runs on a file declaring `struct Todo { val id: Int, var done: Bool }`, `compose fun Row(t: &Todo, onClick: () -> Unit) { }` and `compose fun Rows(items: &SnapshotStateList<Rc<Todo>>) { for (t in items) { Row(t, onClick = { t.done = true; println(t.id) }) } }`
- **THEN** the first argument of `Row` is printed as `share`, and the closure's capture of `t` as `share`

#### Scenario: A callback captured by a callback
- **WHEN** `class Item(val id: Int)` is declared and `prism dump-typed-tree main.prism` runs on a file holding `compose fun Row(item: Item, onPick: (Int) -> Unit) { Button(onClick = { onPick(item.id) }) { Text("x") } }`
- **THEN** the lambda given to `onClick` records `share onPick` and `copy item.id`
