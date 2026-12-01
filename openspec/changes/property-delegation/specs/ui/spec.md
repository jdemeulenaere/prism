## MODIFIED Requirements

### Requirement: Layout Composables
`/prism/compose/layout` MUST declare `Column(modifier, verticalArrangement, horizontalAlignment, content)`, `Row(modifier, horizontalArrangement, verticalAlignment, content)` and `Box(modifier, contentAlignment, content)`, each with the defaults `Modifier`, `Arrangement.Top` or `Arrangement.Start`, and `Alignment.Start`, `Alignment.Top` or `Alignment.TopStart`, and a composable content lambda with the receiver `ColumnScope`, `RowScope` or `BoxScope` as the last parameter.

#### Scenario: Counter screen
- **WHEN** `compose fun Counter() { val c = remember { mutableStateOf(0) }; Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { Text("Count: ${c.value}"); Button(onClick = { c.value += 1 }) { Text("+") } } }` is checked
- **THEN** the file typechecks, and the `Button` closure captures `c` by copy

#### Scenario: Counter screen with delegated state
- **WHEN** a headless app composes `@Composable fun Counter() { var count by remember { mutableStateOf(0) }; Column { Text("Count: $count"); Button(onClick = { count += 1 }) { Text("+") } } }` and its script clicks `"+"` twice and dumps under `--check-allocations`
- **THEN** the dump shows `"Count: 2"` and the exit status is 0
