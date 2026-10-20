## MODIFIED Requirements

### Requirement: Rows Toggle and Remove Their Item
Each item MUST be shown in a row of a `Checkbox` showing whether it is done, its title and a `Remove` button. The checkbox MUST write only the item's own done state, and `Remove` MUST remove the item, keeping the others in order. A row MUST be `TodoRow(todo, onToggle, onRemove)`, given its item and two `attached` callbacks that the screen makes and the row forwards to its checkbox and its `Remove` button from inside its row's content, as Compose's stateless composables do.

#### Scenario: Toggling an item back
- **WHEN** the session `toggling-an-item-back` adds `Milk`, runs `click checkbox 1`, `dump`, `click checkbox 1` and `dump`
- **THEN** the first dump shows the checkbox checked and `0 left`, and the second shows it unchecked and `1 left`

#### Scenario: Removing a row after the screen recomposed
- **WHEN** the session `removing-a-row-after-the-screen-recomposed` adds `Milk`, `Eggs` and `Bread`, runs `click textfield` and `type "x"`, which recomposes the screen while every row skips, then `click "Remove" 2` and `dump`
- **THEN** the dump shows the rows `Milk` and `Bread`, the text field reading `x` and `2 left`, and the session passes the allocation check

### Requirement: Filtering Items
The todo app MUST show the buttons `All`, `Active` and `Done`, the selected one disabled. `All` MUST show every item, `Active` the items not done and `Done` the done items, in their order, without changing the items. The buttons MUST be `FilterRow(selected, onSelect)`, which makes them in one loop over the filters, each button's handler calling the one `attached` callback `onSelect` the row was given.

#### Scenario: Filtering by state
- **WHEN** the session `filtering-by-state` adds `Milk`, `Eggs` and `Bread`, checks `Eggs`, and runs `click "Active"`, `dump`, `click "Done"`, `dump`, `click "All"` and `dump`
- **THEN** the dumps show `Milk` and `Bread`, then `Eggs` only, then all three, each time with the selected filter's button disabled

#### Scenario: Filtering after the screen recomposed
- **WHEN** the session `filtering-after-the-screen-recomposed` adds `Milk` and `Eggs`, checks `Eggs`, runs `click textfield` and `type "x"`, which recomposes the screen while the filter row skips, then `click "Done"` and `dump`
- **THEN** the dump shows the row `Eggs` alone, the `Done` button disabled and the text field reading `x`, and the session passes the allocation check
