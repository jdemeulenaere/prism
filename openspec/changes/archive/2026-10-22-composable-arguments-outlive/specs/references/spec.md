## ADDED Requirements

### Requirement: Arguments of Composables Outlive Them
Every reference argument of a call of a composable or composable function value, receiver and context included, MUST outlive the callee's group: a durable place, a place reached through an `Rc` the composition keeps a share of, or a value moved into the composition. A callee MAY keep its shared-reference parameters, capture them in closures the composition keeps, pass them on and read them in a restart. A `&mut` parameter MUST be used during the call only.

#### Scenario: A row toggles the item it was given
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `fun Todo.toggle() { done = !done }`, `compose fun Check(onToggle: &() -> Unit) { onToggle() }` and `compose fun Row(todo: &Todo) { Check(onToggle = { todo.toggle() }) }` are declared and `fun main() { val c = composition { val t = remember { Todo(1, false) }; Row(t); println(t.done) } }` runs with `--check-allocations`
- **THEN** stdout is `true`, and the exit status is 0: the callback captures a pointer to the row's `todo`

#### Scenario: One callback given to several children
- **WHEN** `compose fun Button(onClick: &() -> Unit) { onClick() }` and `compose fun Picker(onSelect: &(Int) -> Unit) { for (n in 1..3) { Button(onClick = { onSelect(n) }) }; Button(onClick = { onSelect(0) }) }` are declared and `fun main() { val c = composition { Picker { println("picked $it") } } }` runs with `--check-allocations`
- **THEN** stdout is `picked 1`, `picked 2`, `picked 3` and `picked 0`, one per line, and the exit status is 0

### Requirement: Durable Places
A place MUST be durable when its root is a value `remember` lends, a top-level value, a shared-reference parameter of the enclosing composable (or lambda), or a lambda's capture of a durable place, and each step is a `val` field, a dereference, a list element or box contents, also through `val` reference locals and bindings. A `var` field, a state's value, a borrow a call returns, a `var` or owned local and a `&mut` parameter MUST NOT be durable, nor anything reached through them.

#### Scenario: Durable arguments
- **WHEN** `struct Item { val id: Int, val title: String }`, `struct Catalog { val items: List<Item> }`, `val Default: Item = Item(0, "none")` and `compose fun Show(i: &Item) { }` are declared and `compose fun Screen(c: &Catalog) { val kept = remember { Item(1, "a") }; Show(kept); Show(Default); Show(c.items[0]); for (i in c.items) { Show(i) }; val first = &c.items[0]; Show(first) }` is checked
- **THEN** the file typechecks: every argument is durable and passed as a pointer

### Requirement: Captures of a Composition's Content Are Durable
In the content of a composition (a closure given to `composition`, `setContent` or `runApp`) and in composable lambdas it encloses, a capture of the content MUST be a durable root, there only (outside the content the captured local keeps its own durability): what it owns belongs to the composition, and what it borrows stays borrowed while the composition is used (references, "Compositions Hold the Borrows of Their Content").

#### Scenario: Root content passes what it captures
- **WHEN** `struct Item { val id: Int, val title: String }` and `compose fun Show(i: &Item, t: &MutableState<Int>) { println("${i.title} ${t.value}") }` are declared and `fun main() { val item = Item(1, "a" + "b"); val t = mutableStateOf(0); val c = composition { Show(item, t) }; t.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `ab 0`, `ab 1` and `true`, one per line, and the exit status is 0

#### Scenario: A composable's own local captured by a composition's content is still moved
- **WHEN** `compose fun Show(s: &String) { }` and `compose fun Hook(onCall: &() -> Unit) { }` are declared and `compose fun A(n: Int) { val s = "number $n"; Show(s); Hook(onCall = { val c = composition { println(s) } }) }` is checked
- **THEN** the borrow checker emits `E5001` at `s` in the content: `s` is durable inside the content only, so `Show(s)` moves it into the composition

### Requirement: Arguments Reached Through an Rc Keep a Share
A reference argument that is not durable, but whose path dereferences an `Rc` after its last step that is not durable and is durable from there on, MUST be passed as the contents of a share the composition keeps for the call: the group open at the call MUST keep a share of that `Rc` until the call runs again with another one, released at the end of that pass, and keep the same share when the call runs again with a share of the same allocation.

#### Scenario: Rows given shared items of a state's list
- **WHEN** `struct Todo { val id: Int, val title: String }`, `compose fun Row(t: &Todo) { println("row ${t.title}") }` and `compose fun Rows(items: &MutableState<List<Rc<Todo>>>) { for (t in items.value) { key(t.id) { Row(t) } } }` are declared and `fun main() { val items = mutableStateOf(listOf(Rc(Todo(1, "a")), Rc(Todo(2, "b")))); val c = composition { Rows(items) }; items.value.add(Rc(Todo(3, "c"))); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `row a`, `row b`, `row c` and `true`, one per line, and the exit status is 0: the first two rows keep their shares and skip, and only the new one runs

### Requirement: Temporaries and Owned Locals Are Moved Into the Composition
A reference argument of a composable call that is not a place, or that is a whole owned local or by-value parameter of the caller, MUST be moved into the composition at the call (copied when `Copy`) and kept by the group open at the call until the call runs again, the replaced value released at the end of that pass. A later use of a moved local MUST be `E5001`, with a note that a composable keeps what it is given and help suggesting `remember` or `.clone()`.

#### Scenario: A template and a local given to a composable
- **WHEN** `compose fun Label(s: &String) { println(s) }` is declared and `fun main() { val c = composition { val n = 2; Label("count $n"); val label = "x" + "y"; Label(label) } }` runs with `--check-allocations`
- **THEN** stdout is `count 2` and `xy`, one per line, and the exit status is 0

#### Scenario: A local used after a composable kept it
- **WHEN** `compose fun Label(s: &String) { }` is declared and `compose fun Two() { val label = "x" + "y"; Label(label); Label(label) }` is checked
- **THEN** the borrow checker emits `E5001` at the second `label`, with a note that a composable keeps what it is given and help suggesting `remember { ... }`

### Requirement: Arguments That Do Not Outlive a Composable Are Rejected
A reference argument of a composable call that is not durable, not reached through an `Rc` after its last step that is not durable, and not moved MUST be rejected with `E4037`, naming the parameter and the composable, labelling the step that is not durable, with help naming the fixes that apply: sharing the value in an `Rc`, passing the containing object, passing a copy or a clone, or remembering the value.

#### Scenario: An element of a state's list rejected
- **WHEN** `struct Todo { val id: Int, val title: String }` and `compose fun Row(t: &Todo) { }` are declared and `compose fun Rows(items: &MutableState<List<Todo>>) { for (t in items.value) { Row(t) } }` is checked
- **THEN** the type checker emits `E4037` at `t` in `Row(t)`, saying that the argument for `t` may not outlive `Row`, labelling the value of the state `items`, with help suggesting `List<Rc<Todo>>` or passing `items`, and no clone, since `Todo` is not `Clone`

#### Scenario: A var field and a field of a local rejected
- **WHEN** `struct Box { var title: String, val name: String }` and `compose fun Label(s: &String) { }` are declared and `compose fun A(b: &Box) { Label(b.title) }` and `compose fun B() { val b = Box("a", "b"); Label(b.name) }` are checked
- **THEN** the type checker emits `E4037` in `A`, labelling the `var` field `title`, and in `B`, labelling the owned local `b`, each with help suggesting a clone (`b.title.clone()`) or remembering the value

### Requirement: Closures Kept by the Composition Capture What Outlives Them
A function value given to a function-reference parameter of a composable, and a closure literal in a composable body given to one of any callee, MUST be kept by the composition, capturing each path by the first rule that applies: a `Copy` path of `val` fields by copy, a durable place by pointer, a path reaching an `Rc` after its last non-durable step by share, an owned local by move; a `var` local MUST be `E4028`, anything else `E4037`.

#### Scenario: What a row's callbacks capture
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `struct TodoList { val items: MutableState<List<Rc<Todo>>> }`, `fun TodoList.remove(id: Int) { }`, `compose fun Button(onClick: &() -> Unit) { }` and `compose fun Screen(list: &TodoList) { for (todo in list.items.value) { Button(onClick = { list.remove(todo.id) }); Button(onClick = { todo.done = true }) } }` are checked
- **THEN** the file typechecks: the first closure captures a pointer to `list` and a copy of `todo.id`, and the second a share of the `Rc` `todo` names

#### Scenario: A closure capturing an element of a state's list rejected
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `compose fun Button(onClick: &() -> Unit) { }` and `compose fun Screen(items: &MutableState<List<Todo>>) { for (todo in items.value) { Button(onClick = { todo.done = true }) } }` are checked
- **THEN** the type checker emits `E4037` at the capture of `todo`, saying that it may not outlive the composition, with help suggesting `List<Rc<Todo>>`

#### Scenario: A modifier's callback in a composable body is kept
- **WHEN** `struct Model { var n: Int }`, `fun Model.inc() { n += 1 }` and `compose fun Card(model: &Model) { Box(modifier = Modifier.size(20.dp).clickable { model.inc() }) { } }` are checked, importing the toolkit
- **THEN** the file typechecks: the closure given to the plain function `clickable` is kept by `Card`'s group and captures a pointer to `model`

### Requirement: Values Built From Callbacks Hold Them
A call returning a keeper (a `@Keeper` struct: `Composition`, `Modifier`) MUST hold the borrows of every argument that is or holds a reference, receiver included, by the callee's signature. Such a keeper MUST be checked as any value holding borrows (`E5006`, `E5008`); stored in a field, payload, box, list, state or top-level value, or given to a generic or `escaping` parameter, it MUST be `E5007`; given to a composable, its borrows MUST be durable (`E4037`).

#### Scenario: A remembered modifier with a callback rejected
- **WHEN** `compose fun A() { val c = remember { mutableStateOf(0) }; val m = remember { Modifier.clickable { c.value += 1 } } }` and `compose fun B(onClick: &() -> Unit) { val m = remember { Modifier.clickable(onClick = onClick) } }` are checked, importing the toolkit
- **THEN** the borrow checker emits `E5008` in `A`, the calculation returning a borrow of its own closure, and `E5007` in `B`, a modifier holding a borrow given to `remember`'s result

#### Scenario: A helper forwarding a callback into a modifier
- **WHEN** `fun Modifier.selectable(onSelect: &() -> Unit): Modifier = clickable(onClick = onSelect)` and `fun Modifier.wrapped(onSelect: &() -> Unit): Modifier = clickable { onSelect() }` are checked, importing the toolkit
- **THEN** the borrow checker accepts `selectable`, whose result is tied to `onSelect`, and emits `E5008` for `wrapped`, which returns a borrow of its own closure

### Requirement: Keepers Given by Reference or Captured Hold Durable Borrows
A keeper given to a reference parameter of a composable, or taken by a closure the composition keeps, MUST hold durable borrows only (`E4037` otherwise), as one given by value. A keeper local given by reference MUST be moved into the composition, never lent from the frame.

#### Scenario: A modifier given by reference is moved into the composition
- **WHEN** `compose fun Card(m: &Modifier, t: &MutableState<Int>) { println("card ${t.value}"); Box(modifier = m) { } }` and `compose fun Screen() { val t = remember { mutableStateOf(0) }; val m = Modifier.size(50.dp).padding(3.dp); Card(m, t); Box(modifier = Modifier.size(20.dp).clickable { t.value += 1 }) { } }` run headless through `runApp { Screen() }` under `--check-allocations`, with the script `click 10 10` and `dump tree`
- **THEN** stdout is `card 0`, `card 1` and a tree whose first box shows `size(50x50) padding(3)`, and the exit status is 0: the local `m` is moved into the composition, so `Card` restarted alone reads the kept modifier, not the screen's ended frame

#### Scenario: A modifier holding a local's callback rejected
- **WHEN** `compose fun Card(m: &Modifier) { Box(modifier = m) { } }` and `compose fun Show(onShow: &() -> Modifier) { Box(modifier = onShow()) { } }` are declared and `compose fun A(n: Int) { val text = "t $n"; val cb = { println(text) }; Card(Modifier.clickable(onClick = cb)) }` and `compose fun B(n: Int) { val text = "t $n"; val cb = { println(text) }; val m = Modifier.clickable(onClick = cb); Show(onShow = { m }) }` are checked, importing the toolkit
- **THEN** the type checker emits `E4037` in `A` at the modifier given to `Card` and in `B` at the capture of `m`, each labelling the local `cb`, with help to write the callback in the call that makes the modifier or take it as a function reference parameter

### Requirement: Keepers Made Through Function Values Hold What They Borrow
A keeper returned by a call of a function value, or by a call given a function value by value, MUST hold what that function value borrows; given to a composable, those borrows MUST be durable (`E4037`).

#### Scenario: A modifier made through a function value rejected
- **WHEN** `fun make(f: () -> Modifier): Modifier = f()` is declared and `compose fun A(n: Int) { val text = "t $n"; val cb = { println(text) }; val f: () -> Modifier = { Modifier.clickable(onClick = cb) }; Box(modifier = f()) { } }` and `compose fun B(n: Int) { val text = "t $n"; val cb = { println(text) }; Box(modifier = make { Modifier.clickable(onClick = cb) }) { } }` are checked, importing the toolkit
- **THEN** the type checker emits `E4037` at the modifier of each `Box`, labelling the local `f` in `A` and the capture of `cb` in `B`, locals of the composable that end with its call

### Requirement: Compositions Hold the Borrows of Their Content
A closure given to a by-value function parameter of a `@DrivesComposition` function MUST own its environment and MAY hold borrows, which the keeper the call returns or writes through MUST hold, checked as any borrow (`E5003`, `E5005`, `E5006`, `E5008`). A keeper holding borrows stored in a field, payload, box, list, state or top-level value, or passed to a generic or `escaping` parameter, MUST be `E5007`.

#### Scenario: A composition keeps its state borrowed
- **WHEN** `compose fun Screen(s: &MutableState<Int>) { println(s.value) }` and `fun consume(s: MutableState<Int>) {}` are declared and `fun main() { val s = mutableStateOf(0); val c = composition { Screen(s) }; consume(s); c.recompose() }` is checked
- **THEN** the borrow checker emits `E5005` at `s` in `consume(s)`, labelling the content's borrow of `s` and the later use of `c`

#### Scenario: A composition returned with the content it was given
- **WHEN** `fun show(): Composition = composition { println("shown") }` and `fun watch(s: &MutableState<Int>): Composition = composition { println(s.value) }` are declared and `fun main() { val c = show(); println(c.recompose()); val s = mutableStateOf(1); val w = watch(s); s.value = 2; println(w.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `shown`, `false`, `1`, `2` and `true`, one per line, and the exit status is 0

#### Scenario: New content holding borrows given to a composition in a local
- **WHEN** `compose fun Show(s: &String) { println(s) }` is declared and `fun main() { val a = "x" + "y"; val b = "z" + "w"; val c = composition { Show(a) }; c.setContent { Show(b) }; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `xy`, `zw` and `false`, one per line, and the exit status is 0: the composition in a local holds the borrows of both contents

#### Scenario: Storing a composition that holds borrows rejected
- **WHEN** `struct App { val c: Composition }` is declared and `fun main() { val s = mutableStateOf(0); val app = App(composition { println(s.value) }) }` is checked
- **THEN** the borrow checker emits `E5007` at the composition stored in `App`, saying that a composition holding borrows of its content cannot be stored there

## REMOVED Requirements

### Requirement: Closures Given to Attached Parameters Capture States Through Weak Handles
**Reason**: Weak captures are removed (user direction 2026-10-21: "I don't want to do the hack with the 'weak ticket' for `MutableState`"). A closure the composition keeps captures a state it uses as a pointer, since the state is durable or the closure is rejected.
**Migration**: See "Closures Kept by the Composition Capture What Outlives Them".

### Requirement: Attached Function Values Stay Attached
**Reason**: `attached` is removed; callbacks are function references (`&() -> Unit`), `Copy` like every shared reference, kept only by composables, which the composable rule makes safe.
**Migration**: Write `onClick: &() -> Unit` for `onClick: attached () -> Unit`. The scenarios "Forwarding a handler from inside a content lambda" and "Sharing one callback among handlers" hold with references ("One callback given to several children"); keeping a callback elsewhere is rejected as for any reference (`E5007`, `E4022`).

### Requirement: An Escaping Closure Using a Borrowed State Suggests a Weak Reference
**Reason**: Weak references are removed.
**Migration**: An escaping closure that uses a state takes a share of an `Rc` holding it (`shared-references`); `E5007`'s help suggests `Rc`.

### Requirement: Weak Captures Keep Their States Borrowed
**Reason**: Weak captures are removed; a composition's content borrows what it uses, and the composition holds those borrows.
**Migration**: See "Compositions Hold the Borrows of Their Content".

### Requirement: Compositions Holding Weak Captures Stay Tracked
**Reason**: Weak captures and `E5010` are removed; a keeper holding borrows is tracked as any value holding borrows, and storing one where borrows are not tracked is `E5007`.
**Migration**: See "Compositions Hold the Borrows of Their Content", which keeps the scenario of a stored composition as "Storing a composition that holds borrows rejected".

### Requirement: Handlers Made Outside Composable Code Last Until the End of Their Statement
**Reason**: Outside composable code nothing registers callbacks: function references given to plain functions are statement temporaries the callee cannot keep, and compositions own the content they are given by value.
**Migration**: A function that kept an attached callback past its call (`fun start(onDone: attached () -> Unit): Composition = composition { onDone() }`) takes it by value as an owned function value moved into the content, or takes the content itself.

## MODIFIED Requirements

### Requirement: Values Written Into a State Escape
A value written into a state, by `mutableStateOf`, `value =`, the result of `update`'s transform or a compound assignment, MUST be at an owning position: a closure written there owns its captures, and a function value or keeper that may hold a borrow is `E5007`, as for a generic parameter.

#### Scenario: A borrowing closure stored in a state rejected
- **WHEN** `fun f(s: &MutableState<() -> Int>, r: &String) { s.value = { r.length + 1 } }` is checked
- **THEN** the borrow checker emits `E5007`, labelling the capture of `r`

#### Scenario: A handler stored in a state owns its captures
- **WHEN** `fun main() { val n = 2; val s = mutableStateOf({ 0 }); s.value = { n * 3 }; val f = &s.value; println(f()) }` runs with `--check-allocations`
- **THEN** stdout is `6`, and the exit status is 0
