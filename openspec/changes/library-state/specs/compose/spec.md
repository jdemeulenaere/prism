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

### Requirement: A State's Value Is Lent by Its Getter
`s.value` MUST be a call of the library's getter, which lends the state's value as a borrow of a guarded field: it MAY be read in place, borrowed and iterated in any context, and its access lasts to the end of the reading statement, or of the block of the `val` it initializes. Moving the value out MUST be `E4017`, and changing it in place through `value` (a `mut fun` call, a mutable borrow, a write of a part) MUST be `E4003`, with help naming `mutableStateListOf`, `update` or a replacement.

#### Scenario: Iterating a list state in a composable
- **WHEN** `struct Todo { val title: String }` and `compose fun Todos(todos: &State<List<Todo>>) { println("count ${todos.value.size}"); for (todo in todos.value) { println(todo.title) } }` are declared and `fun main() { val todos = mutableStateOf(listOf(Todo("a"), Todo("b"))); val c = composition { Todos(todos) } }` runs with `--check-allocations`
- **THEN** stdout is `count 2`, `a` and `b`, one per line, and the exit status is 0

#### Scenario: Changing a list state in place rejected
- **WHEN** `fun add(todos: &MutableState<List<Int>>) { todos.value.add(1) }` is checked
- **THEN** the type checker emits `E4003`, saying that the getter of `value` lends the value shared, with help suggesting `mutableStateListOf` or `todos.update { ... }`

#### Scenario: A conflicting write while the value is borrowed
- **WHEN** `fun f(a: &MutableState<List<Int>>, b: &MutableState<List<Int>>) { val items = a.value; b.value = listOf(); println(items.size) }` is declared and `fun main() { val s = mutableStateOf(listOf(1)); f(s, s) }` runs
- **THEN** stderr is `panic: field accessed while borrowed` and the location of `b.value = listOf()`, and the exit status is 101

### Requirement: State Lists
`mutableStateListOf(vararg elements)` MUST create a `SnapshotStateList<T>`, a list whose reads (`size`, `isEmpty`, `get`, `indexOfFirst`, `count`, iteration and `toList()`) register the current restart scope as states do, and whose changes (`add`, `removeAt`, `remove`, `clear`, `set`) invalidate its readers, and are `state written during composition` while a pass runs.

#### Scenario: Adding to a state list recomposes its reader
- **WHEN** `compose fun Count(s: &SnapshotStateList<Int>) { println("count ${s.size}") }` is declared and `fun main() { val s = mutableStateListOf(1); val c = composition { Count(s) }; s.add(2); println(c.recompose()); s.removeAt(0); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `count 1`, `count 2`, `true`, `count 1` and `true`, one per line, and the exit status is 0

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

## REMOVED Requirements

### Requirement: Writing a Value
**Reason**: Replaced by "Writing a State's Value": the setter is library code, and a compound assignment of a non-`Copy` value is a getter read and a setter call, no longer `E4017`.
**Migration**: The scenarios keep their names but "Compound assignment of a String state rejected", which becomes "Compound assignment of a String state".

### Requirement: A State's Value Is a Place
**Reason**: A state's value is lent by the library's getter (see "A State's Value Is Lent by Its Getter"); changing it in place is `E4003`.
**Migration**: "Iterating a list state in a composable" keeps its name; changes in place use `mutableStateListOf` or `update`; moving out stays `E4017`, a guarded field's borrow stays checked by accesses.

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

