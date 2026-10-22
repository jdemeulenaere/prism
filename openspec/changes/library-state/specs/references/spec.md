## ADDED Requirements

### Requirement: Observable Reads Are Durable
The result of a call of a function or getter annotated `@ObservableRead` (standard-library, "Observable Reads") MUST be a durable root for composable arguments and the captures of kept closures, whatever its receiver, with the steps below it classified as for any durable place. A borrow returned by any other call MUST stay not durable (`E4037`).

#### Scenario: A getter without the annotation rejected
- **WHEN** `struct Box { var title: String }`, `fun Box.name(): &String = &title` and `compose fun Label(s: &String) { }` are declared and `compose fun A(b: &Box, s: &MutableState<String>) { Label(s.value); Label(b.name()) }` is checked
- **THEN** the type checker accepts `Label(s.value)` and emits `E4037` at `b.name()`, labelling a borrow returned by `name`

#### Scenario: An element of a state's value given to a composable
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `compose fun Row(t: &Todo) { }` and `compose fun Button(onClick: &() -> Unit) { }` are declared and `compose fun Rows(items: &MutableState<List<Todo>>) { for (t in items.value) { Row(t); Button(onClick = { t.done = true }) } }` is checked
- **THEN** the file typechecks: the state's value is an observable read, its elements durable, so `Row` is given a pointer and the closure captures one

## MODIFIED Requirements

### Requirement: A Borrow of a Guarded Field Cannot Outlive Its Access
A borrow of a guarded field, or a reference derived from one, used after the scope of its access ended MUST be rejected by the borrow checker with `E5006`, saying that the borrow outlives the field's access and labelling the end of the statement or block that ends it. Conflicts between a write or mutable borrow of a `var` field through a shared reference and a live borrow of an overlapping place in the same body MUST be rejected statically (`E5003`, `E5004`).

#### Scenario: A borrow kept past its statement rejected
- **WHEN** `struct Bag { var items: List<String> }` is declared and `fun f(a: &Bag): Int { var first: &String = &"z"; if (a.items.size > 0) { first = &a.items[0] }; return first.length }` is checked
- **THEN** the borrow checker emits `E5006`, saying that a borrow of the field `items` outlives its access, labelling the end of the statement `first = &a.items[0]` and the later use `first.length`

#### Scenario: Reading a state held in a var field
- **WHEN** `struct M { var s: MutableState<List<String>> }` is declared and `fun f(a: &M) { for (x in a.s.value) { println(x) } }`, `fun g(a: &M) { val v = &a.s.value; println(v.size) }` and `fun main() { val m = M(mutableStateOf(listOf("a"))); f(m); g(m) }` run with `--check-allocations`, with `/prism/compose/runtime` imported
- **THEN** stdout is `a` and `1`, one per line, and the exit status is 0: the access to `s` the getter's receiver takes lasts as long as the value it lends

#### Scenario: A conflict in one body is a compile error
- **WHEN** `struct Bag { var items: List<String> }` and `fun greet(s: &String) {}` are declared and `fun f(r: &Bag) { val s = &r.items[0]; r.items = listOf(); greet(s) }` is checked
- **THEN** the borrow checker emits `E5004` at `r.items` in the assignment

### Requirement: Durable Places
A place MUST be durable when its root is a value `remember` lends, an observable read, a top-level value, a shared-reference parameter of the enclosing composable (or lambda), or a lambda's capture of a durable place, and each step is a `val` field, a dereference, a list element or box contents, also through `val` reference locals and bindings. A `var` field, a borrow a call returns other than an observable read ("Observable Reads Are Durable"), a `var` or owned local and a `&mut` parameter MUST NOT be durable, nor anything reached through them.

#### Scenario: Durable arguments
- **WHEN** `struct Item { val id: Int, val title: String }`, `struct Catalog { val items: List<Item> }`, `val Default: Item = Item(0, "none")` and `compose fun Show(i: &Item) { }` are declared and `compose fun Screen(c: &Catalog) { val kept = remember { Item(1, "a") }; Show(kept); Show(Default); Show(c.items[0]); for (i in c.items) { Show(i) }; val first = &c.items[0]; Show(first) }` is checked
- **THEN** the file typechecks: every argument is durable and passed as a pointer

### Requirement: Arguments That Do Not Outlive a Composable Are Rejected
A reference argument of a composable call that is not durable, not reached through an `Rc` after its last step that is not durable, and not moved MUST be rejected with `E4037`, naming the parameter and the composable, labelling the step that is not durable, with help naming the fixes that apply: sharing the value in an `Rc`, passing the containing object, passing a copy or a clone, or remembering the value.

#### Scenario: An element of a state's list rejected
- **WHEN** `struct Todo { val id: Int, val title: String }` and `compose fun Row(t: &Todo) { }` are declared and `compose fun Rows(items: &SnapshotStateList<Todo>) { for (t in items) { Row(t) } }` is checked
- **THEN** the type checker emits `E4037` at `t` in `Row(t)`, saying that the argument for `t` may not outlive `Row`, labelling the borrow returned by `next`, with help suggesting `List<Rc<T>>` or passing the object that holds it, and no clone, since `Todo` is not `Clone`: a state list changes in place

#### Scenario: A var field and a field of a local rejected
- **WHEN** `struct Box { var title: String, val name: String }` and `compose fun Label(s: &String) { }` are declared and `compose fun A(b: &Box) { Label(b.title) }` and `compose fun B() { val b = Box("a", "b"); Label(b.name) }` are checked
- **THEN** the type checker emits `E4037` in `A`, labelling the `var` field `title`, and in `B`, labelling the owned local `b`, each with help suggesting a clone (`b.title.clone()`) or remembering the value

### Requirement: Closures Kept by the Composition Capture What Outlives Them
A function value given to a function-reference parameter of a composable, and a closure literal in a composable body given to one of any callee, MUST be kept by the composition, capturing each path by the first rule that applies: a `Copy` path of `val` fields by copy, a durable place by pointer, a path reaching an `Rc` after its last non-durable step by share, an owned local by move; a `var` local MUST be `E4028`, anything else `E4037`.

#### Scenario: What a row's callbacks capture
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `struct TodoList { val items: SnapshotStateList<Rc<Todo>> }`, `fun TodoList.remove(id: Int) { }`, `compose fun Button(onClick: &() -> Unit) { }` and `compose fun Screen(list: &TodoList) { for (todo in list.items) { Button(onClick = { list.remove(todo.id) }); Button(onClick = { todo.done = true }) } }` are checked
- **THEN** the file typechecks: the first closure captures a pointer to `list` and a copy of `todo.id`, and the second a share of the `Rc` `todo` names

#### Scenario: A closure capturing an element of a state's list rejected
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `compose fun Button(onClick: &() -> Unit) { }` and `compose fun Screen(items: &SnapshotStateList<Todo>) { for (todo in items) { Button(onClick = { todo.done = true }) } }` are checked
- **THEN** the type checker emits `E4037` at the capture of `todo`, saying that it may not outlive the composition, labelling the borrow returned by `next`, with help suggesting `List<Rc<T>>`

#### Scenario: A modifier's callback in a composable body is kept
- **WHEN** `struct Model { var n: Int }`, `fun Model.inc() { n += 1 }` and `compose fun Card(model: &Model) { Box(modifier = Modifier.size(20.dp).clickable { model.inc() }) { } }` are checked, importing the toolkit
- **THEN** the file typechecks: the closure given to the plain function `clickable` is kept by `Card`'s group and captures a pointer to `model`

### Requirement: Arguments Reached Through an Rc Keep a Share
A reference argument that is not durable, but whose path dereferences an `Rc` after its last step that is not durable and is durable from there on, MUST be passed as the contents of a share the composition keeps for the call: the group open at the call MUST keep a share of that `Rc` until the call runs again with another one, released at the end of that pass, and keep the same share when the call runs again with a share of the same allocation.

#### Scenario: Rows given shared items of a state's list
- **WHEN** `struct Todo { val id: Int, val title: String }`, `compose fun Row(t: &Todo) { println("row ${t.title}") }` and `compose fun Rows(items: &SnapshotStateList<Rc<Todo>>) { for (t in items) { key(t.id) { Row(t) } } }` are declared and `fun main() { val items = mutableStateListOf(Rc(Todo(1, "a")), Rc(Todo(2, "b"))); val c = composition { Rows(items) }; items.add(Rc(Todo(3, "c"))); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `row a`, `row b`, `row c` and `true`, one per line, and the exit status is 0: the first two rows keep their shares and skip, and only the new one runs

## REMOVED Requirements

### Requirement: Values Written Into a State Escape
**Reason**: A state's setter is a library function whose parameter is an ordinary by-value `T`, and type arguments hold no borrows, so the general rules already reject a value holding a borrow.
**Migration**: The scenarios "A borrowing closure stored in a state rejected" and "A handler stored in a state owns its captures" move to compose "Writing a State's Value".
