# Spec Delta: compose

## MODIFIED Requirements

### Requirement: Parameters That Can Be Kept
A parameter, receiver and context ones included, MUST be keepable when its type is `Copy` without borrows by declared markers (a type parameter only if bounded by `Copy`), or a `String`, kept as a reference to it, or a shared reference `&T` to any type, a function type included, each also nullable. A by-value parameter of any other type (an owned function value, composable content) and a `&mut` reference MUST NOT be keepable.

#### Scenario: Which composables are skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring `struct Point : Copy { val x: Int }` and the composables `A(n: Int, p: Point)`, `B(s: String)`, `C(r: &Int)`, `D(content: compose () -> Unit)`, `<T> E(x: T)`, `<T : Copy> F(x: T)`, `G(onClick: escaping () -> Unit)`, `H(): Int`, `I(s: &State<Int>, m: &MutableState<String>)`, `J(onClick: &() -> Unit)`, `K(s: MutableState<Int>)`, `L(s: (&String)?, p: &Point)` and `M(r: &mut Int)`
- **THEN** the headers of `A`, `B`, `C`, `F`, `I`, `J` and `L` are marked `skippable`, and those of the others are not

#### Scenario: A handler owning a String kept by its handle
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(tick: &State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, and the exit status is 0: the rebuilt closure holds a string equal to the kept one's, so it is equal to the kept closure, which stays, and `Plus` is skipped

#### Scenario: A plain function parameter makes a composable skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring the composables `N(f: &() -> Int)`, `O(f: (&() -> Int)?)`, `P(f: compose () -> Int)`, `Q(n: Int, f: &(Int) -> Bool)` and `R(f: () -> Int)`
- **THEN** the headers of `N`, `O` and `Q` are marked `skippable`, since a function reference is kept by its address, and those of `P` and `R`, whose function values are owned by the call, are not

#### Scenario: A string parameter is kept and compared with ==
- **WHEN** `compose fun Label(text: String) { println("label $text") }` and `compose fun Screen(n: &MutableState<Int>) { println("screen"); Label("n is ${n.value / 10}") }` are declared and `fun main() { val n = mutableStateOf(1); val c = composition { Screen(n) }; n.value = 2; c.recompose(); n.value = 10; c.recompose() }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `label n is 0`, `screen`, `screen` and `label n is 1`, one per line, and the exit status is 0: the second pass gives an equal string and `Label` is skipped

### Requirement: Kept Arguments Are Compared by Address
A skippable composable MUST keep each reference argument as its address, with no version, and each `Copy` or `String` argument by value, and a call MUST skip when each argument is the same as the kept one: equal by `==` for a `Copy` value or a string, and equal by address for a reference unless the caller says it is different, which it MUST say for a temporary or owned local, other than a string, that it moved into the composition and did not keep.

#### Scenario: A forwarded callback skips
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(tick: &MutableState<Int>, onClick: &() -> Unit) { println("screen ${tick.value}"); Plus(onClick) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) { println("x") } }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, and the exit status is 0

#### Scenario: A lambda rebuilt with equal captures skips its callee
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(tick: &MutableState<Int>) { println("screen ${tick.value}"); val n = tick.value / 10; Plus(onClick = { println(n) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()); tick.value = 10; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1`, `true`, `screen 10`, `plus` and `true`, one per line, and the exit status is 0: the equal closure keeps its kept place, and the one with another capture replaces it

#### Scenario: A moved temporary always reruns its callee
- **WHEN** `struct Tag { val n: Int }`, `compose fun Label(t: &Tag) { println("label ${t.n}") }` and `compose fun Screen(tick: &MutableState<Int>) { println("screen ${tick.value}"); Label(Tag(1)) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label 1`, `screen 1`, `label 1` and `true`, one per line, and the exit status is 0

#### Scenario: An equal string temporary skips its callee
- **WHEN** `compose fun Label(s: &String) { println("label $s") }` and `compose fun Screen(tick: &MutableState<Int>) { println("screen ${tick.value}"); Label("a" + "b") }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label ab`, `screen 1` and `true`, one per line, and the exit status is 0: the new string equals the kept one, which keeps its place, and the new one is released

### Requirement: The Group of a Call Keeps What the Call Is Given
What a call moves into the composition, and the shares kept for it, MUST belong to the group open at the call, matched by position with the group's previous run. A matched closure with the same code and equal captures (pointers by address, `Copy` values and strings by `==`, shares by allocation), or a matched `Copy` or string temporary equal by `==`, MUST stay kept and the new value be dropped. A replaced or unmatched value MUST be released at the end of the pass; a kept value MUST NOT move while kept.

#### Scenario: A removed branch releases what it was given
- **WHEN** `struct Note(val text: String)`, `operator mut fun Note.drop() { println("drop ${text}") }`, `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(show: &MutableState<Bool>) { if (show.value) { val n = Note("a" + "b"); Plus(onClick = { println(n.text) }) } }` are declared and `fun main() { val show = mutableStateOf(true); val c = composition { Screen(show) }; show.value = false; println(c.recompose()); println("after") }` runs with `--check-allocations`
- **THEN** stdout is `plus`, `drop ab`, `true` and `after`, one per line, and the exit status is 0: the closure, which owns the note, is released at the end of the pass that removed its branch

#### Scenario: A scope restarted alone calls a callback its skipped parent made
- **WHEN** `compose fun Show(t: &MutableState<Int>, onShow: &() -> Unit) { println("show ${t.value}"); onShow() }` and `compose fun Pair(n: Int, t: &MutableState<Int>) { println("pair"); Show(t) { println("callback $n") } }` are declared and `fun main() { val t = mutableStateOf(0); val c = composition { Pair(1, t) }; t.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `pair`, `show 0`, `callback 1`, `show 1`, `callback 1` and `true`, one per line, and the exit status is 0: `Show` restarts alone and calls the closure `Pair`'s group still keeps

### Requirement: Every Restartable Composable Can Skip
A composable returning `Unit` with only keepable parameters MUST be skippable. It MUST keep its arguments in its group's slots (`Copy` values by copy, strings by reference, references by address) and skip its body when each is the same as the kept one (by `==`, by address, or by its caller's bits) and its scope is valid, cloning no contents and comparing none but the text of two distinct strings.

#### Scenario: Equal arguments skip the body
- **WHEN** `compose fun Badge(n: Int) { println("badge") }`, `fun screen(): compose () -> Unit = { Badge(1) }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run
- **THEN** `badge` is printed only on the first composition

#### Scenario: Changed arguments run the body
- **WHEN** `compose fun Badge(n: Int) { println("badge $n") }`, `fun screen(n: Int): compose () -> Unit = { Badge(n) }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(1)); c.setContent(screen(2)) }` run
- **THEN** stdout is `badge 1` and `badge 2`

#### Scenario: Handler capturing a Copy value is stable
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }`, `fun screen(id: Int): compose () -> Unit = { Plus(onClick = { println(id) }) }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(1)); c.setContent(screen(2)) }` run
- **THEN** `plus` is printed twice: the second pass builds a closure equal to the kept one, which keeps its address, and the third one with another capture

#### Scenario: Handler capturing a state handle is stable
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(count: &MutableState<Int>, tick: &State<Int>) { println("screen ${tick.value}"); Plus(onClick = { count.value += 1 }) }` are declared and `fun main() { val count = mutableStateOf(0); val tick = mutableStateOf(0); val c = composition { Screen(count, tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`: the closure rebuilt with a pointer to the same `count` equals the kept one, so `Plus` skips

#### Scenario: A handler owning a String is never kept
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }`, `fun screen(): compose () -> Unit = { val s = "a" + "b"; Plus(onClick = { println(s) }) }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run with `--check-allocations`
- **THEN** `plus` is printed once, and the exit status is 0: the second pass builds a closure whose captured string equals the kept one's, so the closures are equal and `Plus` is skipped

#### Scenario: String parameters are always changed
- **WHEN** `compose fun Title(s: String) { println("title") }`, `fun screen(): compose () -> Unit = { Title("a") }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run
- **THEN** `title` is printed once: a `String` parameter is kept and the second pass gives an equal string

#### Scenario: A handler copying a field of a borrowed parameter is stable
- **WHEN** `struct Item { val id: Int, val title: String }`, `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun ItemRow(item: &Item, tick: &State<Int>) { println("row ${tick.value}"); Plus(onClick = { println(item.id) }) }` are declared and `fun main() { val item = Item(1, "a" + "b"); val tick = mutableStateOf(0); val c = composition { ItemRow(item, tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `row 0`, `plus`, `row 1` and `true`, and the exit status is 0: the closure holds only a copy of `item.id`, so the rebuilt closure equals the kept one and `Plus` skips

#### Scenario: A borrowed state is compared by identity
- **WHEN** `compose fun Label(s: &State<Int>) { println("label ${s.value}") }` and `compose fun Screen(a: &State<Int>, b: &State<Int>, pick: &State<Int>) { println("screen ${pick.value}"); Label(if (pick.value > 1) b else a) }` are declared and `fun main() { val a = mutableStateOf(1); val b = mutableStateOf(2); val pick = mutableStateOf(0); val c = composition { Screen(a, b, pick) }; pick.value = 1; println(c.recompose()); pick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label 1`, `screen 1`, `true`, `screen 2`, `label 2` and `true`, one per line: `Label` skips while it is given the same state, and runs when it is given another

#### Scenario: A list's rows skip until the list changes
- **WHEN** `compose fun Row(s: &String) { println("row $s") }` and `compose fun Rows(items: &SnapshotStateList<Rc<String>>, tick: &State<Int>) { println("rows ${tick.value}"); for (s in items) { Row(s) } }` are declared and `fun main() { val items = mutableStateListOf(Rc("a"), Rc("b")); val tick = mutableStateOf(0); val c = composition { Rows(items, tick) }; tick.value = 1; println(c.recompose()); items.add(Rc("c")); println(c.recompose()); tick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `rows 0`, `row a`, `row b`, `rows 1`, `true`, `rows 1`, `row c`, `true`, `rows 2` and `true`, one per line, and the exit status is 0: each row keeps a share of its item and skips while it is given the same one, so the append runs only the new row
