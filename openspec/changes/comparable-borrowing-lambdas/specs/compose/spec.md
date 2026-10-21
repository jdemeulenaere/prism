## MODIFIED Requirements

### Requirement: Parameters That Can Be Kept
A parameter, the receiver and context parameters included, MUST be keepable when its type is `Copy` and holds no borrow, by declared markers alone (a type parameter only when bounded by `Copy`), when it is a shared borrow `&T` of any type, when it is an `escaping` or `attached` non-composable function type, each also as a nullable, or when it is a plain non-composable function type that is not nullable. An `escaping` function value MUST be kept only when its closure owns nothing but `Copy` captures and weak handles; an `attached` one always, as its handle; a plain one when its lambda is comparable.

#### Scenario: Which composables are skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring `struct Point : Copy { val x: Int }` and the composables `A(n: Int, p: Point)`, `B(s: String)`, `C(r: &Int)`, `D(content: compose () -> Unit)`, `<T> E(x: T)`, `<T : Copy> F(x: T)`, `G(onClick: escaping () -> Unit)`, `H(): Int`, `I(s: &State<Int>, m: &MutableState<String>)`, `J(onClick: attached () -> Unit)`, `K(s: MutableState<Int>)`, `L(s: (&String)?, p: &Point)` and `M(r: &mut Int)`
- **THEN** the headers of `A`, `C`, `F`, `G`, `I`, `J` and `L` are marked `skippable`, and those of the others are not

#### Scenario: A handler owning a String kept by its handle
- **WHEN** `compose fun Plus(onClick: attached () -> Unit) { println("plus") }` and `compose fun Screen(tick: &State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1`, `plus` and `true`, one per line, and the exit status is 0: the rebuilt handler owns a `String`, so it is never equal to the old one and gets a new handle, which `Plus` keeps

#### Scenario: A plain function parameter makes a composable skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring the composables `N(f: () -> Int)`, `O(f: (() -> Int)?)`, `P(f: compose () -> Int)` and `Q(n: Int, f: (Int) -> Bool)`
- **THEN** the headers of `N` and `Q` are marked `skippable`, and those of `O` and `P` are not

### Requirement: Every Restartable Composable Can Skip
A composable returning `Unit` whose parameters are all keepable MUST be skippable. It MUST keep its arguments in its group's slots, `Copy` values by copy, `escaping` function values as a keepable copy, plain function values as their kept lambda, borrowed states as weak handles and other borrows as their identity, and MUST skip its body, dropping what it owns, when every argument is the same as the kept one (by `==`, by closure and captures, by identity, or as its caller says) and its scope is valid. Nothing MUST be cloned or compared by contents.

#### Scenario: Equal arguments skip the body
- **WHEN** `compose fun Badge(n: Int) { println("badge") }`, `fun screen(): compose () -> Unit = { Badge(1) }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run
- **THEN** `badge` is printed only on the first composition

#### Scenario: Changed arguments run the body
- **WHEN** `compose fun Badge(n: Int) { println("badge $n") }`, `fun screen(n: Int): compose () -> Unit = { Badge(n) }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(1)); c.setContent(screen(2)) }` run
- **THEN** stdout is `badge 1` and `badge 2`

#### Scenario: Handler capturing a Copy value is stable
- **WHEN** `compose fun Plus(onClick: escaping () -> Unit) { println("plus") }`, `fun screen(id: Int): compose () -> Unit = { Plus(onClick = { println(id) }) }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(1)); c.setContent(screen(2)) }` run
- **THEN** `plus` is printed twice: the second pass builds a closure equal to the kept one, and the third one with another capture

#### Scenario: Handler capturing a state handle is stable
- **WHEN** `compose fun Plus(onClick: attached () -> Unit) { println("plus") }` and `compose fun Screen(count: &MutableState<Int>, tick: &State<Int>) { println("screen ${tick.value}"); Plus(onClick = { count.value += 1 }) }` are declared and `fun main() { val count = mutableStateOf(0); val tick = mutableStateOf(0); val c = composition { Screen(count, tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`: the handler rebuilt with a weak handle of the same `count` equals the kept one, so `Plus` skips

#### Scenario: A handler owning a String is never kept
- **WHEN** `compose fun Plus(onClick: escaping () -> Unit) { println("plus") }`, `fun screen(): compose () -> Unit = { val s = "a" + "b"; Plus(onClick = { println(s) }) }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run with `--check-allocations`
- **THEN** `plus` is printed twice, and the exit status is 0

#### Scenario: String parameters are always changed
- **WHEN** `compose fun Title(s: String) { println("title") }`, `fun screen(): compose () -> Unit = { Title("a") }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run
- **THEN** `title` is printed twice

#### Scenario: A handler copying a field of a borrowed parameter is stable
- **WHEN** `struct Item { val id: Int, val title: String }`, `compose fun Plus(onClick: escaping () -> Unit) { println("plus") }` and `compose fun ItemRow(item: &Item, tick: &State<Int>) { println("row ${tick.value}"); Plus(onClick = { println(item.id) }) }` are declared and `fun main() { val item = Item(1, "a" + "b"); val tick = mutableStateOf(0); val c = composition { ItemRow(item, tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `row 0`, `plus`, `row 1` and `true`, and the exit status is 0: the handler owns only a copy of `item.id`, so the rebuilt handler equals the kept one and `Plus` skips

#### Scenario: A borrowed state is compared by identity
- **WHEN** `compose fun Label(s: &State<Int>) { println("label ${s.value}") }` and `compose fun Screen(a: &State<Int>, b: &State<Int>, pick: &State<Int>) { println("screen ${pick.value}"); Label(if (pick.value > 1) b else a) }` are declared and `fun main() { val a = mutableStateOf(1); val b = mutableStateOf(2); val pick = mutableStateOf(0); val c = composition { Screen(a, b, pick) }; pick.value = 1; println(c.recompose()); pick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label 1`, `screen 1`, `true`, `screen 2`, `label 2` and `true`, one per line: `Label` skips while it is given the same state, and runs when it is given another

#### Scenario: A list's rows skip until the list changes
- **WHEN** `compose fun Row(s: &String) { println("row $s") }` and `compose fun Rows(items: &State<List<String>>, tick: &State<Int>) { println("rows ${tick.value}"); for (s in items.value) { Row(s) } }` are declared and `fun main() { val items = mutableStateOf(listOf("a", "b")); val tick = mutableStateOf(0); val c = composition { Rows(items, tick) }; tick.value = 1; println(c.recompose()); items.value.add("c"); println(c.recompose()); tick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `rows 0`, `row a`, `row b`, `rows 1`, `true`, `rows 1`, `row a`, `row b`, `row c`, `true`, `rows 2` and `true`, one per line, and the exit status is 0: the rows skip while their list keeps its version, and the append reruns each row once

### Requirement: The Runtime Runs Program Code Only Through Function Values
The runtime MUST run program code only by calling function values through their descriptors' slots, and by calling the drop and equality entries that slot types and descriptors name and the entries of the kept-lambda records that descriptors name. It MUST NOT keep a code address of its own, so a function value it holds always runs the code its slot holds when it is called.

#### Scenario: A restart function reaches its closure's current code
- **WHEN** a Rust test keeps a restart function whose descriptor names a slot, points that slot at other code between two passes, and invalidates the scope
- **THEN** the second pass runs the other code

## ADDED Requirements

### Requirement: Lambdas Given to Plain Parameters Are Kept by Their Identity
A closure a composable body gives to a plain function parameter of a composable call MUST be comparable when it borrows its captures and each is a `Copy` value without borrows, a state object, a reference, or a place reached through a reference; one without captures always is. The callee MUST keep it by its closure and captures, values compared with `==`, state objects by identity, references and places by address and version, and MUST find it the same exactly when all are the same.

#### Scenario: A provider of a borrowed list skips until the list changes
- **WHEN** `compose fun Count(n: () -> Int) { println("count ${n()}") }` and `compose fun Screen(items: &State<List<String>>, tick: &State<Int>) { println("screen ${tick.value}"); val list = &items.value; Count(n = { list.size }) }` are declared and `fun main() { val items = mutableStateOf(listOf("a", "b")); val tick = mutableStateOf(0); val c = composition { Screen(items, tick) }; tick.value = 1; println(c.recompose()); items.value.add("c"); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `count 2`, `screen 1`, `true`, `screen 1`, `count 3` and `true`, one per line, and the exit status is 0: the rebuilt lambda borrows the same list with the same version, so `Count` skips until the append gives the list a new version

#### Scenario: A provider copying a Copy value skips while the value is equal
- **WHEN** the `Count` above and `compose fun Screen(tick: &State<Int>) { val half = tick.value / 2; println("screen ${tick.value}"); Count(n = { half }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()); tick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `count 0`, `screen 1`, `true`, `screen 2`, `count 1` and `true`, one per line, and the exit status is 0

#### Scenario: A provider borrowing a field of a remembered item skips
- **WHEN** `struct Item { val title: String, val count: MutableState<Int> }`, the `Count` above, `compose fun Row(item: &Item, tick: &State<Int>) { println("row ${tick.value}"); Count(n = { item.title.length + item.count.value }) }` and `compose fun Screen(tick: &State<Int>) { val item = remember { Item("a" + "b", mutableStateOf(1)) }; Row(item, tick) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `row 0`, `count 3`, `row 1` and `true`, one per line, and the exit status is 0: the lambda keeps the title's address with the remembered item's version and the count's state by identity

#### Scenario: A function name given to a plain parameter skips
- **WHEN** the `Count` above, `fun two(): Int = 2` and `compose fun Screen(tick: &State<Int>) { println("screen ${tick.value}"); Count(n = two) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs
- **THEN** stdout is `screen 0`, `count 2`, `screen 1` and `true`, one per line

#### Scenario: Typing skips a provider of a borrowed list
- **WHEN** a headless app's screen remembers a draft text and a list state of three items, shows a `TextField` of the draft and calls `compose fun LeftCount(left: () -> Int) { Text("${left()} left") }` with `{ list.count { !it.done.value } }` for `val list = &items.value`, and its event script types two characters and dumps the recompositions before and after
- **THEN** the second dump counts `LeftCount` as skipped twice and run never since the first, while the screen ran twice

### Requirement: A Lambda Without Identity Runs in a Replaceable Group
A call of a restartable composable given a plain function value that is not comparable, or whose lambda has a capture reached through a reference without identity (version `0`), MUST run the callee's body in a replaceable group of the same key: never skipped, keeping nothing, and not a restart scope, so that a state it reads registers the nearest restart scope enclosing the call.

#### Scenario: A provider borrowing a local string always recomposes
- **WHEN** the `Count` above and `compose fun Screen(tick: &State<Int>) { val s = "a" + "b"; println("screen ${tick.value}"); Count(n = { s.length }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `count 2`, `screen 1`, `count 2` and `true`, one per line, and the exit status is 0

#### Scenario: A provider borrowing through a reference to a local is not a restart scope
- **WHEN** the `Count` above and `compose fun Screen(n: &State<Int>) { val s = "a" + "b"; val r = &s; println("screen"); Count(n = { r.length + n.value }) }` are declared and `fun main() { val n = mutableStateOf(0); val c = composition { Screen(n) }; n.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `count 2`, `screen`, `count 3` and `true`, one per line, and the exit status is 0: the lambda's capture has no identity, so `Count` runs in a replaceable group, and its read of `n` registered `Screen`, which recomposes and calls it again

#### Scenario: A provider capturing a borrowed state parameter is not a restart scope
- **WHEN** `struct Todo { val done: MutableState<Int> }`, `fun read(s: &State<Int>): Int = s.value`, the `Count` above, `compose fun Row(s: &State<Int>) { println("row"); Count(n = { read(s) }) }` and `compose fun Screen(items: &State<List<Todo>>) { println("screen"); Row(items.value[0].done) }` are declared and `fun main() { val items = mutableStateOf(listOf(Todo(mutableStateOf(1)))); val c = composition { Screen(items) }; items.value[0].done.value = 7; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `row`, `count 1`, `row`, `count 7` and `true`, one per line, and the exit status is 0: `Row` keeps its state by its cell, so its borrow of the state object forwards no version, the lambda capturing it runs `Count` in a replaceable group, and the read registered `Row`

### Requirement: A Scope Restarted Alone Calls Its Kept Lambda
A restart scope recomposed alone MUST call the lambda it kept, with the captures it kept, reading neither its caller's frame nor freed memory. Whenever it does, the data each kept capture reaches MUST be unchanged: a write, move or removal of that data MUST make an enclosing scope recompose first, in the same pass, which gives the callee a new lambda or removes it.

#### Scenario: A provider's state read restarts its callee alone
- **WHEN** `struct Todo { val done: MutableState<Bool> }`, the `Count` above and `compose fun Screen(items: &State<List<Todo>>) { println("screen"); val list = &items.value; Count(n = { list.count { it.done.value } }) }` are declared and `fun main() { val items = mutableStateOf(listOf(Todo(mutableStateOf(false)), Todo(mutableStateOf(false)))); val c = composition { Screen(items) }; items.value[1].done.value = true; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `count 0`, `count 1` and `true`, one per line, and the exit status is 0: the item's state registered `Count`, which restarts alone from the lambda it kept

#### Scenario: A provider reading a borrowed state restarts its callee alone
- **WHEN** the `Count` above and `compose fun Screen(items: &State<List<String>>) { println("screen"); Count(n = { items.value.size }) }` are declared and `fun main() { val items = mutableStateOf(listOf("a")); val c = composition { Screen(items) }; items.value.add("b"); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `count 1`, `count 2` and `true`, one per line, and the exit status is 0: the lambda keeps the state by identity, and only `Count` read it

#### Scenario: A provider whose list grew is given again by its parent
- **WHEN** the `Count` above and `compose fun Screen(items: &State<List<String>>, k: &State<Int>) { println("screen ${items.value.size}"); val list = &items.value; Count(n = { list.size + k.value }) }` are declared and `fun main() { val items = mutableStateOf(listOf("a" + "b")); val k = mutableStateOf(0); val c = composition { Screen(items, k) }; k.value = 1; println(c.recompose()); items.value.add("c" + "d"); k.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 1`, `count 1`, `count 2`, `true`, `screen 2`, `count 4` and `true`, one per line, and the exit status is 0: `Count` restarted alone while the list kept its version, and after the append `Screen` recomposed first and gave it the list's new address

#### Scenario: A provider whose item was removed is never restarted
- **WHEN** the `Count` above and `compose fun Screen(items: &State<List<String>>, k: &State<Int>) { println("screen ${items.value.size}"); if (items.value.size > 0) { val first = &items.value[0]; Count(n = { first.length + k.value }) } }` are declared and `fun main() { val items = mutableStateOf(listOf("a" + "b")); val k = mutableStateOf(0); val c = composition { Screen(items, k) }; items.value.removeAt(0); k.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 1`, `count 2`, `screen 0` and `true`, one per line, and the exit status is 0

#### Scenario: A forwarded provider restarts alone
- **WHEN** the `Count` above, `compose fun Middle(n: () -> Int, tick: &State<Int>) { println("middle ${tick.value}"); Count(n) }` and `compose fun Screen(items: &State<List<String>>, tick: &State<Int>, k: &State<Int>) { val list = &items.value; Middle(n = { list.size + k.value }, tick = tick) }` are declared and `fun main() { val items = mutableStateOf(listOf("a")); val tick = mutableStateOf(0); val k = mutableStateOf(0); val c = composition { Screen(items, tick, k) }; tick.value = 1; println(c.recompose()); k.value = 5; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `middle 0`, `count 1`, `middle 1`, `true`, `count 6` and `true`, one per line, and the exit status is 0: `Middle` restarted alone from its kept lambda and forwarded it as the same, so `Count` skipped, and the read of `k` restarted `Count` alone from its own

#### Scenario: Providers reordered by their keys restart from their new places
- **WHEN** `struct Item { val id: Int, val title: String }`, the `Count` above and `compose fun Screen(items: &State<List<Item>>, k: &State<Int>) { println("screen"); for (item in items.value) { key(item.id) { Count(n = { item.id * 100 + item.title.length + k.value }) } } }` are declared and `fun main() { val items = mutableStateOf(listOf(Item(1, "a" + "b"), Item(2, "c" + "de"))); val k = mutableStateOf(0); val c = composition { Screen(items, k) }; val first = items.value.removeAt(0); items.value.add(first); k.value = 1; println(c.recompose()); k.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `count 102`, `count 203`, `screen`, `count 204`, `count 103`, `true`, `count 205`, `count 104` and `true`, one per line, and the exit status is 0: the move gave the list a new version, so `Screen` recomposed first and gave each moved `Count` its item's new address before either restarted alone

#### Scenario: A provider built in a content lambda restarts alone
- **WHEN** `struct Item { val title: String }`, the `Count` above, `compose fun Wrap(content: compose () -> Unit) { content() }`, `compose fun Row(item: &Item, k: &State<Int>) { Wrap { Count(n = { item.title.length + k.value }) } }` and `compose fun Screen(items: &State<List<Item>>, k: &State<Int>) { println("screen ${items.value.size}"); for (item in items.value) { Row(item, k) } }` are declared and `fun main() { val items = mutableStateOf(listOf(Item("a" + "b"))); val k = mutableStateOf(0); val c = composition { Screen(items, k) }; k.value = 1; println(c.recompose()); items.value.removeAt(0); items.value.add(Item("cde" + "f")); k.value = 2; println(c.recompose()); k.value = 3; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 1`, `count 2`, `count 3`, `true`, `screen 1`, `count 6`, `true`, `count 7` and `true`, one per line, and the exit status is 0: the lambda keeps the title's address with the version the content lambda captured for it, and the replaced item reaches `Count` through `Screen` before it restarts alone again

### Requirement: Keeping a Lambda Allocates Nothing in Steady State
Comparing a lambda with the kept one, and keeping a new lambda of the same closure, MUST NOT allocate: a kept lambda's slot MUST be allocated only when it is created or given a lambda of a closure whose kept form has another size.

#### Scenario: Kept lambdas in steady state
- **WHEN** `crates/prism-compose/tests/allocations.rs` composes 1,000 restart groups that each keep a lambda, then runs 100 passes that give each the same lambda and 100 that give each a lambda of the same closure with another capture
- **THEN** the counting allocator records no allocation and no free during the last 98 passes of each series

### Requirement: A Reload Gives Kept Lambdas Again
After a reload of the unit that builds a lambda, the composable that kept it MUST run its body with the lambda its caller gives in the next pass, whether or not the composable's own file was reloaded.

#### Scenario: An edited provider reaches a composable of another file
- **WHEN** a watch session runs a headless app whose `Screen` remembers `val n = remember { mutableStateOf(1) }` and calls `LeftCount(left = { n.value })`, `LeftCount` being declared in another file as `compose fun LeftCount(left: () -> Int) { Text("${left()} left") }`, dumps it, edits the lambda to `{ n.value + 1 }` and dumps it again
- **THEN** the first dump shows `1 left` and the second `2 left`, `LeftCount` having run once after the reload
