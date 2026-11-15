# Spec Delta: references

## ADDED Requirements

### Requirement: An Object Is Read Through Any Reference to It
Every rule under which an `Rc<T>` reads like a shared reference MUST hold for a class value and its object: property reads, member calls, safe navigation, `when` subjects and template parts look through it, behind any `&` layers. A `&Todo` MUST be a reference to a place that holds a class value: where a value of class type is expected, reading it MUST give another reference to the object.

#### Scenario: Writing through a val binding and a reference
- **WHEN** `class Todo(val id: Int) { var done: Boolean = false }`, `fun mark(t: &Todo) { t.done = true }` and `fun keep(t: &Todo): Todo = t` are declared and `fun main() { val t = Todo(1); mark(t); val u = keep(t); println(t.done); println(u == t) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `true`, one per line, and the exit status is 0

### Requirement: Var Properties Are Writable Through Any Reference
A `var` property MUST be writable through a class value however it is held: a `val` binding, a parameter, a `&Todo`, a property of another object. A `val` property MUST NOT be writable outside its initialization (`E4003`).

#### Scenario: A val property written after construction
- **WHEN** `class Todo(val id: Int)` and `fun f(t: Todo) { t.id = 2 }` are checked
- **THEN** the type checker emits `E4003`, saying that `id` is a `val` property

### Requirement: Reading a Var Property of Class Type Holds No Access
A read of a `var` property, a list element or a top-level value of class type where a value is expected MUST end its access with the read. Where a place expression continues after one (`holder.current.title`), the object MUST be held by a temporary reference until the end of the statement, or of the block of a `val` binding a borrow of what follows, and the rest of the path MUST be read from it. A `val` property of class type MUST be read in place.

#### Scenario: A callee replaces the object its argument was read through
- **WHEN** `class Todo(var title: String)`, `class Holder(var current: Todo)` and `fun show(s: &String, h: Holder) { h.current = Todo("other"); println(s) }` are declared and `fun main() { val h = Holder(Todo("first")); show(h.current.title, h); println(h.current.title) }` runs with `--check-allocations`
- **THEN** stdout is `first` and `other`, one per line, and the exit status is 0: the first object lives until the statement ends, and no field is reported accessed while borrowed

#### Scenario: A method replaces the property it was called through
- **WHEN** `class Node(val id: Int) { fun replaceIn(h: Holder): Int { h.current = Node(id + 1); return id } }` and `class Holder(var current: Node)` are declared and `fun main() { val h = Holder(Node(1)); println(h.current.replaceIn(h)); println(h.current.id) }` runs with `--check-allocations`
- **THEN** stdout is `1` and `2`, one per line, and the exit status is 0

#### Scenario: The same shape with a share written by hand still conflicts
- **WHEN** `struct Todo { var title: String }`, `struct Holder { var current: Rc<Todo> }` and `fun show(t: &Todo, h: &Holder) { h.current = Rc(Todo("other")); println(t.title) }` are declared and `fun main() { val h = Holder(Rc(Todo("first"))); show(h.current, h) }` runs
- **THEN** stderr is `panic: field accessed while borrowed`, as before: the rule is for class values

### Requirement: A Borrow Locks the Reference, Not the Object
A borrow of a place that holds a class value, or of a path through a class value, MUST conflict only with assigning the place that holds the reference. It MUST NOT make an assignment to a property of the object an error, whichever reference the assignment goes through: a guarded property is protected by its run-time access and a `val` property by never being assigned. Borrows through an `Rc<T>` MUST conflict as before.

#### Scenario: A local lambda sees a property written after it was made
- **WHEN** `class Counter { var count: Int = 0; var name: String = "a" }` is declared and `fun main() { val c = Counter(); val show = { println("${c.count} ${c.name}") }; c.count = 3; c.name = "b"; show() }` runs with `--check-allocations`
- **THEN** stdout is `3 b`, and the exit status is 0: neither assignment is rejected as an assignment to a borrowed value

#### Scenario: The variable that holds a borrowed object is not reassigned
- **WHEN** `class Counter { var count: Int = 0 }` is declared and `fun f(): Int { var c = Counter(); val read = { c.count }; c = Counter(); return read() }` is checked
- **THEN** the borrow checker emits `E5004` at `c = Counter()`: the closure borrows the variable `c`

#### Scenario: The same write through a share written by hand is still rejected
- **WHEN** `struct Counter { var n: Int }` is declared and `fun main() { val c = Rc(Counter(1)); val show = { println(c.n) }; c.n = 3; show() }` is checked
- **THEN** the borrow checker emits `E5004` at `c.n = 3`, as before

### Requirement: Val Properties Are Durable Steps
In the rules for durable places, a `val` property of an object MUST count as a `val` field and a class value as a dereference; a `var` property MUST NOT be durable, nor what it reaches.

#### Scenario: A remembered model's val property
- **WHEN** `class Model { val items: List<Int> = listOf(1, 2); var name: String = "a" }` and `@Composable fun Show(xs: &List<Int>) { println(xs.size) }` are declared and `fun main() { val c = composition { val m = remember { Model() }; Show(m.items) } }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0: `m.items` is durable and passed as a pointer

### Requirement: Class Values Given to Composables Are Kept by Reference
A value of class type given to a composable's parameter of class type MUST be an owned argument: the callee receives another reference. Given to a reference parameter, it MUST be passed as a pointer when its place is durable; otherwise the group open at the call MUST keep a reference to the object until the call runs again with another one, released at the end of that pass.

#### Scenario: A local object given to two composables
- **WHEN** `class Todo(val id: Int)`, `@Composable fun Row(todo: Todo) { println(todo.id) }` and `@Composable fun Ref(todo: &Todo) { println(todo.id + 10) }` are declared and `fun main() { val c = composition { val t = Todo(1); Row(t); Ref(t); Row(t) } }` runs with `--check-allocations`
- **THEN** stdout is `1`, `11` and `1`, one per line, and the exit status is 0: `t` is neither moved into the composition nor rejected

### Requirement: A Class Argument of a Composable Is Never Rejected for Its Lifetime
`ArgumentDoesNotOutliveComposable` (`E4037`) and `UseAfterMove` (`E5001`) MUST NOT be reported for a class-typed argument of a composable, wherever the argument is read from.

#### Scenario: An element of a state list given to a row
- **WHEN** `class Todo(val id: Int)` and `@Composable fun Row(todo: Todo) { println(todo.id) }` are declared and `fun main() { val items = mutableStateListOf(Todo(1), Todo(2)); val c = composition { for (t in items) { key(t.id) { Row(t) } } } }` runs with `--check-allocations`
- **THEN** stdout is `1` and `2`, one per line, and the exit status is 0

### Requirement: Closures the Composition Keeps Capture Class Values by Reference
A closure the composition keeps ("Closures Kept by the Composition Capture What Outlives Them") MUST capture a path through a class value by the first rule that applies: a `Copy` path of `val` properties by copy; a durable place by pointer; otherwise a reference to the first class value on the path that no `var` property precedes, through which it reads the rest when it runs. A `var` local MUST stay `E4028`. No capture MUST be `E4037` because its type is a class.

#### Scenario: A row's callbacks capture their item
- **WHEN** `class Todo(val id: Int) { var done: Boolean = false; fun toggle() { done = !done } }`, `class TodoList { var removed: Int = 0; fun remove(todo: Todo) { removed = todo.id } }`, `@Composable fun Button(onClick: &() -> Unit) { onClick() }` and `@Composable fun Row(todo: Todo, list: TodoList) { Button(onClick = { todo.toggle() }); Button(onClick = { list.remove(todo) }) }` are declared and `fun main() { val t = Todo(3); val l = TodoList(); val c = composition { Row(t, l) }; println(t.done); println(l.removed) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `3`, one per line, and the exit status is 0: each closure holds references to the objects it names
