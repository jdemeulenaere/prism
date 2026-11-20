## ADDED Requirements

### Requirement: State Objects Are Shared Objects
`State<out T>` and `MutableState<T> : State<T>` MUST be interfaces of the library, implemented by one class, so a state is a reference to a shared object: usable after it was assigned, passed or captured, storable in a property of a class or a data class and in a collection, and a `MutableState<T>` MUST be usable where a `State<T>` is expected. `==` of two states MUST be true only for the same object.

#### Scenario: A state held twice
- **WHEN** `fun main() { val s = mutableStateOf(1); val t = s; t.value = 2; println(s.value); println(s == t); println(s == mutableStateOf(2)) }` runs with `--check-allocations`
- **THEN** stdout is `2`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: A state held by a class in a list
- **WHEN** `class Todo(val title: String) { val done: MutableState<Boolean> = mutableStateOf(false) }` is declared and `fun main() { val todos = listOf(Todo("a"), Todo("b")); todos[1].done.value = true; println(todos[0].done.value); println(todos[1].done.value) }` runs with `--check-allocations`
- **THEN** stdout is `false` and `true`, one per line, and the exit status is 0

#### Scenario: A mutable state read as a state
- **WHEN** `fun show(s: State<Int>): String = "n = ${s.value}"` is declared and `fun main() { val s = mutableStateOf(3); println(show(s)) }` runs
- **THEN** stdout is `n = 3`

#### Scenario: A read-only state is not written
- **WHEN** `fun f(s: State<Int>) { s.value = 1 }` is checked
- **THEN** the type checker emits `E4003`: `value` of `State` is a `val`

### Requirement: A Kept Lambda Captures a State by Sharing
A lambda that a composition keeps, or that a program stores, MUST capture a state it names by sharing the object, whether the state is remembered, a local of a plain function, a parameter or a property; a write through the lambda MUST be seen by every other holder, and the state MUST be freed with its last holder.

#### Scenario: A remembered state written by a kept handler
- **WHEN** a headless app composes `compose fun Counter() { val count = remember { mutableStateOf(0) }; Button(onClick = { count.value += 1 }) { Text("Count: ${count.value}") } }` under `--check-allocations` with the script `click "Count: 0"`, `click "Count: 1"` and `dump`
- **THEN** the dump shows the text `Count: 2`, and the exit status is 0

#### Scenario: A state of a frame captured by a lambda that outlives it
- **WHEN** `fun counter(): () -> Int { val n = mutableStateOf(0); return { n.value += 1; n.value } }` is declared and `fun main() { val next = counter(); next(); println(next()) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: A State's Value Is Given by Its Getter
`s.value` MUST call the state's getter, a member, which registers the read and returns the value: a copy of a number, a `Boolean` or an enum entry, and another reference to a string or an object. The value read MUST stay valid whatever is written to the state afterwards, and no read MUST open an access to the state.

#### Scenario: A value read before a write
- **WHEN** `fun main() { val name = mutableStateOf("a" + "b"); val before = name.value; name.value = "c" + "d"; println(before); println(name.value) }` runs with `--check-allocations`
- **THEN** stdout is `ab` and `cd`, one per line, and the exit status is 0

#### Scenario: Safe navigation through a nullable state's value
- **WHEN** `fun main() { val name = mutableStateOf<String?>("a" + "b"); println(name.value?.length ?: 0); name.value = null; println(name.value?.length ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `2` and `0`, one per line, and the exit status is 0

#### Scenario: One state written through two parameters
- **WHEN** `fun f(a: MutableState<List<Int>>, b: MutableState<List<Int>>) { val items = a.value; b.value = listOf(); println(items.size) }` is declared and `fun main() { val s = mutableStateOf(listOf(1)); f(s, s); println(s.value.size) }` runs with `--check-allocations`
- **THEN** stdout is `1` and `0`, one per line, and the exit status is 0

### Requirement: A State's Value Has a Word Form
The type argument of `State`, `MutableState` and `SnapshotStateList` MUST have a word form, as for any generic class: a number, a `Boolean`, a `String`, an enum class, a class, a data class, an interface or a collection, each also nullable. A struct MUST be `E4048` with help naming a data class, and a function type MUST be `E4048` with help saying that a function value is an object once function values are shared.

#### Scenario: A struct as a state's value rejected
- **WHEN** `struct Point { val x: Int }` and `fun main() { val p = mutableStateOf(Point(1)) }` are checked
- **THEN** the type checker emits `E4048` at `mutableStateOf`, with help suggesting a data class

#### Scenario: A function as a state's value waits for shared function values
- **WHEN** `fun main() { val s = mutableStateOf({ 0 }) }` is checked
- **THEN** the type checker emits `E4048`, whose help says that a function value is not an object until function values are shared

#### Scenario: A data class as a state's value
- **WHEN** `data class Point(val x: Int)` is declared and `fun main() { val p = mutableStateOf(Point(1)); p.value = p.value.copy(x = 2); println(p.value.x) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: Mutation Policies
`mutableStateOf(value, policy)` MUST create a state whose writes `policy` compares, a `SnapshotMutationPolicy<T>` with `equivalent(a, b)`; `mutableStateOf(value)` MUST use `structuralEqualityPolicy()` (`==`). `referentialEqualityPolicy()` MUST compare by `===` and `neverEqualPolicy()` MUST find no two values equivalent, as Compose's do. A write of a value the policy finds equivalent to the held one MUST change nothing and invalidate nothing.

#### Scenario: The three policies
- **WHEN** `data class P(val x: Int)` and `compose fun Show(s: State<P>) { println("show ${s.value.x}") }` are declared, and `main` composes `Show` once for each of `mutableStateOf(P(1))`, `mutableStateOf(P(1), referentialEqualityPolicy<P>())` and `mutableStateOf(P(1), neverEqualPolicy<P>())`, writes `P(1)` to each and prints what each composition's `recompose` returns
- **THEN** after the three `show 1` lines it prints `false`, then `show 1` and `true`, then `show 1` and `true`

### Requirement: Scenarios Written Before States Were Objects
A scenario of any spec written before this requirement MUST be read with a state as a shared object: `&State<T>`, `&MutableState<T>` and `&SnapshotStateList<T>` as the same types without `&`, a struct as a state's value as a data class of the same properties, `&s.value` and `s.value.clone()` as `s.value`, and `s.update(f)` as `s.value = f(s.value)`. A scenario that expects an ownership or borrow error about a state or its value is superseded by the requirements above.

#### Scenario: An older scenario read today
- **WHEN** a scenario declares `compose fun Label(count: &State<Int>) { println("label ${count.value}") }` and gives it a `MutableState<Int>`
- **THEN** its fixture declares `compose fun Label(count: State<Int>)`, and the scenario's expected output is unchanged

### Requirement: A Loop Over a State List Walks Its List
A `for` loop over a `SnapshotStateList<T>`, through the class or an interface, a collection operator's loop included, MUST make no iterator and call no interface member per element. It MUST register the read once, when the loop starts, and do what Compose's `StateListIterator` does: test each step against the size the list had when the loop started, raise `ConcurrentModificationException` from the step after a structural change, and read each element from the list.

#### Scenario: A loop over a state list ends as Compose's iterator does
- **WHEN** a loop over `mutableStateListOf(1, 2, 3)` adds an element during its last iteration, and a loop over `mutableStateListOf(1, 2, 3, 4)` removes its last two elements during its second
- **THEN** the first loop ends after `3` without an error, in a `for` over the class, over a `MutableList` parameter and in `count { }`, where the same edit of an `ArrayList` raises `ConcurrentModificationException`; and the second raises `ConcurrentModificationException`, at the loop, where the same edit of an `ArrayList` ends the loop after `2` without an error, as Kotlin's iterator does

#### Scenario: A composable looping over a state list recomposes when it changes
- **WHEN** `compose fun Sum(s: SnapshotStateList<Int>)` sums `s` with a `for` loop and `compose fun Odds(s: SnapshotStateList<Int>)` prints `s.count { it % 2 == 1 }`, each is composed over `mutableStateListOf(1, 2)`, and `main` adds `3`, sets `s[0] = 10` and recomposes each after each change, then once more
- **THEN** stdout is `sum 3`, `odds 1`, `sum 6`, `true`, `odds 2`, `true`, `sum 15`, `true`, `odds 1`, `true` and `false`, one per line, and the run reports no leak

## MODIFIED Requirements

### Requirement: Parameters That Can Be Kept
A parameter, receiver and context ones included, MUST be keepable when its type is `Copy` without borrows by declared markers (a type parameter only if bounded by `Copy`), a `String`, an enum class, or a class, interface, object or data class type, each kept as a reference to it, or a shared reference `&T` to any type, a function type included, each also nullable. A by-value parameter of any other type (an owned function value, composable content) and a `&mut` reference MUST NOT be keepable. A kept value of an interface type, `Any` or `Any?`, and a closure's captured value of one, MUST be compared by identity, except that a string and a box of a number compare by value.

#### Scenario: Which composables are skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring `struct Point : Copy { val x: Int }`, `class Model(val n: Int)`, `enum class Mode { On, Off }` and the composables `A(n: Int, p: Point)`, `B(s: String)`, `C(r: &Int)`, `D(content: compose () -> Unit)`, `<T> E(x: T)`, `<T : Copy> F(x: T)`, `G(onClick: escaping () -> Unit)`, `H(): Int`, `I(s: State<Int>, m: MutableState<String>)`, `J(onClick: &() -> Unit)`, `K(s: MutableState<Int>)`, `L(s: (&String)?, p: &Point)`, `M(r: &mut Int)` and `N(m: Model, mode: Mode?)`
- **THEN** the headers of `A`, `B`, `C`, `F`, `I`, `J`, `K`, `L` and `N` are marked `skippable`, and those of the others are not: a state is an interface value, kept by a share

#### Scenario: An interface parameter is kept and compared by its object
- **WHEN** `interface Named { val name: String }`, `interface Holder<out T> { val item: T }`, classes implementing them and the composables `ShowNamed(x: Named)`, `ShowHolder(x: Holder<Int>)`, `ShowAny(x: Any?)` and `ShowList(x: List<Int>)`, each printing its argument, are called by a `Screen` that reads a state, first with one object each, then again after the state is written, then with other objects, with `--check-allocations`
- **THEN** the four run on the first pass, skip on the second, where only `Screen` runs, and run on the third; the exit status is 0: a value of an interface type is a word, kept by a share of its object and compared by identity

#### Scenario: A kept word is compared by identity
- **WHEN** a composition reads a state `t` and calls `ShowList(x: List<Int>)` with one list while `t < 2` and a new `listOf(1, 2)` on every later pass, `ShowAny(x: Any?)` with `"ab"`, then `"a" + "b"`, then a `Long` of the same value on the third and fourth passes, and `ShowAny(t > 0)`, each printing its argument
- **THEN** the second pass runs only `ShowAny(true)`, the third runs `ShowList` and `ShowAny` with the `Long`, and the fourth runs only `ShowList`: a kept value of an interface type, `Any` or `Any?` is compared by identity, as Compose's strong skipping compares a value of an unstable type, except a string and a box of a number, compared by value; an immediate is its value

#### Scenario: A handler owning a String kept by its handle
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(tick: &State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, and the exit status is 0: the rebuilt closure holds a string equal to the kept one's, so it is equal to the kept closure, which stays, and `Plus` is skipped

#### Scenario: A plain function parameter makes a composable skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring the composables `N(f: &() -> Int)`, `O(f: (&() -> Int)?)`, `P(f: compose () -> Int)`, `Q(n: Int, f: &(Int) -> Bool)` and `R(f: () -> Int)`
- **THEN** the headers of `N`, `O` and `Q` are marked `skippable`, since a function reference is kept by its address, and those of `P` and `R`, whose function values are owned by the call, are not

#### Scenario: A string parameter is kept and compared with ==
- **WHEN** `compose fun Label(text: String) { println("label $text") }` and `compose fun Screen(n: &MutableState<Int>) { println("screen"); Label("n is ${n.value / 10}") }` are declared and `fun main() { val n = mutableStateOf(1); val c = composition { Screen(n) }; n.value = 2; c.recompose(); n.value = 10; c.recompose() }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `label n is 0`, `screen`, `screen` and `label n is 1`, one per line, and the exit status is 0: the second pass gives an equal string and `Label` is skipped

### Requirement: Creating a State
`mutableStateOf(value)`, a library function, MUST create an object of the library's state class holding `value` as a word, with a new observation record of the compose runtime that the object releases when it is destroyed, and return it as a `MutableState<T>`. The runtime MUST hold no counted reference to the object, and the object none to a reader.

#### Scenario: A state of a list
- **WHEN** `data class Todo(val title: String)` and `fun main() { val todos = mutableStateOf(listOf(Todo("a"))); println(todos.value.size) }` run with `--check-allocations`
- **THEN** stdout is `1`, and the exit status is 0

#### Scenario: A state read by a composition and dropped first
- **WHEN** `compose fun Show(s: State<Int>) { println("show ${s.value}") }` is declared and `fun main() { val c = composition { val s = remember { mutableStateOf(1) }; Show(s) }; println("done") }` runs with `--check-allocations`
- **THEN** stdout is `show 1` and `done`, and the exit status is 0: the composition frees the state with its slot, and the state its record

### Requirement: Writing a State's Value
`s.value = v` on a `MutableState<T>` MUST call the state's setter, a member, which stores `v` in the object and releases the value it replaces, unless the state's policy finds them equivalent. A compound assignment `s.value op= e` MUST read through the getter, compute `value op e` and write the result through the setter, evaluating `s` once.

#### Scenario: Compound assignment through a handle
- **WHEN** `fun main() { val count = mutableStateOf(1); count.value += 2; count.value *= 5; println(count.value) }` runs
- **THEN** stdout is `15`

#### Scenario: Writing a string drops the old one
- **WHEN** `fun main() { val name = mutableStateOf("a" + "b"); name.value = "c" + "d"; println(name.value) }` runs with `--check-allocations`
- **THEN** stdout is `cd`, and the exit status is 0

#### Scenario: Writing through a shared borrow
- **WHEN** `fun reset(s: MutableState<Int>) { s.value = 0 }` is declared and `fun main() { val count = mutableStateOf(5); reset(count); println(count.value) }` runs
- **THEN** stdout is `0`: the parameter is a reference to the state, as in Kotlin, where it was a borrow

#### Scenario: Compound assignment of a String state
- **WHEN** `fun main() { val s = mutableStateOf("a"); s.value += "x"; println(s.value) }` runs with `--check-allocations`
- **THEN** stdout is `ax`, and the exit status is 0

#### Scenario: A borrowing closure stored in a state rejected
- **WHEN** `fun f(s: MutableState<() -> Int>, r: &String) { s.value = { r.length + 1 } }` is checked
- **THEN** the type checker emits `E4048` at `MutableState<() -> Int>`: a function type is no type argument of a class until function values are shared

#### Scenario: A handler stored in a state owns its captures
- **WHEN** `fun main() { val n = 2; val s = mutableStateOf({ 0 }); s.value = { n * 3 } }` is checked
- **THEN** the type checker emits `E4048` at `mutableStateOf`, whose help says that a function value is not an object until function values are shared

### Requirement: Equal Value Writes Invalidate Nothing
A `value =` write, or a compound assignment, whose new value the state's policy finds equivalent to the held one (`==` by default, Kotlin's boxed equality for a `Float` or a `Double`) MUST keep the old value, release the new one and invalidate nothing. A change of a state list MUST always invalidate, except an `addAll`, `remove`, `removeAll` or `retainAll` that changes nothing.

#### Scenario: An equal write recomposes nothing
- **WHEN** `compose fun Show(n: State<Int>, s: State<String>) { println("show ${n.value} ${s.value}") }` is declared and `fun main() { val n = mutableStateOf(1); val s = mutableStateOf("a" + "b"); val c = composition { Show(n, s) }; n.value = 1; s.value = "a" + "b"; n.value += 0; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `show 1 ab` and `false`, and the exit status is 0

### Requirement: State Writes During a Pass Are Runtime Errors
A write of a state or a change of a state list, run while a pass runs on the thread, MUST raise the runtime error `state written during composition`. A write of a state's `value` MUST be located at the program's write, which `MutableState`'s setter, marked `@TrackCaller`, passes to every implementation (standard-library, "Library Annotations"). A change of a state list is a member of `MutableList`, which does not track its caller, and MUST be located at the check in `/prism/compose/runtime/snapshot_state_list.prism`.

#### Scenario: A plain function writes during composition
- **WHEN** `fun reset(s: MutableState<Int>) { s.value = 0 }` and `compose fun Bad(s: MutableState<Int>) { reset(s) }` are declared and `fun main() { val s = mutableStateOf(1); val c = composition { Bad(s) } }` runs
- **THEN** stderr is `panic: state written during composition` and `  at main.prism:` followed by the line and column of `s.value = 0`, and the exit status is 101

#### Scenario: A state list changed during a pass
- **WHEN** `compose fun Bad(s: SnapshotStateList<Int>) { s.remove(1) }` (or `addAll`, `removeAll`, `retainAll`) is composed over `mutableStateListOf(1, 2)`
- **THEN** stderr is `panic: state written during composition` at the check in `snapshot_state_list.prism`, the list is unchanged, and the exit status is 101

### Requirement: State Lists
`mutableStateListOf(vararg elements)` MUST create a `SnapshotStateList<T>`, a class implementing `MutableList<T>`: every read member (`size`, `isEmpty`, `get`, `contains`, `indexOf`, `iterator()`, `toList()`) MUST register the current restart scope as a state read does, and every change (`add`, `addAll`, `remove`, `removeAt`, `removeAll`, `retainAll`, `removeRange`, `clear`, `set`) MUST invalidate its readers and be `state written during composition` while a pass runs. As in Compose, a call that leaves the list as it was (`addAll` of nothing, `remove` of an absent element, `removeAll` or `retainAll` that removes nothing, `set` of an element equal to the one held) MUST change nothing and invalidate nothing, and `toString()` MUST register no read. Compose's `SnapshotStateListTests` and the state tests of its `SnapshotTests` that need no snapshot, no thread and no member Prism's lists do not have MUST hold, each as a case named after its test, expecting what the Kotlin test asserts.

#### Scenario: Compose's state list tests
- **WHEN** each test of Compose's `SnapshotStateListTests` that reaches what Prism's `MutableList` has (creation, `size`, `contains`, `containsAll`, `get` in and out of bounds, `isEmpty`, iteration, `remove()` through an iterator, `lastIndexOf`, `indexOf`, `add`, `remove`, `removeAll`, `removeAt`, `retainAll`, `set`, `reverse`, `sort`, `toString` and the reads it registers, the same value written, `forEach`) runs as a program
- **THEN** each prints what the Kotlin test asserts, and raises where it asserts an exception

#### Scenario: A change that leaves a state list as it was
- **WHEN** a loop over `mutableStateListOf(1, 2, 3)`, which a composition reads, calls `addAll(listOf<Int>())`, `addAll(1, listOf<Int>())` and `removeRange(2, 2)` at its first element, and `main` then calls `removeRange(1, 0)`
- **THEN** the loop prints every element without `ConcurrentModificationException`, `recompose()` gives `false`, and `removeRange(1, 0)` raises `IllegalArgumentException`, as Java's `subList` range check does

#### Scenario: Compose's state tests
- **WHEN** the mutable state tests of Compose's `SnapshotTests` that need no snapshot (creation, a read and a write outside a snapshot, a write of the held value under `referentialEqualityPolicy` and `neverEqualPolicy`, `toString` and the reads it registers) run as programs
- **THEN** each prints what the Kotlin test asserts

#### Scenario: Adding to a state list recomposes its reader
- **WHEN** `compose fun Count(s: SnapshotStateList<Int>) { println("count ${s.size}") }` is declared and `fun main() { val s = mutableStateListOf(1); val c = composition { Count(s) }; s.add(2); println(c.recompose()); s.removeAt(0); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `count 1`, `count 2`, `true`, `count 1` and `true`, one per line, and the exit status is 0

#### Scenario: A collection operator reads a state list
- **WHEN** a file importing `/prism/collections/count` declares `compose fun Evens(s: SnapshotStateList<Int>) { println("evens ${s.count { it % 2 == 0 }}") }` and `fun main() { val s = mutableStateListOf(1, 2); val c = composition { Evens(s) }; s.add(4); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `evens 1`, `evens 2` and `true`, one per line, and the exit status is 0

#### Scenario: A state list changed while it is iterated
- **WHEN** `fun main() { val s = mutableStateListOf(1, 2, 3); for (x in s) { if (x == 1) s.add(4) } }` runs
- **THEN** stderr starts with `panic: ConcurrentModificationException`, and the exit status is 101

#### Scenario: Removing through the iterator tells the readers
- **WHEN** `compose fun Count(s: SnapshotStateList<Int>) { println("count ${s.size}") }` is declared and `main` composes it over `mutableStateListOf(1, 2, 3)`, removes the even elements through `s.iterator()`'s `remove()` and prints what `recompose` returns
- **THEN** stdout is `count 3`, `count 2` and `true`, one per line

### Requirement: State List Elements Are Indexed
A `SnapshotStateList<T>`'s `get` and `set` MUST be `MutableList`'s operators, so that `list[i]` reads an element and `list[i] = v` replaces one, through any reference to the list.

#### Scenario: A state list element written by index
- **WHEN** `compose fun First(s: SnapshotStateList<Int>) { println("first ${s[0]}") }` is declared and `fun main() { val s = mutableStateListOf(1, 2); val c = composition { First(s) }; s[0] = 5; s[1] += 1; println(c.recompose()); println(s[1]) }` runs with `--check-allocations`
- **THEN** stdout is `first 1`, `first 5`, `true` and `3`, one per line, and the exit status is 0

### Requirement: The Compose Runtime Module
The bundled module `/prism/compose/runtime` MUST declare `Composition`, `composition`, `setContent`, `recompose` and `dump`, `remember`, `key`, `currentComposer`, `RecomposeScope`, `currentRecomposeScope`, `invalidate`, the state library `State`, `MutableState`, `SnapshotMutableState`, `mutableStateOf`, `SnapshotMutationPolicy` and its three policies, `SnapshotStateList` and `mutableStateListOf`, and `SideEffect`. A file MUST use them only after importing their files, and a file that does not MAY declare any of those names as its own.

#### Scenario: Compose primitives are imported
- **WHEN** a file declaring `import /prism/compose/runtime` declares `compose fun Counter() { val id = remember { 7 }; val s = currentRecomposeScope() }` and `fun main() { val c = composition { Counter() } }`, and the same declarations are checked without the import
- **THEN** the first typechecks, `remember` and `currentRecomposeScope` resolve to `/prism/compose/runtime`, and `prism run` exits with status 0; the second is rejected with `E4001` for `remember`, `currentRecomposeScope` and `composition`, each with help naming `import /prism/compose/runtime`

#### Scenario: A file's own `key`
- **WHEN** a file declares `fun key(n: Int): Int = n` and `fun f(): Int = key(3)`
- **THEN** it typechecks, and the call resolves to the file's own `key`

#### Scenario: A file's own mutableStateOf
- **WHEN** a file declares `fun mutableStateOf(n: Int): Int = n + 1` and `fun main() { println(mutableStateOf(1)) }`
- **THEN** it runs and prints `2`: the call resolves to the file's own `mutableStateOf`

### Requirement: Hooks of Values a Composition Releases Run After the Pass
A remembered or kept value with a drop hook that a pass releases MUST run its hook when the pass releases it, after the pass has ended, in the release order. Such hooks run outside composition, as handlers do. A state's value is an object and has no hook of its own.

#### Scenario: A remembered value's hook runs when its group leaves
- **WHEN** `struct Noisy { val name: String }`, `operator mut fun Noisy.drop() { println("drop " + name) }`, `val Visible: MutableState<Boolean> = mutableStateOf(true)` and `compose fun Kept() { val n = remember { Noisy("kept") }; println("composed " + n.name) }` are declared, and `fun main() { val c = composition { if (Visible.value) { Kept() } }; Visible.value = false; c.recompose(); println("done") }` runs with `--check-allocations`
- **THEN** it prints `composed kept`, `drop kept` and `done`, and exits with status 0

#### Scenario: A state's value runs its hook when its cell is freed
- **WHEN** with that `Noisy`, `compose fun Held() { val s = remember { mutableStateOf(Noisy("held")) }; println("composed") }` is checked
- **THEN** the type checker emits `E4048` at `mutableStateOf`: a struct, with or without a hook, is not a state's value

## REMOVED Requirements

### Requirement: State Objects Are Owned Values
**Reason**: a state is a shared object ("State Objects Are Shared Objects"); it is not move-only and owns no drop hook a program sees.
**Migration**: a state used after it was assigned, passed or captured is accepted; the fixtures that expected `E5001` run.

### Requirement: Updating a State With a Closure
**Reason**: Compose has no `MutableState.update`.
**Migration**: `s.value = f(s.value)`; `mutableStateOf(v, neverEqualPolicy<T>())` where every write must invalidate.

### Requirement: A State's Value Is Lent by Its Getter
**Reason**: the getter returns the value ("A State's Value Is Given by Its Getter"); nothing is borrowed from a state.
**Migration**: `&s.value` and `s.value.clone()` become `s.value`; the fixtures that expected `E4017`, `E5005` and `field accessed while borrowed` run.

### Requirement: A State's Value Is Not Changed in Place
**Reason**: the value read is a share of an object; changing that object in place is Kotlin's behaviour and invalidates nothing.
**Migration**: a list that must recompose its readers when it changes is a `mutableStateListOf`.

### Requirement: A Replaced Value Is Dropped After the Write
**Reason**: a state's value is an object without a drop hook; the setter releases the replaced reference after storing the new one.
**Migration**: none; a struct with a hook is no longer a state's value (`E4048`).
