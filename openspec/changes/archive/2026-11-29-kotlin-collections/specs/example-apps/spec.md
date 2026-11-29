## MODIFIED Requirements

### Requirement: The Examples Keep Their State in Model Objects
The examples' state MUST live in model objects with methods, as Kotlin code would write them: the counter's `CounterModel` (`count`, `inc`, `reset`), the todo app's `Todo` (`toggle`), a class holding its `done` state as todo.kt's `TodoItem` does, and `TodoList` (`add`, `remove`), each remembered by the composable that owns it and constructed with field and property defaults (`remember { CounterModel() }`, `remember { TodoList() }`). Callbacks MUST call the methods of the objects they were given (`{ counter.inc() }`, `{ todo.toggle() }`).

#### Scenario: The examples' models
- **WHEN** the tests read `examples/apps/counter/main.prism` and `examples/apps/todo/model.prism`
- **THEN** they declare `CounterModel` with a `count` field defaulting to `mutableStateOf(0)` and the extensions `inc` and `reset`, `Todo` a class whose `done` property is initialized to `mutableStateOf(initialDone)`, and `toggle`, and `TodoList` with an `items` field defaulting to `mutableStateListOf()` and `add` and `remove`
