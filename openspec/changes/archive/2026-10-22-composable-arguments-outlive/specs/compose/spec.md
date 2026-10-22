## ADDED Requirements

### Requirement: Kept Arguments Are Compared by Address
A skippable composable MUST keep each reference argument as its address, with no version, and each `Copy` argument by value, and a call MUST skip when each argument is the same as the kept one: equal by `==` for a `Copy` value, equal by address for a reference unless the caller says it is different, which it MUST say for a temporary or owned local it moved into the composition and did not keep.

#### Scenario: A forwarded callback skips
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(tick: &MutableState<Int>, onClick: &() -> Unit) { println("screen ${tick.value}"); Plus(onClick) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) { println("x") } }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, and the exit status is 0

#### Scenario: A lambda rebuilt with equal captures skips its callee
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(tick: &MutableState<Int>) { println("screen ${tick.value}"); val n = tick.value / 10; Plus(onClick = { println(n) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()); tick.value = 10; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1`, `true`, `screen 10`, `plus` and `true`, one per line, and the exit status is 0: the equal closure keeps its kept place, and the one with another capture replaces it

#### Scenario: A moved temporary always reruns its callee
- **WHEN** `compose fun Label(s: &String) { println("label $s") }` and `compose fun Screen(tick: &MutableState<Int>) { println("screen ${tick.value}"); Label("a" + "b") }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label ab`, `screen 1`, `label ab` and `true`, one per line, and the exit status is 0

### Requirement: The Group of a Call Keeps What the Call Is Given
What a call moves into the composition, and the shares kept for it, MUST belong to the group open at the call, matched by position with the group's previous run. A matched closure with the same code and equal captures (pointers by address, `Copy` values by `==`, shares by allocation), or a matched `Copy` temporary equal by `==`, MUST stay kept and the new value be dropped. A replaced or unmatched value MUST be released at the end of the pass; a kept value MUST NOT move while kept.

#### Scenario: A removed branch releases what it was given
- **WHEN** `struct Note(val text: String)`, `operator mut fun Note.drop() { println("drop ${text}") }`, `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(show: &MutableState<Bool>) { if (show.value) { val n = Note("a" + "b"); Plus(onClick = { println(n.text) }) } }` are declared and `fun main() { val show = mutableStateOf(true); val c = composition { Screen(show) }; show.value = false; println(c.recompose()); println("after") }` runs with `--check-allocations`
- **THEN** stdout is `plus`, `drop ab`, `true` and `after`, one per line, and the exit status is 0: the closure, which owns the note, is released at the end of the pass that removed its branch

#### Scenario: A scope restarted alone calls a callback its skipped parent made
- **WHEN** `compose fun Show(t: &MutableState<Int>, onShow: &() -> Unit) { println("show ${t.value}"); onShow() }` and `compose fun Pair(n: Int, t: &MutableState<Int>) { println("pair"); Show(t) { println("callback $n") } }` are declared and `fun main() { val t = mutableStateOf(0); val c = composition { Pair(1, t) }; t.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `pair`, `show 0`, `callback 1`, `show 1`, `callback 1` and `true`, one per line, and the exit status is 0: `Show` restarts alone and calls the closure `Pair`'s group still keeps

### Requirement: A Remembered Value Computed Again Has New Storage
A remembered value computed again, because its keys changed or because a reload reset it, MUST be put in new storage, and the old value MUST be released at the end of the pass, so that every reference to it differs by address from the new one.

#### Scenario: A remembered value replaced by its key is passed again by its parent
- **WHEN** `struct Pick { val id: Int }`, `compose fun Show(p: &Pick) { println("show ${p.id}") }` and `compose fun Screen(k: &MutableState<Int>) { val key = k.value; val p = remember(key) { Pick(key) }; println("screen"); Show(p) }` are declared and `fun main() { val k = mutableStateOf(1); val c = composition { Screen(k) }; k.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `show 1`, `screen`, `show 2` and `true`, one per line, and the exit status is 0

#### Scenario: A remembered value reset by a reload is passed again by its parent
- **WHEN** a watch session runs, headless under `--check-allocations`, `struct Pick { val id: Int }`, `compose fun Show(p: &Pick) { println("show ${p.id}") }`, `compose fun Screen() { val p = remember { Pick(1) }; println("screen"); Show(p) }` and `fun main() { runApp(width = 100, height = 100) { Screen() } }`, and its event script replaces the file by one where `Pick` also has `val name: String` and the calculation is `Pick(2, "b")`, then dumps
- **THEN** stdout is `screen`, `show 1`, `screen`, `show 2` and the dump, and the exit status is 0: the reset value is in new storage, `Show` is given its new address and runs again in the same pass, and the old value is freed at the end of that pass

### Requirement: A Scope Restarted Alone Finds Its Arguments Alive
A restart scope recomposed alone MUST be called with the arguments it kept, and each kept reference MUST point at a live value of its type: a change that releases or moves what it points at MUST happen in a pass that runs or removes an enclosing scope first, which passes the composable new arguments or removes it, and releases the old value only at the end of that pass.

#### Scenario: A composable restarts alone from a durable argument
- **WHEN** `compose fun Show(s: &String, n: &MutableState<Int>) { println("show $s ${n.value}") }` and `compose fun Screen(n: &MutableState<Int>) { val s = remember { "a" + "b" }; println("screen"); Show(s, n) }` are declared and `fun main() { val n = mutableStateOf(0); val c = composition { Screen(n) }; n.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `show ab 0`, `show ab 1` and `true`, one per line, and the exit status is 0

#### Scenario: A shared item kept while its list changes
- **WHEN** `compose fun Show(s: &String, n: &MutableState<Int>) { println("show $s ${n.value}") }` and `compose fun Screen(items: &MutableState<List<Rc<String>>>, n: &MutableState<Int>) { println("screen ${items.value.size}"); if (items.value.size > 0) { Show(items.value[0], n) } }` are declared and `fun main() { val items = mutableStateOf(listOf(Rc("a" + "b"))); val n = mutableStateOf(0); val c = composition { Screen(items, n) }; items.value.add(Rc("c" + "d")); n.value = 1; println(c.recompose()); items.value.removeAt(0); n.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 1`, `show ab 0`, `screen 2`, `show ab 1`, `true`, `screen 1`, `show cd 2` and `true`, one per line, and the exit status is 0: `Show` keeps a share of its item whatever the list becomes, and its parent runs first and passes it another share

#### Scenario: A borrow of a removed remembered value is never restarted
- **WHEN** `compose fun Show(s: &String, n: &MutableState<Int>) { println("show $s ${n.value}") }` and `compose fun Screen(on: &MutableState<Bool>, n: &MutableState<Int>) { println("screen"); if (on.value) { val s = remember { "a" + "b" }; Show(s, n) } }` are declared and `fun main() { val on = mutableStateOf(true); val n = mutableStateOf(0); val c = composition { Screen(on, n) }; on.value = false; n.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `show ab 0`, `screen` and `true`, one per line, and the exit status is 0

### Requirement: Compositions Own the Content They Are Given
Content given to `composition`, `setContent` or `runApp` MUST be moved into that composition and belong to it until it is disposed or its content is replaced, after the pass that replaces it. Content is a function value like any other: giving one value to two compositions MUST be a use after move (`E5001`).

#### Scenario: Content outlives the call that made it
- **WHEN** `fun show(): Composition = composition { println("shown") }` is declared and `fun main() { val c = show(); c.setContent { println("next") }; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `shown`, `next` and `false`, one per line, and the exit status is 0

#### Scenario: One content given to two compositions
- **WHEN** `fun two(content: compose () -> Unit) { val a = composition(content); val b = composition(content) }` is checked
- **THEN** the borrow checker emits `E5001` at the second `content`

### Requirement: Kept Values Cost Constant Work
Keeping, comparing and releasing a kept temporary, closure or share MUST take time proportional to its captures or constant time, and calling a kept closure through its reference MUST be one indirect call. Once its buffers have grown, a pass whose groups rebuild closures equal to their previous run's MUST allocate and free nothing for them.

#### Scenario: Rebuilding equal closures allocates nothing
- **WHEN** `crates/prism-compose/tests/allocations.rs` composes 1,000 restart groups that each keep a closure whose environment holds two `Copy` words, then runs 100 passes that recompose the root, every closure rebuilt equal
- **THEN** the counting allocator of the test records no allocation and no free during the last 98 passes

## MODIFIED Requirements

### Requirement: Parameters That Can Be Kept
A parameter, receiver and context ones included, MUST be keepable when its type is `Copy` without borrows by declared markers (a type parameter only if bounded by `Copy`), or a shared reference `&T` to any type, a function type included, each also nullable. A by-value parameter of any other type (a `String`, an owned function value, composable content) and a `&mut` reference MUST NOT be keepable.

#### Scenario: Which composables are skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring `struct Point : Copy { val x: Int }` and the composables `A(n: Int, p: Point)`, `B(s: String)`, `C(r: &Int)`, `D(content: compose () -> Unit)`, `<T> E(x: T)`, `<T : Copy> F(x: T)`, `G(onClick: escaping () -> Unit)`, `H(): Int`, `I(s: &State<Int>, m: &MutableState<String>)`, `J(onClick: &() -> Unit)`, `K(s: MutableState<Int>)`, `L(s: (&String)?, p: &Point)` and `M(r: &mut Int)`
- **THEN** the headers of `A`, `C`, `F`, `I`, `J` and `L` are marked `skippable`, and those of the others are not

#### Scenario: A handler owning a String kept by its handle
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(tick: &State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1`, `plus` and `true`, one per line, and the exit status is 0: the rebuilt closure owns the moved `String`, so it is never equal to the kept one and replaces it, and `Plus` keeps the new address

#### Scenario: A plain function parameter makes a composable skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring the composables `N(f: &() -> Int)`, `O(f: (&() -> Int)?)`, `P(f: compose () -> Int)`, `Q(n: Int, f: &(Int) -> Bool)` and `R(f: () -> Int)`
- **THEN** the headers of `N`, `O` and `Q` are marked `skippable`, since a function reference is kept by its address, and those of `P` and `R`, whose function values are owned by the call, are not

### Requirement: Every Restartable Composable Can Skip
A composable returning `Unit` with only keepable parameters MUST be skippable. It MUST keep its arguments in its group's slots (`Copy` values by copy, references by address) and skip its body when each is the same as the kept one (by `==`, by address, or by its caller's bits) and its scope is valid, cloning and comparing no contents.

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
- **THEN** `plus` is printed twice, and the exit status is 0

#### Scenario: String parameters are always changed
- **WHEN** `compose fun Title(s: String) { println("title") }`, `fun screen(): compose () -> Unit = { Title("a") }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run
- **THEN** `title` is printed twice

#### Scenario: A handler copying a field of a borrowed parameter is stable
- **WHEN** `struct Item { val id: Int, val title: String }`, `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun ItemRow(item: &Item, tick: &State<Int>) { println("row ${tick.value}"); Plus(onClick = { println(item.id) }) }` are declared and `fun main() { val item = Item(1, "a" + "b"); val tick = mutableStateOf(0); val c = composition { ItemRow(item, tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `row 0`, `plus`, `row 1` and `true`, and the exit status is 0: the closure holds only a copy of `item.id`, so the rebuilt closure equals the kept one and `Plus` skips

#### Scenario: A borrowed state is compared by identity
- **WHEN** `compose fun Label(s: &State<Int>) { println("label ${s.value}") }` and `compose fun Screen(a: &State<Int>, b: &State<Int>, pick: &State<Int>) { println("screen ${pick.value}"); Label(if (pick.value > 1) b else a) }` are declared and `fun main() { val a = mutableStateOf(1); val b = mutableStateOf(2); val pick = mutableStateOf(0); val c = composition { Screen(a, b, pick) }; pick.value = 1; println(c.recompose()); pick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label 1`, `screen 1`, `true`, `screen 2`, `label 2` and `true`, one per line: `Label` skips while it is given the same state, and runs when it is given another

#### Scenario: A list's rows skip until the list changes
- **WHEN** `compose fun Row(s: &String) { println("row $s") }` and `compose fun Rows(items: &State<List<Rc<String>>>, tick: &State<Int>) { println("rows ${tick.value}"); for (s in items.value) { Row(s) } }` are declared and `fun main() { val items = mutableStateOf(listOf(Rc("a"), Rc("b"))); val tick = mutableStateOf(0); val c = composition { Rows(items, tick) }; tick.value = 1; println(c.recompose()); items.value.add(Rc("c")); println(c.recompose()); tick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `rows 0`, `row a`, `row b`, `rows 1`, `true`, `rows 1`, `row c`, `true`, `rows 2` and `true`, one per line, and the exit status is 0: each row keeps a share of its item and skips while it is given the same one, so the append runs only the new row

### Requirement: Release Order at the End of a Pass
At the end of a pass, the runtime MUST release what the pass removed, forgot or replaced, in the order it was removed, forgotten or replaced. A removed group's subtree MUST be released children before parents, the last child first. Within a group, its node MUST be released first, then the handler registrations the group owns, then its restart function, then its slots and the values it keeps for its calls together, last to first.

#### Scenario: Release order of a removed subtree
- **WHEN** a Rust test removes a restart group holding two slots, then a closure it keeps and registers, and a restart function, whose child is a node group holding one slot, then a closure it keeps and registers, and a node, all with recording drop entries
- **THEN** they are released in the order: the child's node, the child's kept closure (its registration, which owns nothing, before it), the child's slot, the group's restart function, its kept closure, its second slot, then its first slot

### Requirement: Side Effects Run After Their Pass
`SideEffect(effect)`, whose `effect` is a function reference (`&() -> Unit`), MUST be a composable that queues `effect` each time a pass runs the call. After the pass ends and has released what it removed, the queued effects MUST run in the order they were queued, outside composition and as handlers of the composition, and the queue MUST then keep nothing; a closure given as an effect is kept by the group open at the call, as any closure given to a composable. An effect's writes MUST be recomposed by the next pass.

#### Scenario: Side effects run after composition
- **WHEN** `compose fun Log(n: Int) { println("compose $n"); SideEffect { println("effect $n") } }` and `fun main() { val c = composition { Log(1); Log(2) }; println("after") }` run with `--check-allocations`
- **THEN** stdout is `compose 1`, `compose 2`, `effect 1`, `effect 2` and `after`, one per line, and the exit status is 0

#### Scenario: A side effect may write state
- **WHEN** `compose fun Mark(seen: &MutableState<Int>, n: &State<Int>) { println("mark ${n.value}"); SideEffect { seen.value = 1 } }` is declared and `fun main() { val seen = mutableStateOf(0); val n = mutableStateOf(0); val c = composition { Mark(seen, n) }; println(seen.value); println(c.recompose()) }` runs
- **THEN** stdout is `mark 0`, `1` and `false`: `Mark` does not read `seen`, so the write invalidates nothing

### Requirement: Disposing a Composition Releases Everything
Disposing a composition MUST remove every group it holds and release them, with the values they keep and the handler registrations they own, as the end of a pass does. It MUST then release its root content, a function value it owns, and its applier, and make its handle stale.

#### Scenario: Disposing a composition frees what it holds
- **WHEN** `fun Greeting(k: Int, name: String) { startRestartGroup(k, 3); println("hello " + name); endRestartGroup(k) { c -> Greeting(c, name.clone()) } }` is declared (a closure never gives away what it captures, so the restart function clones the name it owns), and `fun main() { val c = startComposition { k -> Greeting(k, "a" + "b") }; disposeComposition(c) }` runs with `--check-allocations` and `import /prism/composer`
- **THEN** stdout is `hello ab`, and the program exits with status 0: the restart function and the string it owns are freed

#### Scenario: Disposing a composition frees the handlers of its groups
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { }` is declared and `fun main() { val c = composition { val label = "a" + "b"; Plus(onClick = { println(label) }) } }` runs with `--check-allocations`
- **THEN** stdout is empty, and the exit status is 0: dropping `c` released the closure, whose environment owns the string, which the content's group kept, and the content, which `c` owned

### Requirement: Composition Functions Reached Through Function Values
A `@DrivesComposition` function called during a pass through a function value, which the type checker does not follow, MUST end the program with the misuse `composition operation during a pass`; `runApp` MUST do so before it opens any window.

#### Scenario: A composition function called through a function value
- **WHEN** `compose fun Screen(start: (compose () -> Unit) -> Composition) { println("screen"); val d = start { } }` and `fun main() { val c = composition { Screen(composition) } }` run, or `runApp` is given likewise to a composable that calls it, headless
- **THEN** stdout is `screen`, and the program ends with `panic: composition misuse: composition operation during a pass` and status 101

### Requirement: The Compose Runtime Module
The bundled module `/prism/compose/runtime` MUST declare `Composition`, `composition`, `setContent`, `recompose` and `dump`, `remember`, `key`, `currentComposer`, `RecomposeScope`, `currentRecomposeScope` and `invalidate`, and the state declarations `State`, `MutableState`, `mutableStateOf`, `value` and `update`, and `SideEffect`. A file MUST use them only after importing the module, and a file that does not import it MAY declare any of those names as its own.

#### Scenario: Compose primitives are imported
- **WHEN** a file declaring `import /prism/compose/runtime` declares `compose fun Counter() { val id = remember { 7 }; val s = currentRecomposeScope() }` and `fun main() { val c = composition { Counter() } }`, and the same declarations are checked without the import
- **THEN** the first typechecks, `remember` and `currentRecomposeScope` resolve to `/prism/compose/runtime`, and `prism run` exits with status 0; the second is rejected with `E4001` for `remember`, `currentRecomposeScope` and `composition`, each with help naming `import /prism/compose/runtime`

#### Scenario: A file's own `key`
- **WHEN** a file declares `fun key(n: Int): Int = n` and `fun f(): Int = key(3)`
- **THEN** it typechecks, and the call resolves to the file's own `key`

#### Scenario: A file's own mutableStateOf
- **WHEN** a file declares `fun mutableStateOf(n: Int): Int = n + 1` and `fun main() { println(mutableStateOf(1)) }`
- **THEN** it runs and prints `2`: the call resolves to the file's own `mutableStateOf`

### Requirement: Kept Values Are Released With Their Group
The kept arguments of a skippable composable, the values its group keeps for its calls and the values of `remember` MUST be released with the slot that holds them: when their group is removed, when a changed key forgets them, or when the composition is disposed, after the pass ends.

#### Scenario: A removed branch releases its kept handler
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { }`, `fun screen(show: Bool): compose () -> Unit = { if (show) { val a = 1; val b = 2; Plus(onClick = { println(a + b) }) } }` and `fun main() { val c = composition(screen(true)); c.setContent(screen(false)); print(c.dump()) }` run with `--check-allocations`
- **THEN** the dump shows the content lambda's group with no group below it, and the program exits with status 0

### Requirement: Callers Say What They Know of Each Argument
A call of a composable MUST tell the callee, for each argument, that it is static (a constant, a value read from a top-level `val`, or a borrow of one or of its `val` fields), that it forwards a parameter of the caller with what the caller knows of it (static, the same or different, as the caller was told or found by comparing), a borrow of a borrowed parameter's whole referent included, that it is different (a temporary or owned local moved into the composition and not kept), or that it is uncertain. A callee MUST trust static and same arguments without comparing them.

#### Scenario: A forwarded unchanged parameter is not compared again
- **WHEN** `compose fun Inner(n: Int) { println("inner") }`, `compose fun Outer(n: Int, s: String) { Inner(n) }`, `fun screen(s: String): compose () -> Unit = { Outer(5, s.clone()) }` and `fun main() { val c = composition(screen("a")); c.setContent(screen("b")) }` run
- **THEN** stdout is `inner` once: `Outer` runs again for its changed `String`, and passes `n` to `Inner` as static

#### Scenario: An element of a top-level list chosen by an index is compared
- **WHEN** `val Items: List<String> = listOf("a", "b")`, `compose fun Show(s: &String) { println("show $s") }`, `compose fun Pick(i: Int) { println("pick $i"); Show(Items[i]) }` and `compose fun Screen(i: &State<Int>) { Pick(i.value) }` are declared and `fun main() { val i = mutableStateOf(0); val c = composition { Screen(i) }; i.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `pick 0`, `show a`, `pick 1`, `show b` and `true`, one per line, and the exit status is 0: a borrow of a top-level value is static only when it names the value or a field of it, since an index may change between passes

## REMOVED Requirements

### Requirement: A Borrowed Argument's Identity Is Its Address and Its Source's Version
**Reason**: Versions are removed (user direction 2026-10-21: "Skipping compares references by address"). Every reference argument outlives its callee and points at data that only a state write or a pass that reruns its parent changes, so the address alone identifies it.
**Migration**: See "Kept Arguments Are Compared by Address". The scenarios "A remembered value keeps its identity", "A top-level value keeps its identity" and "A part of a borrowed parameter keeps its identity" hold by address; "A composable lambda forwards its parameter's identity" and "A borrow captured by a key lambda keeps its identity" pass an element of a state's list, which is `E4037` unless the list holds shares (references, "Arguments Reached Through an Rc Keep a Share").

### Requirement: Every Write Gives a State a New Version
**Reason**: Versions are removed; a state's write invalidates its readers, and kept arguments never borrow a state's value (it is not durable).
**Migration**: None for programs.

### Requirement: A Call Whose Borrow Has No Identity Runs in a Replaceable Group
**Reason**: Every reference argument is durable, shared or moved into the composition, so every argument has an address the callee may keep; a borrow of a local is moved (references, "Temporaries and Owned Locals Are Moved Into the Composition"), and a call given one is a restart scope that reruns when its caller runs.
**Migration**: See "Kept Arguments Are Compared by Address", scenario "A moved temporary always reruns its callee".

### Requirement: A Scope Restarted Alone Reads Its Kept Borrows
**Reason**: Replaced by "A Scope Restarted Alone Finds Its Arguments Alive", without versions; its scenarios that borrowed a state's list now share their items.
**Migration**: "A remembered value replaced by its key is passed again by its parent" moves to "A Remembered Value Computed Again Has New Storage"; "A borrow of a removed remembered value is never restarted" keeps its name; the three scenarios over a state's list become "A shared item kept while its list changes".

### Requirement: Explicit Weak References
**Reason**: Weak references are removed (user direction 2026-10-21); a value that must outlive its owner for a handler is shared with `Rc`.
**Migration**: `val ref = count.weak(); { ref.get()?.update { it + 1 } }` becomes a share: `val count = Rc(mutableStateOf(0))` and `{ count.value += 1 }`, which takes a share automatically (`shared-references`).

### Requirement: Stale Handles End the Program
**Reason**: Only weak handles could name a freed state cell; with them removed, no program code names a cell its owner dropped.
**Migration**: None.

### Requirement: Dropping a State Retires It
**Reason**: Its observable effects were through weak references: with them removed, no reader of a state outlives the state (its readers are scopes of the group that owns it, or borrow it through a composition the borrow checker keeps alive). Dropping a state still releases its cell; `library-state` restates what dropping a state does.
**Migration**: None for programs without weak references.

### Requirement: Handlers Belong to the Group That Made Them
**Reason**: Callbacks are function references; the closures given to composables are kept by the group open at the call (see "The Group of a Call Keeps What the Call Is Given"), and registrations are made only by composables.
**Migration**: "A removed branch releases its handler" becomes "A removed branch releases what it was given"; "A scope restarted alone calls a handler its skipped parent made" becomes "A scope restarted alone calls a callback its skipped parent made"; "A remember calculated again releases its last calculation's handlers" has no equivalent, since a `remember` calculation registers nothing.

### Requirement: An Equal Handler Keeps Its Handle
**Reason**: Replaced by the matching of kept closures in "The Group of a Call Keeps What the Call Is Given".
**Migration**: Both scenarios become "A lambda rebuilt with equal captures skips its callee".

### Requirement: Handlers Made Outside a Pass End With Their Temporary
**Reason**: Nothing registers outside a pass: plain functions cannot keep a function reference, and compositions own their content by value.
**Migration**: None.

### Requirement: Compositions Own Their Content
**Reason**: Replaced by "Compositions Own the Content They Are Given": content is an owned function value moved into the composition, so the misuse `content kept by another composition` becomes a use after move.
**Migration**: "Content outlives the call that made it" keeps its name; "One content given to two compositions" is now `E5001`.

### Requirement: Calling a Handler
**Reason**: Calling a function reference is an ordinary call through the reference, in any context, with no table lookup and no stale handle.
**Migration**: A callback called during composition follows the pass's rules as any code does (compose, "State Writes During a Pass End the Program").

### Requirement: Handler Operations Take Constant Time
**Reason**: Replaced by "Kept Values Cost Constant Work".
**Migration**: "Rebuilding equal handlers allocates nothing" becomes "Rebuilding equal closures allocates nothing".

### Requirement: Lambdas Given to Plain Parameters Are Kept by Their Identity
**Reason**: `comparable-borrowing-lambdas` is replaced (user direction 2026-10-21: "a lambda literal is a temporary stored by the composition"): a provider lambda is given to a function-reference parameter (`left: &() -> Int`), kept by the caller's group and compared there, and the callee keeps its address. A plain by-value function parameter is owned by the call and not kept.
**Migration**: Declare provider parameters as references (`LeftCount(left: &() -> Int)`).

### Requirement: A Lambda Without Identity Runs in a Replaceable Group
**Reason**: Every closure given to a composable is kept by the composition, so it has an address.
**Migration**: None.

### Requirement: A Scope Restarted Alone Calls Its Kept Lambda
**Reason**: A restart calls the closure the caller's group keeps, through the kept reference (see "The Group of a Call Keeps What the Call Is Given").
**Migration**: None.

### Requirement: Keeping a Lambda Allocates Nothing in Steady State
**Reason**: Replaced by "Kept Values Cost Constant Work".
**Migration**: None.

### Requirement: A Reload Gives Kept Lambdas Again
**Reason**: A kept closure keeps its descriptor across a reload, and its code slot is repointed, so a restart after a reload runs the new code with no rule of its own.
**Migration**: None.

## MODIFIED Requirements

### Requirement: The Runtime Runs Program Code Only Through Function Values
The runtime MUST run program code only by calling function values through their descriptors' slots, and by calling the drop and equality entries that slot types and descriptors name. It MUST NOT keep a code address of its own, so a function value it holds always runs the code its slot holds when it is called.

#### Scenario: A restart function reaches its closure's current code
- **WHEN** a Rust test keeps a restart function whose descriptor names a slot, points that slot at other code between two passes, and invalidates the scope
- **THEN** the second pass runs the other code

### Requirement: A Cell Released While Borrowed Is Freed When the Borrow Ends
A retired state whose cell a flag or `update` holds when its free is due MUST be freed, its value dropped, when the last of them ends; for `update`, the result of `transform` MUST then be dropped instead of stored.

#### Scenario: Releasing a cell during an edit
- **WHEN** a Rust test retires a cell while a shared flag holds it, runs the pass at whose end the cell is due, and then ends the flag
- **THEN** the cell's value is dropped once, when the flag ends, and a later use of its handle is the error `stale state handle`

### Requirement: State Rules Cost Linear Compile Time
Checking and lowering state accesses MUST cost constant work per access: a member lookup, a marker lookup and a test of the composable context in the type checker, and a constant number of calls in MIR, with no analysis across bodies or files.

#### Scenario: State accesses scale linearly
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` runs the `state-accesses` and `guarded-state-accesses` shapes at their three sizes
- **THEN** the time of each grows roughly linearly with its size

### Requirement: Owned State Operations Take Constant Time
Retiring a state and taking and ending a flag MUST take amortized constant time in the number of cells and the size of the composition, and a pass MUST free the retired cells due at its end in time proportional to their number.

#### Scenario: Retiring many states
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-compose --test runtime_timing -- --ignored --nocapture` retires 1,000, 10,000 and 100,000 cells between two passes of a composition
- **THEN** the time to retire them and to free them at the end of the next pass grows roughly linearly with their number

## REMOVED Requirements

### Requirement: A Part Reached Through a Var Field Has No Identity
**Reason**: Identities and replaceable groups are removed; a part reached through a `var` field is not durable, so passing it to a composable by reference is `E4037` (references, "Arguments That Do Not Outlive a Composable Are Rejected").
**Migration**: Pass a copy or a clone (`Show(h.title.clone())`), a temporary moved into the composition, which always reruns its callee; the scenario becomes "A var field and a field of a local rejected".

## MODIFIED Requirements

### Requirement: Composables With Explicit Groups
A composable annotated `@ExplicitGroupsComposable` MUST start no group of its own, keep no parameter, never skip and be no restart scope: its body runs in its caller's group, at the call's position. Outside closures, its body MUST make no composable call inside a branch, a loop, the right operand of `&&` or `||`, the fallback of `?:`, a safe call or a `when` with composable tests, or after a `return` taken in one of those, and MUST NOT call `remember` or `key` (`E4029`).

#### Scenario: A side effect adds no group
- **WHEN** `compose fun Log(n: Int) { SideEffect { println("effect $n") } }` and `fun main() { val c = composition { Log(1) }; print(c.dump()) }` run with `--check-allocations`
- **THEN** stdout is `effect 1`, then the dump, in which `Log`'s `restart` group holds one `slot Int`, the slot `() -> Unit` of the effect closure it keeps for the call (`composable-arguments-outlive`), and no group

#### Scenario: A side effect never skips
- **WHEN** `compose fun Log(n: Int, tick: Int) { println("log $tick"); SideEffect { println("effect $n") } }`, `fun screen(t: Int): compose () -> Unit = { Log(1, t) }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(2)) }` run with `--check-allocations`
- **THEN** stdout is `log 1`, `effect 1`, `log 2` and `effect 1`: on the second pass the effect, which captures only an equal `Int`, is queued again, since `SideEffect` never skips

#### Scenario: Grouped code in a body with explicit groups rejected
- **WHEN** a library test module declares `compose fun Leaf() {}`, `@ExplicitGroupsComposable compose fun A(on: Bool) { if (on) { Leaf() } }` and `@ExplicitGroupsComposable compose fun B() { val n = remember { 1 } }`, or `@ExplicitGroupsComposable compose fun C(on: Bool) { if (on) { return }; Leaf() }`
- **THEN** the type checker emits `E4029` at the call of `Leaf` in `A`, at `remember` in `B` and at the call of `Leaf` in `C`, saying that a composable with explicit groups composes only outside branches and loops, and remembers nothing
