## ADDED Requirements

### Requirement: The Examples Keep Their State in Model Objects
The examples' state MUST live in model objects with methods, as Kotlin code would write them: the counter's `CounterModel` (`count`, `inc`, `reset`), the todo app's `Todo` (`toggle`) and `TodoList` (`add`, `remove`), each remembered by the composable that owns it and constructed with field defaults (`remember { CounterModel() }`, `remember { TodoList() }`). Callbacks MUST call the methods of the objects they were given (`{ counter.inc() }`, `{ todo.toggle() }`).

#### Scenario: The examples' models
- **WHEN** the tests read `examples/apps/counter/main.prism` and `examples/apps/todo/model.prism`
- **THEN** they declare `CounterModel` with a `count` field defaulting to `mutableStateOf(0)` and the extensions `inc` and `reset`, `Todo` with a `done` field defaulting to `mutableStateOf(false)` and `toggle`, and `TodoList` with an `items` field defaulting to `mutableStateListOf()` and `add` and `remove`

## MODIFIED Requirements

### Requirement: The Counter Counts Clicks
The counter app MUST show a button whose label is `Count: <n>`, starting at 0, and add one to `n` on each click, through its remembered `CounterModel`'s `inc`. It MUST show a `Reset` button that sets `n` to 0 through `reset` and is disabled while `n` is 0.

#### Scenario: Counting to three
- **WHEN** the session `counting-to-three` runs the counter with `click "Count: 0"`, `click "Count: 1"`, `click "Count: 2"` and `dump`
- **THEN** the dump holds a text node reading `Count: 3` inside a button, and a `Reset` button that is not disabled

#### Scenario: Resetting the count
- **WHEN** the session `resetting-the-count` runs the counter with `click "Reset"`, `click "Count: 0"`, `click "Count: 1"`, `click "Reset"` and `dump`
- **THEN** the first click changes nothing, and the dump reads `Count: 0` with the `Reset` button disabled

### Requirement: The Todo App Adds Items From Its Text Field
The todo app MUST hold its items in a remembered model object `TodoList`: a state list of shared items (`SnapshotStateList<Rc<Todo>>`) and the next identifier, a plain `var` field, changed only by its methods `add` and `remove`, each item a `Todo` holding its done state in a `MutableState<Bool>` that its `toggle` changes. Clicking `Add` MUST append an item, not done, titled with the text field's value, and clear the field. With an empty field, `Add` MUST add nothing. Below the items, the app MUST show `<n> left`, the number of items not done.

#### Scenario: Adding, toggling and removing
- **WHEN** the session `adding-toggling-and-removing` adds `Milk`, `Eggs` and `Bread` by `click textfield`, `type` and `click "Add"`, then runs `click checkbox 2`, `click "Remove" 1` and `dump`
- **THEN** the dump shows two rows, `Eggs` checked and `Bread` not, an empty text field and `1 left`, and the session passes the allocation check

#### Scenario: An empty title is not added
- **WHEN** the session `an-empty-title-is-not-added` runs `click "Add"` and `dump` on the empty app
- **THEN** the dump shows no row and `0 left`

### Requirement: The Examples Hoist Their State
Every composable under `examples/` MUST take values (`T`, `&T`, or model objects that hold their own states) and function-reference callbacks, never a `State` or a `MutableState`, as Compose hoists state. The todo app's screen MUST be `TodoScreen(list)`, given the remembered `TodoList`, whose items are a state list of shared items (`SnapshotStateList<Rc<Todo>>`), with the draft and the selected filter remembered in the screen; the count of items left MUST be `LeftCount(list)`.

#### Scenario: The examples' composables take no state
- **WHEN** the tests parse every `compose fun` declared in a `.prism` file under `examples/` or in a session's reload copy of one (`<name>.prism.v<n>`), whatever its visibility
- **THEN** no parameter, receiver or context type of any of them names `State` or `MutableState`
