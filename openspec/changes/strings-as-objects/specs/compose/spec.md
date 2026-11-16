# Spec Delta: compose

## MODIFIED Requirements

### Requirement: A Composable Body Runs in One Group
Each call of a composable MUST run its body in one group of the current composition: a restart group when the composable is skippable ("Every Restartable Composable Can Skip"), and a replaceable group otherwise. A call MUST NOT add a group of its own, so calls of one composable among the same siblings match their groups in order.

#### Scenario: Calls of one composable match in order
- **WHEN** `compose fun Leaf() { }`, `compose fun Tree(s: String) { Leaf(); Leaf() }` and `fun main() { val c = composition { Tree("a") }; print(c.dump()) }` run
- **THEN** the dump shows, below the content lambda's group, a `restart` group for `Tree`, which is skippable, holding the slot `slot String` of its kept argument and two `restart` groups with the same key

### Requirement: A Scope Whose Composable's Signature Changed Recomposes From Its Parent
When a reload changes the parameter types of a skippable composable, the restart scopes of its old code MUST not be restarted by their old restart functions. Each MUST be recomposed by the nearest enclosing scope whose restart function is current, and its own kept arguments and remembered values MUST be reset, while its child groups keep their state. A retired scope whose group is started during the pass in which the reload was applied MUST be reset when it starts.

#### Scenario: A composable whose parameters changed restarts with the new code
- **WHEN** a headless app run under `--watch` shows `Label(c)`, where `compose fun Label(count: &State<Int>) { Text("n = ${count.value}") }` reads the state itself, the script clicks `+` three times, edits `Label` to `compose fun Label(count: &State<Int>, times: Int)` showing `count.value * times` and the call to `Label(c, 10)`, dumps, clicks `+` and dumps again
- **THEN** the first dump shows `n = 30` and the second `n = 40`: the scope restarted by the click runs the new `Label` with its new arguments

#### Scenario: A scope whose signature changed during a pass is reset
- **WHEN** a plain composition's root reads a state and calls `Wrapper(Name("w"))`, where `struct Name { val text: String }` makes `compose fun Wrapper(s: Name)` a non-skippable composable, which calls `Label(5)`, where `compose fun Label(n: Int)` remembers `1` and `2` and prints them, and the program, run under `--watch` with `after line 4: edit main.prism main.prism.v2`, writes the state and recomposes twice; the edit makes `Label(n: Int, times: Int)` remember `10` and `20` and print `label 2: $n $times $a $b`, and `Wrapper` call `Label(5, 2)`; line 4 is printed by the root during the first recompose
- **THEN** that recompose prints `label 2: 5 2 10 20`: the new `Label` started the old scope's group during the pass in which the reload was applied, reset its slots, and read no slot the old code wrote

### Requirement: Remembering Owned Values in a Composable
`remember(calculation)` MUST be a composable that runs `calculation` the first time its position in its group is composed and keeps the result in a slot. On every later pass it MUST give, without running `calculation`, a copy of the kept value when its type is `Copy`, and otherwise a shared borrow of it. The slot MUST drop the value when it is released. The type MUST hold no borrow, and `calculation` MUST NOT be a composable context.

#### Scenario: Remembered value survives recomposition
- **WHEN** `compose fun C(label: String) { val id = remember { println("computed"); 7 }; println(label + id.toString()) }`, `fun screen(label: String): compose () -> Unit = { C(label) }` and `fun main() { val c = composition(screen("x")); c.setContent(screen("y")); c.setContent(screen("z")) }` run
- **THEN** stdout is `computed`, `x7`, `y7` and `z7`, one per line: each content gives `C` another string, so it runs again, and keeps its remembered value

#### Scenario: Remembering a non-Copy value
- **WHEN** `compose fun Leaf() { }`, `compose fun C(label: String) { val s = remember { println("computed"); "a" + "b" }; Leaf(); println(s.length) }`, `fun screen(label: String): compose () -> Unit = { C(label) }` and `fun main() { val c = composition(screen("x")); c.setContent(screen("y")) }` run with `--check-allocations`
- **THEN** stdout is `computed`, `2` and `2`, one per line, and the exit status is 0: `s` borrows the kept `String`, past the call of `Leaf`, and the slot frees it when the composition is disposed

#### Scenario: Remembering a value that holds a borrow rejected
- **WHEN** `compose fun C(r: &Int) { val s = remember<&Int> { r } }` is checked
- **THEN** the type checker reports a borrow in a type argument (`E4022`); without the type argument, `remember { r }` remembers a copy of the `Int`

#### Scenario: Remembered state survives recomposition
- **WHEN** `compose fun Counter(tick: &State<Int>) { val clicks = remember { println("created"); mutableStateOf(7) }; println("tick ${tick.value} clicks ${clicks.value}") }` is declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Counter(tick) }; tick.value += 1; println(c.recompose()) }` runs
- **THEN** stdout is `created`, `tick 0 clicks 7`, `tick 1 clicks 7` and `true`, one per line

#### Scenario: Forgotten state frees its value
- **WHEN** `compose fun Item(n: Int) { val label = remember(n) { mutableStateOf("item $n") }; println(label.value) }` and `fun screen(n: Int): compose () -> Unit = { Item(n) }` are declared and `fun main() { val c = composition(screen(1)); c.setContent(screen(2)); print(c.dump()) }` runs with `--check-allocations`
- **THEN** stdout starts with `item 1` and `item 2`, the dump shows `Item`'s group ending with the slot `slot MutableState<String>`, and the exit status is 0

#### Scenario: A removed group frees its state
- **WHEN** `compose fun Child() { val s = remember { mutableStateOf("a" + "b") }; println(s.value) }` and `compose fun Parent(show: &State<Bool>) { if (show.value) { Child() } }` are declared and `fun main() { val show = mutableStateOf(true); val c = composition { Parent(show) }; show.value = false; println(c.recompose()); print(c.dump()) }` runs with `--check-allocations`
- **THEN** stdout is `ab`, `true` and a dump with no group for `Child`, and the exit status is 0

### Requirement: Remembering With Keys
`remember(key1, calculation)`, `remember(key1, key2, calculation)` and `remember(key1, key2, key3, calculation)` MUST keep each key in a slot before the value, and MUST run `calculation` again, forgetting the old value, when any key differs from the kept one by `==`. Each key MUST be of a `Copy` type without borrows: `E4021` for a key that is not `Copy`, `E4022` for one holding a borrow.

#### Scenario: A changed key recomputes
- **WHEN** `compose fun K(n: Int, label: String) { val v = remember(n) { println("calc $n"); n * 10 }; println(v) }`, `fun screen(n: Int): compose () -> Unit = { K(n, "x") }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(1)); c.setContent(screen(2)); print(c.dump()) }` run
- **THEN** stdout starts with `calc 1`, `10`, `calc 2` and `20`: the second content gives `K` equal arguments, and it skips; and the dump shows `K`'s restart group holding the slots `slot Int` and `slot String` of its kept arguments, then exactly `slot Int` for the key and `slot Int` for the value

#### Scenario: Keys that cannot be kept rejected
- **WHEN** `compose fun K(s: String, r: (&Int)?) { val a = remember(s) { 1 }; val b = remember(r) { 2 } }` is checked
- **THEN** the type checker reports `E4021` for `s` and `E4022` for `r`

#### Scenario: A borrowed key is copied out
- **WHEN** `compose fun K(r: &Int) { val a = remember(r) { 1 } }` is checked
- **THEN** it typechecks: the key is the `Int` copied out of `r`, as for any argument of a type parameter (references, "Copy-Out From References")

### Requirement: Restart Scopes Recompose Alone
A skippable composable MUST be a restart scope, except in a call that runs it in a replaceable group. When its scope is invalid, a pass MUST recompose it alone, from its kept arguments, without running its callers. A composable that is not skippable, a call run in a replaceable group, and a composable lambda MUST NOT be a restart scope: invalidating the current scope inside one invalidates the nearest restart scope enclosing it.

#### Scenario: Only invalidated scopes recompose
- **WHEN** `compose fun Child(n: Int) { val s = currentRecomposeScope(); val first = remember { if (n == 1) { s.invalidate() }; 0 }; println("child $n") }`, `compose fun Parent() { println("parent"); Child(1); Child(2) }` and `fun main() { val c = composition { Parent() }; println(c.recompose()); println(c.recompose()) }` run
- **THEN** stdout is `parent`, `child 1`, `child 2`, `child 1`, `true` and `false`, one per line

#### Scenario: A composable that is not skippable recomposes its caller
- **WHEN** `struct Title { val text: String }`, `compose fun Label(t: Title) { val s = currentRecomposeScope(); val first = remember { s.invalidate(); 0 }; println(t.text) }`, `compose fun Screen() { println("screen"); Label(Title("a")) }` and `fun main() { val c = composition { Screen() }; println(c.recompose()) }` run
- **THEN** stdout is `screen`, `a`, `screen`, `a` and `true`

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
