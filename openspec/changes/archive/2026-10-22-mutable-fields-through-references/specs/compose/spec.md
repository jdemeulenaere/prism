## ADDED Requirements

### Requirement: A Part Reached Through a Var Field Has No Identity
A borrowed argument reaching a part of a remembered value, a top-level value or a borrowed parameter's referent through a `var` field MUST have no version, so that its callee runs in a replaceable group: a write through any reference may change that part without a version.

#### Scenario: A part reached through a var field has no identity
- **WHEN** `struct Holder { var title: String }`, `compose fun Show(s: &String) { println("show $s") }` and `compose fun Screen(tick: &State<Int>) { val h = remember { Holder("a") }; if (tick.value == 1) { h.title = "b" }; println("screen ${tick.value}"); Show(h.title) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `show a`, `screen 1`, `show b` and `true`, one per line, and the exit status is 0: `h.title` is reached through a `var` field, so `Show` runs in a replaceable group and shows the write

## MODIFIED Requirements

### Requirement: Callers Say What They Know of Each Argument
A call of a composable MUST tell the callee, for each argument, that it is static (a constant, a value read from a top-level `val`, or a borrow of one or of its `val` fields), that it forwards a parameter of the caller with what the caller knows of it (static, the same or different, as the caller was told or found by comparing), a borrow of a borrowed parameter's whole referent included, or that it is uncertain. A callee MUST trust static and same arguments without comparing them.

#### Scenario: A forwarded unchanged parameter is not compared again
- **WHEN** `compose fun Inner(n: Int) { println("inner") }`, `compose fun Outer(n: Int, s: String) { Inner(n) }`, `fun screen(s: String): compose () -> Unit = { Outer(5, s.clone()) }` and `fun main() { val c = composition(screen("a")); c.setContent(screen("b")) }` run
- **THEN** stdout is `inner` once: `Outer` runs again for its changed `String`, and passes `n` to `Inner` as static

#### Scenario: An element of a top-level list chosen by an index is compared
- **WHEN** `val Items: List<String> = listOf("a", "b")`, `compose fun Show(s: &String) { println("show $s") }`, `compose fun Pick(i: Int) { println("pick $i"); Show(Items[i]) }` and `compose fun Screen(i: &State<Int>) { Pick(i.value) }` are declared and `fun main() { val i = mutableStateOf(0); val c = composition { Screen(i) }; i.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `pick 0`, `show a`, `pick 1`, `show b` and `true`, one per line, and the exit status is 0: a borrow of a top-level value is static only when it names the value or a field of it, since an index may change between passes

### Requirement: A Borrowed Argument's Identity Is Its Address and Its Source's Version
A borrowed argument of a composable call MUST carry its address and the version of its source: the current version of the state whose contents it borrows; a permanent version for a remembered value or a top-level `val`; the caller's own for a borrowed parameter of the caller, or a part of its referent; and none for anything else. Two identities MUST be the same exactly when their addresses and their versions are equal and the version is not none.

#### Scenario: A remembered value keeps its identity
- **WHEN** `compose fun Show(s: &String) { println("show $s") }` and `compose fun Screen(tick: &State<Int>) { val s = remember { "a" + "b" }; println("screen ${tick.value}"); Show(s) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `show ab`, `screen 1` and `true`, one per line, and the exit status is 0

#### Scenario: A top-level value keeps its identity
- **WHEN** `val Greeting: String = "hello"`, `compose fun Show(s: &String) { println("show $s") }` and `compose fun Screen(tick: &State<Int>) { println("screen ${tick.value}"); Show(Greeting) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs
- **THEN** stdout is `screen 0`, `show hello`, `screen 1` and `true`, one per line

#### Scenario: A part of a borrowed parameter keeps its identity
- **WHEN** `struct Item { val id: Int, val title: String }`, `compose fun Show(s: &String) { println("show $s") }`, `compose fun ItemView(item: &Item, tick: &State<Int>) { println("item ${tick.value}"); Show(item.title) }` and `compose fun Screen(items: &State<List<Item>>, tick: &State<Int>) { ItemView(items.value[0], tick) }` are declared and `fun main() { val items = mutableStateOf(listOf(Item(1, "a" + "b"))); val tick = mutableStateOf(0); val c = composition { Screen(items, tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `item 0`, `show ab`, `item 1` and `true`, one per line, and the exit status is 0: `ItemView` recomposes alone and passes its item's version down with `item.title`, so `Show` skips

#### Scenario: A composable lambda forwards its parameter's identity
- **WHEN** `compose fun Show(s: &String) { println("show $s") }`, `compose fun Each(items: &State<List<String>>, item: compose (&String) -> Unit) { for (s in items.value) { item(s) } }` and `compose fun Screen(items: &State<List<String>>, tick: &State<Int>) { println("screen ${tick.value}"); Each(items) { s -> Show(s) } }` are declared and `fun main() { val items = mutableStateOf(listOf("a", "b")); val tick = mutableStateOf(0); val c = composition { Screen(items, tick) }; tick.value = 1; println(c.recompose()) }` runs
- **THEN** stdout is `screen 0`, `show a`, `show b`, `screen 1` and `true`, one per line

#### Scenario: A borrow captured by a key lambda keeps its identity
- **WHEN** `compose fun Show(s: &String) { println("show $s") }` and `compose fun Screen(items: &State<List<String>>, tick: &State<Int>) { println("screen ${tick.value}"); for (s in items.value) { key(s.length) { Show(s) } } }` are declared and `fun main() { val items = mutableStateOf(listOf("a", "bb")); val tick = mutableStateOf(0); val c = composition { Screen(items, tick) }; tick.value = 1; println(c.recompose()) }` runs
- **THEN** stdout is `screen 0`, `show a`, `show bb`, `screen 1` and `true`, one per line

