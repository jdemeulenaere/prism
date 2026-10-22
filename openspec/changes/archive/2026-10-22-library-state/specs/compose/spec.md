## ADDED Requirements

### Requirement: Writing a State's Value
`s.value = v` on a `MutableState<T>`, reached by value or through any reference, MUST call the library's setter, which moves `v` into the state and drops the old value, for every `T`. A compound assignment `s.value op= e` MUST read the value through the getter, compute `value op e` and write the result through the setter, evaluating `s` once, for `Copy` and non-`Copy` values alike.

#### Scenario: Compound assignment through a handle
- **WHEN** `fun main() { val count = mutableStateOf(1); count.value += 2; count.value *= 5; println(count.value) }` runs
- **THEN** stdout is `15`

#### Scenario: Writing a string drops the old one
- **WHEN** `fun main() { val name = mutableStateOf("a" + "b"); name.value = "c" + "d"; println(name.value) }` runs with `--check-allocations`
- **THEN** stdout is `cd`, and the exit status is 0

#### Scenario: Writing through a shared borrow
- **WHEN** `fun reset(s: &MutableState<Int>) { s.value = 0 }` is declared and `fun main() { val count = mutableStateOf(5); reset(count); println(count.value) }` runs
- **THEN** stdout is `0`

#### Scenario: Compound assignment of a String state
- **WHEN** `fun main() { val s = mutableStateOf("a"); s.value += "x"; println(s.value) }` runs with `--check-allocations`
- **THEN** stdout is `ax`, and the exit status is 0: the getter lends the old value, `+` makes a new one and the setter writes it

#### Scenario: A borrowing closure stored in a state rejected
- **WHEN** `fun f(s: &MutableState<() -> Int>, r: &String) { s.value = { r.length + 1 } }` is checked
- **THEN** the borrow checker emits `E5007` at the closure, labelling the capture of `r`: the setter's parameter is of a type parameter, which holds no borrow

#### Scenario: A handler stored in a state owns its captures
- **WHEN** `fun main() { val n = 2; val s = mutableStateOf({ 0 }); s.value = { n * 3 }; val f = &s.value; println(f()) }` runs with `--check-allocations`
- **THEN** stdout is `6`, and the exit status is 0

### Requirement: A State's Value Is Lent by Its Getter
`s.value` MUST call the library's `@ObservableRead` getter, which lends the value: it MAY be read in place, borrowed, iterated and given to composables; outside a pass its access lasts to the end of the reading statement or its `val` block. Moving the value out MUST be `E4017`.

#### Scenario: Iterating a list state in a composable
- **WHEN** `struct Todo { val title: String }` and `compose fun Todos(todos: &State<List<Todo>>) { println("count ${todos.value.size}"); for (todo in todos.value) { println(todo.title) } }` are declared and `fun main() { val todos = mutableStateOf(listOf(Todo("a"), Todo("b"))); val c = composition { Todos(todos) } }` runs with `--check-allocations`
- **THEN** stdout is `count 2`, `a` and `b`, one per line, and the exit status is 0

#### Scenario: Safe navigation through a nullable state's value
- **WHEN** `fun main() { val name = mutableStateOf<String?>("a" + "b"); println(name.value?.length ?: 0); name.value = null; println(name.value?.length ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `2` and `0`, one per line, and the exit status is 0

#### Scenario: Moving a state's value out rejected
- **WHEN** `fun take(t: String) {}` and `compose fun C(s: &State<String>) { take(s.value) }` are checked
- **THEN** the type checker emits `E4017` at `s.value`, with help suggesting `s.value.clone()`

#### Scenario: A borrowed value keeps its state borrowed
- **WHEN** `fun take(s: MutableState<List<Int>>) {}` is declared and `fun f() { val s = mutableStateOf(listOf(1)); val items = &s.value; take(s); println(items.size) }` is checked
- **THEN** the borrow checker emits `E5005` at `s` in `take(s)`, labelling the borrow and its later use

#### Scenario: A conflicting write while the value is borrowed
- **WHEN** `fun f(a: &MutableState<List<Int>>, b: &MutableState<List<Int>>) { val items = a.value; b.value = listOf(); println(items.size) }` is declared and `fun main() { val s = mutableStateOf(listOf(1)); f(s, s) }` runs
- **THEN** stderr is `panic: field accessed while borrowed` and the location of `b.value = listOf()`, and the exit status is 101

### Requirement: A State's Value Is Not Changed in Place
Changing a state's value in place through `value` (a `mut fun` call or a mutable borrow) MUST be `E4003`, as for any property whose getter lends a borrow, with help suggesting a new value through the setter. A `var` field of the value stays writable through the borrow, as through any reference, without invalidating the readers.

#### Scenario: Changing a list state in place rejected
- **WHEN** `fun add(todos: &MutableState<List<Int>>) { todos.value.add(1) }` is checked
- **THEN** the type checker emits `E4003`, saying that the getter of `value` lends it shared, with help suggesting a new value through its setter or a type whose functions change it in place

### Requirement: State Lists
`mutableStateListOf(vararg elements)` MUST create a `SnapshotStateList<T>`, a list whose reads (`size`, `isEmpty`, `get`, `indexOfFirst`, `count`, iteration and `toList()`) register the current restart scope as states do, and whose changes (`add`, `removeAt`, `remove`, `clear`, `set`) invalidate its readers, and are `state written during composition` while a pass runs.

#### Scenario: Adding to a state list recomposes its reader
- **WHEN** `compose fun Count(s: &SnapshotStateList<Int>) { println("count ${s.size}") }` is declared and `fun main() { val s = mutableStateListOf(1); val c = composition { Count(s) }; s.add(2); println(c.recompose()); s.removeAt(0); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `count 1`, `count 2`, `true`, `count 1` and `true`, one per line, and the exit status is 0

### Requirement: A Replaced Value Is Dropped After the Write
A write of a state MUST drop the value it replaces once the state holds the new one, outside any access to the state, so that a drop hook of the old value that reads the state sees the new value, and one that writes it replaces the value again.

#### Scenario: A replaced value's hook reads and writes its state
- **WHEN** `struct Item { val n: Int }`, `val S: MutableState<Item> = mutableStateOf(Item(1))` and `operator mut fun Item.drop() { if (n == 1) { println("drop 1, the state holds ${S.value.n}"); S.value = Item(3) } else { println("drop $n") } }` are declared and `fun main() { S.value = Item(2); println("after the write ${S.value.n}") }` runs with `--check-allocations`
- **THEN** stdout is `drop 1, the state holds 2`, `drop 2`, `after the write 3` and `drop 3`, one per line, and the exit status is 0: the hook of the replaced value runs after the write, and its own write replaces the value again

### Requirement: State List Elements Are Indexed
A `SnapshotStateList<T>`'s `get` and `set` MUST be operators, so that `list[i]` reads an element and `list[i] = v` replaces one, through any reference to the list.

#### Scenario: A state list element written by index
- **WHEN** `compose fun First(s: &SnapshotStateList<Int>) { println("first ${s[0]}") }` is declared and `fun main() { val s = mutableStateListOf(1, 2); val c = composition { First(s) }; s[0] = 5; s[1] += 1; println(c.recompose()); println(s[1]) }` runs with `--check-allocations`
- **THEN** stdout is `first 1`, `first 5`, `true` and `3`, one per line, and the exit status is 0

## MODIFIED Requirements

### Requirement: Creating a State
`mutableStateOf(value)`, a library function, MUST create a state holding `value`, moved into the state's own field, with a new observation record of the compose runtime, and return the `MutableState<T>` that owns both.

#### Scenario: A state of a list
- **WHEN** `struct Todo { val title: String }` and `fun main() { val todos = mutableStateOf(listOf(Todo("a"))); println(todos.value.size) }` run with `--check-allocations`
- **THEN** stdout is `1`, and the exit status is 0

### Requirement: Reading a Copy Value
For a `Copy` `T`, `s.value` MUST read a copy of the state's value through the getter, in any context, ending the getter's access once the copy is made.

#### Scenario: Reading a counter outside composition
- **WHEN** `fun main() { val count = mutableStateOf(41); val n = count.value + 1; println(n) }` runs
- **THEN** stdout is `42`

### Requirement: Updating a State With a Closure
`s.update(transform)` on a `MutableState<T>` MUST call `transform` with a borrow of the state's value and write its result as the setter does, outside a pass, invalidating the state's readers whatever the result.

#### Scenario: Updating a counter
- **WHEN** `fun main() { val count = mutableStateOf(4); count.update { it * it }; println(count.value) }` runs
- **THEN** stdout is `16`

### Requirement: Writes Invalidate the Readers
A write of a state (`value =`, a compound assignment, `update`, or a change of a state list) MUST invalidate every scope registered as a reader of the state, so that the next pass recomposes them, and MUST then forget those registrations. A scope that has left its composition MUST be skipped.

#### Scenario: Two readers of one state
- **WHEN** `compose fun A(s: &State<Int>) { println("a ${s.value}") }` and `compose fun B(s: &State<Int>) { println("b ${s.value}") }` are declared and `fun main() { val s = mutableStateOf(0); val c = composition { A(s); B(s) }; s.value = 1; println(c.recompose()); s.value = 2; println(c.recompose()) }` runs
- **THEN** stdout is `a 0`, `b 0`, `a 1`, `b 1`, `true`, `a 2`, `b 2` and `true`, one per line

#### Scenario: Adding to a list state recomposes its reader
- **WHEN** `compose fun Count(s: &SnapshotStateList<Int>) { println("count ${s.size}") }` is declared and `fun main() { val s = mutableStateListOf(1); val c = composition { Count(s) }; s.add(2); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `count 1`, `count 2` and `true`, one per line, and the exit status is 0

### Requirement: Equal Value Writes Invalidate Nothing
A `value =` write, or a compound assignment, whose new value is equal to the state's value by `structurallyEqual` (`==` of its type, and for function values their closure and captures) MUST keep the old value, drop the new one and invalidate nothing. A write of a type without equality, `update` and a change of a state list MUST always invalidate.

#### Scenario: An equal write recomposes nothing
- **WHEN** `compose fun Show(n: &State<Int>, s: &State<String>) { println("show ${n.value} ${s.value}") }` is declared and `fun main() { val n = mutableStateOf(1); val s = mutableStateOf("a" + "b"); val c = composition { Show(n, s) }; n.value = 1; s.value = "a" + "b"; n.value += 0; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `show 1 ab` and `false`, and the exit status is 0

### Requirement: State Writes During a Pass End the Program
A write of a state, `update` or a change of a state list, run while a pass runs on the thread, MUST end the program with the runtime error `state written during composition`, located at the program's call (the library's state functions are annotated `@TrackCaller`).

#### Scenario: A plain function writes during composition
- **WHEN** `fun reset(s: &MutableState<Int>) { s.value = 0 }` and `compose fun Bad(s: &MutableState<Int>) { reset(s) }` are declared and `fun main() { val s = mutableStateOf(1); val c = composition { Bad(s) } }` runs
- **THEN** stderr is `panic: state written during composition` and the location of `s.value = 0`, and the exit status is 101

### Requirement: State Objects Are Owned Values
`MutableState<T>` and `State<T>` MUST be move-only for every `T`, neither `Copy` nor `Clone`, and invariant in `T`. A state object MUST own its value, in its own field, and one observation record of the compose runtime, released by its drop hook. `==` of two state objects MUST be true only for the same state.

#### Scenario: A state held by a struct in a list
- **WHEN** `struct Todo { val title: String, val done: MutableState<Bool> }` is declared and `fun main() { val todos = listOf(Todo("a" + "b", mutableStateOf(false)), Todo("c" + "d", mutableStateOf(false))); todos[1].done.value = true; println(todos[0].done.value); println(todos[1].done.value) }` runs with `--check-allocations`
- **THEN** stdout is `false` and `true`, one per line, and the exit status is 0: each state is freed once, with its item

#### Scenario: Assigning a state moves it
- **WHEN** `fun main() { val s = mutableStateOf(1); val t = s; println(s.value) }` is checked
- **THEN** the borrow checker emits `E5001` at `s` in `println(s.value)`

#### Scenario: States compare by identity
- **WHEN** `fun main() { val a = mutableStateOf(1); val b = mutableStateOf(1); println(a == b); println(a == a) }` runs
- **THEN** stdout is `false` and `true`, one per line

### Requirement: State Operations Take Constant Time
Creating, reading and writing a state MUST take amortized constant time in the size of the composition and the number of observation records, plus time proportional to the readers a write invalidates and to the equality test of the value. A reader MUST be registered at most once per record however often it reads it, and the registrations of scopes that left their composition MUST NOT grow without bound.

#### Scenario: Many readers of one state
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-compose --test runtime_timing -- --ignored --nocapture` composes 1,000, 10,000 and 100,000 restart scopes that each read one state ten times per pass, writes it and recomposes
- **THEN** the median time of a read grows by less than a factor of 2 from the smallest composition to the largest, and each scope is registered once

#### Scenario: Steady-state reads allocate nothing
- **WHEN** `crates/prism-compose/tests/allocations.rs` recomposes 1,000 restart scopes that each read one state, 100 times, without writing it
- **THEN** the counting allocator records no allocation and no free during the last 98 passes

### Requirement: The Compose Runtime Module
The bundled module `/prism/compose/runtime` MUST declare `Composition`, `composition`, `setContent`, `recompose` and `dump`, `remember`, `key`, `currentComposer`, `RecomposeScope`, `currentRecomposeScope` and `invalidate`, and the state library `State`, `MutableState`, `mutableStateOf`, `value`, `update`, `SnapshotStateList` and `mutableStateListOf`, and `SideEffect`. A file MUST use them only after importing the module, and a file that does not import it MAY declare any of those names as its own.

#### Scenario: Compose primitives are imported
- **WHEN** a file declaring `import /prism/compose/runtime` declares `compose fun Counter() { val id = remember { 7 }; val s = currentRecomposeScope() }` and `fun main() { val c = composition { Counter() } }`, and the same declarations are checked without the import
- **THEN** the first typechecks, `remember` and `currentRecomposeScope` resolve to `/prism/compose/runtime`, and `prism run` exits with status 0; the second is rejected with `E4001` for `remember`, `currentRecomposeScope` and `composition`, each with help naming `import /prism/compose/runtime`

#### Scenario: A file's own `key`
- **WHEN** a file declares `fun key(n: Int): Int = n` and `fun f(): Int = key(3)`
- **THEN** it typechecks, and the call resolves to the file's own `key`

#### Scenario: A file's own mutableStateOf
- **WHEN** a file declares `fun mutableStateOf(n: Int): Int = n + 1` and `fun main() { println(mutableStateOf(1)) }`
- **THEN** it runs and prints `2`: the call resolves to the file's own `mutableStateOf`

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
- **WHEN** `compose fun Row(s: &String) { println("row $s") }` and `compose fun Rows(items: &SnapshotStateList<Rc<String>>, tick: &State<Int>) { println("rows ${tick.value}"); for (s in items) { Row(s) } }` are declared and `fun main() { val items = mutableStateListOf(Rc("a"), Rc("b")); val tick = mutableStateOf(0); val c = composition { Rows(items, tick) }; tick.value = 1; println(c.recompose()); items.add(Rc("c")); println(c.recompose()); tick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `rows 0`, `row a`, `row b`, `rows 1`, `true`, `rows 1`, `row c`, `true`, `rows 2` and `true`, one per line, and the exit status is 0: each row keeps a share of its item and skips while it is given the same one, so the append runs only the new row

### Requirement: A Scope Restarted Alone Finds Its Arguments Alive
A restart scope recomposed alone MUST be called with the arguments it kept, and each kept reference MUST point at a live value of its type: a change that releases or moves what it points at MUST happen in a pass that runs or removes an enclosing scope first, which passes the composable new arguments or removes it, and releases the old value only at the end of that pass.

#### Scenario: A composable restarts alone from a durable argument
- **WHEN** `compose fun Show(s: &String, n: &MutableState<Int>) { println("show $s ${n.value}") }` and `compose fun Screen(n: &MutableState<Int>) { val s = remember { "a" + "b" }; println("screen"); Show(s, n) }` are declared and `fun main() { val n = mutableStateOf(0); val c = composition { Screen(n) }; n.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `show ab 0`, `show ab 1` and `true`, one per line, and the exit status is 0

#### Scenario: A shared item kept while its list changes
- **WHEN** `compose fun Show(s: &String, n: &MutableState<Int>) { println("show $s ${n.value}") }` and `compose fun Screen(items: &SnapshotStateList<Rc<String>>, n: &MutableState<Int>) { println("screen ${items.size}"); if (items.size > 0) { Show(items[0], n) } }` are declared and `fun main() { val items = mutableStateListOf(Rc("a" + "b")); val n = mutableStateOf(0); val c = composition { Screen(items, n) }; items.add(Rc("c" + "d")); n.value = 1; println(c.recompose()); items.removeAt(0); n.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 1`, `show ab 0`, `screen 2`, `show ab 1`, `true`, `screen 1`, `show cd 2` and `true`, one per line, and the exit status is 0: `Show` keeps a share of its item whatever the list becomes, and its parent runs first and passes it another share

#### Scenario: A borrow of a removed remembered value is never restarted
- **WHEN** `compose fun Show(s: &String, n: &MutableState<Int>) { println("show $s ${n.value}") }` and `compose fun Screen(on: &MutableState<Bool>, n: &MutableState<Int>) { println("screen"); if (on.value) { val s = remember { "a" + "b" }; Show(s, n) } }` are declared and `fun main() { val on = mutableStateOf(true); val n = mutableStateOf(0); val c = composition { Screen(on, n) }; on.value = false; n.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `show ab 0`, `screen` and `true`, one per line, and the exit status is 0

### Requirement: Hooks of Values a Composition Releases Run After the Pass
A remembered or kept value with a drop hook that a pass releases MUST run its hook when the pass releases it, after the pass has ended, in the release order. A state's value with a drop hook MUST run it when the state drops its value: at once when no composition has read it since it was last written, else once every composition that read it has ended its next pass (standard-library, "Observable Reads"). Such hooks run outside composition, as handlers do: a state they write invalidates its readers for the next pass.

#### Scenario: A remembered value's hook runs when its group leaves
- **WHEN** `struct Noisy { val name: String }`, `operator mut fun Noisy.drop() { println("drop " + name) }`, `val Visible: MutableState<Bool> = mutableStateOf(true)` and `compose fun Kept() { val n = remember { Noisy("kept") }; println("composed " + n.name) }` are declared, and `fun main() { val c = composition { if (Visible.value) { Kept() } }; Visible.value = false; c.recompose(); println("done") }` runs with `--check-allocations`
- **THEN** it prints `composed kept`, `drop kept` and `done`, and exits with status 0

#### Scenario: A state's value runs its hook when its cell is freed
- **WHEN** with that `Noisy` and `Visible`, `compose fun Held() { val s = remember { mutableStateOf(Noisy("held")) }; println("composed") }` and `fun dispose(c: Composition) {}` are declared, and `fun main() { val c = composition { if (Visible.value) { Held() } }; Visible.value = false; c.recompose(); println("removed"); dispose(c); println("done") }` runs with `--check-allocations`
- **THEN** it prints `composed`, `drop held`, `removed` and `done`: no composition read the state, so the pass that removes `Held` drops it with its value while it releases the group

### Requirement: State Whose Type Changed Is Reset
After a reload, a slot whose type fingerprint differs from the type the new code reads MUST be discarded at the end of the pass, dropping its value and the states it owns, and the new code MUST compute its value again. Every other slot MUST keep its value.

#### Scenario: Changing a remembered type resets that state only
- **WHEN** `compose fun Screen() { Column { Counter(); Likes() } }` runs headless under `--watch` and `--check-allocations`, `Likes` remembering its own `mutableStateOf(0)` shown as `Likes: <n>` with a `like` button, the script clicks `+` twice and `like` once, edits `Counter`'s state to `remember { mutableStateOf("") }` shown as `Name: ${c.value}`, and dumps
- **THEN** the dump shows `Name: ` and `Likes: 1`, and the session exits with status 0: the old state was freed

### Requirement: State Whose Type Is Unchanged Survives a Reload
A group whose key matches after a reload MUST keep its slots. A remembered value, a state included, whose type fingerprint is unchanged MUST keep its value, even when its calculation was edited.

#### Scenario: Editing a remember calculation keeps the value
- **WHEN** the counter screen, run headless under `--watch`, gets the script `click "+"` twice, then an edit of `remember { mutableStateOf(0) }` to `remember { mutableStateOf(10) }`, then `dump`
- **THEN** the dump holds the text node reading `Count: 2`

## REMOVED Requirements

### Requirement: Writing a Value
**Reason**: Replaced by "Writing a State's Value": the setter is library code, and a compound assignment of a non-`Copy` value is a getter read and a setter call, no longer `E4017`.
**Migration**: The scenarios keep their names but "Compound assignment of a String state rejected", which becomes "Compound assignment of a String state".

### Requirement: A State's Value Is a Place
**Reason**: A state's value is lent by the library's getter (see "A State's Value Is Lent by Its Getter"); changing it in place is `E4003`.
**Migration**: "Iterating a list state in a composable", "Safe navigation through a nullable state's value", "Moving a state's value out rejected" (a move, `take(s.value)`; a binding `val t = s.value` is a borrow) and "A borrowed value keeps its state borrowed" move to "A State's Value Is Lent by Its Getter"; changes in place use `mutableStateListOf` or `update`; taking the value apart destructures its borrow.

### Requirement: Conflicting Accesses to a Borrowed Cell
**Reason**: A state's value is a guarded field; conflicts are `field accessed while borrowed` (references, "Writes of Guarded Fields Are Exclusive Accesses").
**Migration**: See "A State's Value Is Lent by Its Getter", scenario "A conflicting write while the value is borrowed".

### Requirement: Borrows of a State's Value Outside Composition Hold Its Flag
**Reason**: State flags are removed; a borrow of a state's value holds the access of a guarded field, handed by the getter to its caller, in every context.
**Migration**: The `E5006` and `E5008` cases of state values become those of guarded fields (`mutable-fields-through-references`); returning a borrow of a state's value from a plain function is allowed, its access handed to the caller.

### Requirement: State Writes Are Rejected in Composable Contexts
**Reason**: The compiler knows nothing about state (user direction 2026-10-21); a write during a pass is the run-time error `state written during composition`. `E4031` is retired.
**Migration**: Move the write to a handler or a `SideEffect`, as before.

### Requirement: Unremembered State Is Rejected in Composable Contexts
**Reason**: The compiler knows nothing about state; creating a state during a pass outside `remember` is the run-time error `state created during composition outside remember`. `E4032` is retired.
**Migration**: Wrap the creation in `remember { }`, as before.

### Requirement: A Cell Released While Borrowed Is Freed When the Borrow Ends
**Reason**: There are no cells; a state's value lives in the state, which the borrow checker keeps alive while borrowed.
**Migration**: None.

### Requirement: State Rules Cost Linear Compile Time
**Reason**: There are no state rules in the compiler.
**Migration**: None.

### Requirement: Retired States Are Freed After the Next Pass
**Reason**: Nothing can name a dropped state (`composable-arguments-outlive`), so its value is dropped with it and its observation record released at once.
**Migration**: None.

### Requirement: Owned State Operations Take Constant Time
**Reason**: Retirement, flags and weak handles are removed; "State Operations Take Constant Time" covers the rest.
**Migration**: None.

