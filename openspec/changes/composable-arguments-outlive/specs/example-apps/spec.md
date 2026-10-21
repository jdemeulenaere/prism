## ADDED Requirements

### Requirement: Rows Rerun Only for Their Own Item
Over the 1,000 items of `large.prism`, toggling an item MUST rerun only that item's row and the count of items left, typing into the text field MUST rerun the screen and skip every row, and adding an item MUST run only the new item's row, the others keeping their shared items and skipping, as `dump recompositions` shows.

#### Scenario: Toggling one of a thousand items recomposes its row
- **WHEN** the session `toggling-one-of-a-thousand-items-recomposes-its-row` runs `large.prism` with `dump recompositions`, `click checkbox 2` and `dump recompositions`
- **THEN** the second section lists `ran 1 skipped 0` for `TodoRow` and for `LeftCount`, and no other composable, and the session passes the allocation check

#### Scenario: Typing into the field of a thousand items skips every row
- **WHEN** the session `typing-into-the-field-of-a-thousand-items-skips-every-row` runs `large.prism` with `click textfield`, `dump recompositions`, `type "a"` and `dump recompositions`
- **THEN** the second section lists `ran 1 skipped 0` for `TodoScreen` and `ran 0 skipped 1000` for `TodoRow`, and no other composable that ran

#### Scenario: Adding an item to a thousand runs only its row
- **WHEN** the session `adding-an-item-to-a-thousand-runs-only-its-row` runs `large.prism` with `click textfield`, `type "x"`, `dump recompositions`, `click "Add"`, `dump recompositions`, `click textfield`, `type "y"` and `dump recompositions`
- **THEN** the second section lists `ran 1 skipped 1000` for `TodoRow`, and the third `ran 0 skipped 1001`

## MODIFIED Requirements

### Requirement: Rows Toggle and Remove Their Item
Each item MUST be shown in a row of a `Checkbox` showing whether it is done, its title and a `Remove` button. The checkbox MUST write only the item's own done state, through the item's own `toggle` (`onCheckedChange = { todo.toggle() }`), and `Remove` MUST remove the item, keeping the others in order. A row MUST be `TodoRow(todo, onRemove)`, given its shared item and a function-reference callback that the screen makes and the row forwards to its `Remove` button from inside its row's content.

#### Scenario: Toggling an item back
- **WHEN** the session `toggling-an-item-back` adds `Milk`, runs `click checkbox 1`, `dump`, `click checkbox 1` and `dump`
- **THEN** the first dump shows the checkbox checked and `0 left`, and the second shows it unchecked and `1 left`

#### Scenario: Removing a row after the screen recomposed
- **WHEN** the session `removing-a-row-after-the-screen-recomposed` adds `Milk`, `Eggs` and `Bread`, runs `click textfield` and `type "x"`, which recomposes the screen while every row skips, then `click "Remove" 2` and `dump`
- **THEN** the dump shows the rows `Milk` and `Bread`, the text field reading `x` and `2 left`, and the session passes the allocation check

### Requirement: Filtering Items
The todo app MUST show the buttons `All`, `Active` and `Done`, the selected one disabled. `All` MUST show every item, `Active` the items not done and `Done` the done items, in their order, without changing the items. The buttons MUST be `FilterRow(selected, onSelect)`, which makes them in one loop over the filters, each button's handler calling the one function-reference callback `onSelect` the row was given.

#### Scenario: Filtering by state
- **WHEN** the session `filtering-by-state` adds `Milk`, `Eggs` and `Bread`, checks `Eggs`, and runs `click "Active"`, `dump`, `click "Done"`, `dump`, `click "All"` and `dump`
- **THEN** the dumps show `Milk` and `Bread`, then `Eggs` only, then all three, each time with the selected filter's button disabled

#### Scenario: Filtering after the screen recomposed
- **WHEN** the session `filtering-after-the-screen-recomposed` adds `Milk` and `Eggs`, checks `Eggs`, runs `click textfield` and `type "x"`, which recomposes the screen while the filter row skips, then `click "Done"` and `dump`
- **THEN** the dump shows the row `Eggs` alone, the `Done` button disabled and the text field reading `x`, and the session passes the allocation check

### Requirement: The Examples Hoist Their State
Every composable under `examples/` MUST take values (`T`, `&T`, or model objects that hold their own states) and function-reference callbacks, never a `State` or a `MutableState`, as Compose hoists state. The todo app's screen MUST be `TodoScreen(list)`, given the remembered holder, whose items are shared (`List<Rc<Todo>>`), with the draft and the selected filter remembered in the screen; the count of items left MUST be `LeftCount(list)`.

#### Scenario: The examples' composables take no state
- **WHEN** the tests parse every `compose fun` declared in a `.prism` file under `examples/` or in a session's reload copy of one (`<name>.prism.v<n>`), whatever its visibility
- **THEN** no parameter, receiver or context type of any of them names `State` or `MutableState`

## REMOVED Requirements

### Requirement: Rows Recompose Only When Their Item Changes
**Reason**: Rows keep shares of their items (references, "Arguments Reached Through an Rc Keep a Share"), so adding an item no longer reruns every row: the requirement becomes "Rows Rerun Only for Their Own Item".
**Migration**: The sessions `toggling-one-of-a-thousand-items-recomposes-its-row` and `typing-into-the-field-of-a-thousand-items-skips-every-row` keep their names; `adding-an-item-to-a-thousand-recomposes-every-row-once` is renamed `adding-an-item-to-a-thousand-runs-only-its-row`, with its new counts.

