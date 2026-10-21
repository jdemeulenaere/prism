## MODIFIED Requirements

### Requirement: The Todo App Adds Items From Its Text Field
The todo app MUST hold its items in a state holder `TodoList` that its root composable remembers: a `MutableState<List<Todo>>` and the next item's identifier, changed only by the holder's functions `add`, `toggle` and `remove`, each item holding its done state in a `MutableState<Bool>` of its own. Clicking `Add` MUST append an item, not done, whose title is the text field's value, and clear the field. With an empty field, `Add` MUST add nothing. Below the items, the app MUST show `<n> left`, the number of items not done.

#### Scenario: Adding, toggling and removing
- **WHEN** the session `adding-toggling-and-removing` adds `Milk`, `Eggs` and `Bread` by `click textfield`, `type` and `click "Add"`, then runs `click checkbox 2`, `click "Remove" 1` and `dump`
- **THEN** the dump shows two rows, `Eggs` checked and `Bread` not, an empty text field and `1 left`, and the session passes the allocation check

#### Scenario: An empty title is not added
- **WHEN** the session `an-empty-title-is-not-added` runs `click "Add"` and `dump` on the empty app
- **THEN** the dump shows no row and `0 left`

### Requirement: Rows Toggle and Remove Their Item
Each item MUST be shown in a row of a `Checkbox` showing whether it is done, its title and a `Remove` button. The checkbox MUST write only the item's own done state, through the holder's `toggle`, and `Remove` MUST remove the item, keeping the others in order. A row MUST be `TodoRow(todo, onToggle, onRemove)`, given its item and two `attached` callbacks that the screen makes and the row forwards to its checkbox and its `Remove` button from inside its row's content, as Compose's stateless composables do.

#### Scenario: Toggling an item back
- **WHEN** the session `toggling-an-item-back` adds `Milk`, runs `click checkbox 1`, `dump`, `click checkbox 1` and `dump`
- **THEN** the first dump shows the checkbox checked and `0 left`, and the second shows it unchecked and `1 left`

#### Scenario: Removing a row after the screen recomposed
- **WHEN** the session `removing-a-row-after-the-screen-recomposed` adds `Milk`, `Eggs` and `Bread`, runs `click textfield` and `type "x"`, which recomposes the screen while every row skips, then `click "Remove" 2` and `dump`
- **THEN** the dump shows the rows `Milk` and `Bread`, the text field reading `x` and `2 left`, and the session passes the allocation check

## ADDED Requirements

### Requirement: The Examples Hoist Their State
Every composable under `examples/` MUST take values (`T`, `&T`, or model objects that hold their own states) and `attached` callbacks, never a `State` or a `MutableState`, as Compose hoists state. The todo app's screen MUST be `TodoScreen(todos, onAdd, onToggle, onRemove)`, given the holder's items and callbacks that call the holder's functions, with the draft and the selected filter remembered in the screen; the count of items left MUST be `LeftCount(todos)`.

#### Scenario: The examples' composables take no state
- **WHEN** the tests parse every `compose fun` declared in a `.prism` file under `examples/` or in a session's reload copy of one (`<name>.prism.v<n>`), whatever its visibility
- **THEN** no parameter, receiver or context type of any of them names `State` or `MutableState`
