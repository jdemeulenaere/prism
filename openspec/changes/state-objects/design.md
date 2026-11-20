# Design: state-objects

## Context

**Baseline.** `main` at `9a1f85ba` (2026-11-19). Every figure below was measured on that commit, release build, on the reference machine, before any change.

`State<T>` is a struct holding `stored: Rc<T>` and an `Observer` (the number of an observation record of the compose runtime, released by the struct's drop hook); `MutableState<T>` is a struct embedding it (`@Embedded`); `value`, its setter, `update`, `drop` and `replace` are generic extension functions, instantiated for each `T` in each program. A read lends `&T` into the `Rc` (`@ObservableRead`), so a write hands the replaced value to the runtime, which keeps it until the compositions that read it have recomposed (`keepForReaders`). A state is single-owner: `remember { mutableStateOf(0) }` lends a value kept in a composition slot, and a lambda the composition keeps captures it by a pointer into that slot (`CaptureMode::Pointer`, the durability analysis, `E4037`). `SnapshotStateList<T>` is a struct over an `ArrayList<T>` with extension functions and the old cursor protocol for `for`.

**Probed on `main` before designing** (programs in the scratch directory, run with `main`'s release binary): a generic interface with a property, a second one overriding it as `var`, a generic class implementing it, a factory function, `remember { factory(0) }`, a lambda kept by `Button(onClick = { count.value += 1 })`, an `object` implementing a generic interface over `Any?` and cast to it over `T`, a `Double` and a data class as values: all compile and run under the allocation check today. A struct or a function type as the value is `E4048` with the help the brief asks for ("a function value is not an object until function values are shared ..."). So **no compiler crate changes for the state library itself**.

**Two things the probes showed that the brief did not expect.**

1. A composable with a parameter of an **interface** type was not skippable: `stability::is_keepable` accepted a class (`Rc<contents>`) and not a word, although `compose` "Parameters That Can Be Kept" and "Objects and Enum Values Are Kept" both say an interface type is kept. With states as interfaces, every `Label(count: State<Int>)` would have stopped skipping. Fixed as a plain fix in its own commit (D9).
2. `@TrackCaller` is honoured on functions, externals and accessors of extension properties, and is silently ignored on a member (`ROADMAP.md`, "`@TrackCaller` on member functions"). A member setter cannot report `state written during composition` at the program's write (D6).

**Measured on `main`.**

| | |
|---|---|
| Instances, todo app (`prism check --explain-cache`) | 25: 15 of the state family (`mutableStateOf`, `MutableState.value`, `value#set`, `State.drop`, `State.replace`, each for `Boolean`, `Filter`, `String`), 9 of the state list over `Rc<Todo>` (`mutableStateListOf`, `add`, `count`, `hasNext`, `indexOfFirst`, `iterator`, `next`, `removeAt`... ), `mutableListOf<Rc<Todo>>` |
| Instances, counter | 5, all the state family's, for `Int` |
| `cold_start_timing` (instructions to `main`) | todo 219.2 M (bound 207 M, the open miss), todo-warm 86.1 M, list 223.1 M, map-set 245.6 M, println 41.6 M |
| `app_frame_timing`, instructions of the median frame (allocations) | counter click 67,639 (3); todo toggle 3,947,417 (3), paced 3,953,444 (3); todo typing 6,484,392 (3), paced 6,504,842 (3); counter empty click 9,840 (0); todo empty click 1,491,654 (0); todo resize 19,526,032 (0), the open miss (+9.61 % of its record) |
| A state read in typed code, `sum += s.value` over `&MutableState<Int>`, machine instructions per read (a loop of 1,000,000, the empty loop subtracted, `instructions of main`) | 292 |
| A state write, `s.value = i`, a new value each time, no reader | 967 |

The read is that heavy today because the getter lends a borrow: the caller opens and closes an access window around it (two calls of `prism_rt_access_depth`, a shadow frame) and the write allocates an `Rc` and hands the old one to the runtime.

## Goals / Non-Goals

**Goals.** Kotlin's and Compose's state surface, as library classes over the runtime's observation entries. A state is a reference: shared by `remember`, by a lambda, by a property. No instance of a state member in any program. No cycle through observation. Reads and writes cheaper than today's.

**Non-Goals.** Snapshots (isolation, `merge`, `Snapshot.withMutableSnapshot`), `derivedStateOf`, `mutableIntStateOf` and the other primitive states, `SnapshotStateMap`, `rememberSaveable`. `by` delegation. Deleting the durability analysis, `CaptureMode::Pointer`, `@ObservableRead`, `@Embedded` and `keepForReaders` (`shared-function-values` group 7): they lose their only library users here and nothing else. `@TrackCaller` on members (its own change, D6). Compiling `mutableStateOf` itself once (`generic-functions-once`).

## Decisions

### D1. Compose's declarations, in Compose's files

`library/prism/compose/runtime/state.prism`, after `SnapshotState.kt`:

```kotlin
public interface State<out T> { public val value: T }
public interface MutableState<T> : State<T> { override var value: T }
public interface SnapshotMutableState<T> : MutableState<T> { public val policy: SnapshotMutationPolicy<T> }
public fun <T> mutableStateOf(value: T): MutableState<T>
public fun <T> mutableStateOf(value: T, policy: SnapshotMutationPolicy<T>): MutableState<T>
internal class SnapshotMutableStateImpl<T>(value: T, override val policy: SnapshotMutationPolicy<T>) : SnapshotMutableState<T>
```

`snapshot_mutation_policy.prism`, after `SnapshotMutationPolicy.kt`: `interface SnapshotMutationPolicy<T> { fun equivalent(a: T, b: T): Boolean }` and `structuralEqualityPolicy()`, `referentialEqualityPolicy()`, `neverEqualPolicy()`, each an `object : SnapshotMutationPolicy<Any?>` cast to the policy of `T`, as in Compose.

Left out, each with its reason in the file: `MutableState.component1/2` (`component2` is `(T) -> Unit`, a function type over a type parameter: `shared-function-values` D13); `SnapshotMutationPolicy.merge` (no snapshots); `toString` keeps Compose's form `MutableState(value=...)@hash`.

`MutableState.update` is **removed**: Compose has none, and its one property (invalidating whatever the result) is `neverEqualPolicy()`. Four fixtures use it.

*Compile time:* three interfaces, one class and three objects, compiled when the compiler is built. A program pays for the ABI of two more precompiled files (`snapshot_mutation_policy`, and `state_list_iterator` when it uses the list).

### D2. The value is a word of the object, and a read gives the value

`SnapshotMutableStateImpl` holds `current: T` in a property. `T` has a word form (D-020): an `Int`, a `Boolean`, an enum class entry are immediates; a `String` or an object is a reference; a `Long` or a `Double` is boxed, one allocation per write, as the `Rc` was. The getter registers the read and returns `current`: a copy of a number, a share of an object. The setter stores the new word and releases the old one.

What goes: the `Rc<T>` per value (a write of an `Int`, a `Boolean` or an enum entry allocates nothing now), the borrow a read lent, the access window around a read, `keepForReaders` (a reader holds a share of what it read, so nothing has to be kept for it), and `@ObservableRead` on the getter.

What a program can no longer write: a state of a struct, an enum, the old `List` value or a function type (`E4048`, whose help names the data class and says that a function value is an object once function values are shared); `&s.value`; `s.value.clone()` to move a value out (the read is already a share). What it can now write: `todos.value.add(x)` on a state of a `MutableList` (it changes the list and invalidates nothing, as in Kotlin, where the fix is the same: `mutableStateListOf`).

*Compile time:* none in a program; one generic class body instead of five generic functions per `T`.

### D3. The policy is carried; `mutableStateOf` is two overloads until generic functions are compiled once

The policy is one word of the object and one interface call per write (not per read). It is cheap to carry, so it is carried, with Compose's default.

Written with a default value (`policy: SnapshotMutationPolicy<T> = structuralEqualityPolicy()`), every state type cost a program three instances (`mutableStateOf<T>`, its default's function, `structuralEqualityPolicy<T>`): measured, the todo app showed 13 instances and 222.1 M instructions to `main` from a shell against 224.3 M on `main` the same way. Written as two overloads, the one-argument one naming the policy object itself, it is one instance per type: 7 instances and 218.0 M. Call sites are the same in both forms (`mutableStateOf(0)`, `mutableStateOf(0, neverEqualPolicy<Int>())`, `policy =` by name). The default comes back with `generic-functions-once`, when the function is compiled once anyway. `StructuralEqualityPolicy` is `internal` for this, where Compose's is `private`.

A policy passed as an argument needs its type argument (`neverEqualPolicy<Int>()`): Prism does not infer a type argument from a sibling argument's expected type (the compile-speed principle); Kotlin writes `neverEqualPolicy()`.

### D4. Observation: a record the runtime owns, named by a number (D-024)

Nothing changes in `prism-compose`. An observation record is an entry of the runtime's arena (`observation.rs`), holding the handles of the restart scopes that read it since its last write. A handle is a generation-checked index, not a counted reference: a scope that left its composition is skipped by a write and pruned when the record's list grows, and a write forgets every registration. The state object holds the record's number in an `Observer` property; the object's destruction runs `Observer`'s drop hook, which releases the record.

So there are three kinds of link and none is a counted reference toward a holder: state to record (a number), record to scope (a handle), composition slot or lambda or property to state (a counted share, downward). A state never refers to a composition, a scope or a reader, so no cycle can form through observation. A cycle through a state's *value* (a state holding an object that holds the state) is the program's, and `cycle-reports` names it.

`Observer` is the one struct with a drop hook left under the state library. When stage 7 removes single-owner structs, the record is released by the class's descriptor instead; nothing in this design depends on which.

### D5. `SnapshotStateList<T>` is a class implementing `MutableList<T>`

After `SnapshotStateList.kt`, without the persistent list and the state record: the elements are in one `ArrayList<T>`; every read member registers the read and delegates; every write member checks the pass, delegates and invalidates; `addAll`, `remove`, `removeAll` and `retainAll` invalidate only when the list changed, as Compose's `conditionalUpdate` does. `toList()` and `removeRange` are Compose's own extras. `listIterator` and `subList` are not in Prism's `MutableList` yet, so `SubList` is not ported.

`iterator()` returns a `StateListIterator` (its own file, after the class of that name): it checks the list's structural count on `next()` and `remove()` (`ConcurrentModificationException`), and removes through the list so that readers are told. An `ArrayList` iterator would remove behind the observation's back.

`indexOfFirst`, `count { }`, `filter`, `map` and the rest are no longer members of the state list: they are the collection operators over `Iterable<T>` and `List<T>`, imported from `/prism/collections/...` like for any list (the todo app's model gains `count` and `index_of_first`). They are instances of the collection functions until `generic-functions-once`.

**Cost stated:** a `for` loop over a state list allocates its iterator, one object per loop, where the cursor protocol allocated nothing; and each element costs two interface calls (`hasNext`, `next`) where the old protocol was two direct calls of instances. The frame records measure it (see "Costs and bounds").

### D6. Run-time errors of the state rules: where they are located

`mutableStateOf` and `mutableStateListOf` are functions, annotated `@TrackCaller` as today: `state created during composition outside remember` is located at the program's call.

A write is now a member (`value`'s setter, `add`, `removeAt`, ...), reached through an interface table. *Superseded by D10* (the owner's decision on Open Question 1): `MutableState`'s setter tracks its caller, so `state written during composition` from a write of `value` is located at the program's write, as before this change. A change of a state list is a member of `MutableList`, which does not track its caller in this round, and is located at the check in `snapshot_state_list.prism`.

### D7. `remember`, captures and parameters: what the compiler already does for an object

`remember { mutableStateOf(0) }` keeps a share of the object in its slot and gives a share to the body, as for any class value ("Class Values Given to Composables Are Kept by Reference"). A lambda captures the local by sharing ("Closures the Composition Keeps Capture Class Values by Reference"). A composable takes `State<Int>`, kept by a share and compared by identity (D9). The durability analysis never sees a state: it classifies references and single-owner values, and a state is neither.

`&State<Int>` as a parameter type still parses and still means a borrow of a reference, but a borrow of a `MutableState<Int>` does not convert to a borrow of a `State<Int>` (`E4004`): the fixtures and scenarios drop the `&`, which is Kotlin's signature.

### D8. Fixtures, scenarios and dumps: converted, never deleted

The rules of `kotlin-collections` D13, applied to state:

- **`&State<T>`, `&MutableState<T>`, `&SnapshotStateList<T>` parameters** lose the `&`; the case's intent and expected output stay.
- **A case rejected for a state's single ownership** (`E5001` on a moved state, `E4037` on a state captured from a frame, `E5005`/`E4017` on a value borrowed from a state, `E4003` on a write through a read-only borrow of the value) becomes an accepted program: `// expect: ok`, a `main` that runs what it declares, a `stdout.snap`, under the allocation check, with one comment line saying which rule made it an error before.
- **A case with a struct as the state's value** becomes a data class when its fields are `val`s; where the struct was the point (a drop hook on the value, a `var` field written through the borrow) the case expects `E4048`.
- **A case with a function type as the state's value** expects `E4048`, whose help says that a function value is an object once function values are shared.
- **`update`** becomes a write of the transformed value, with `neverEqualPolicy` where the case relied on invalidating whatever the result.
- **Dumps** are blessed per spec and read. Expected kinds of difference: a state's type is the interface (a word) where it was a struct; a read is an interface call returning a value where it was a call returning a reference plus an access; a write is an interface call; slot dumps name the class; composables taking a state by interface are `skippable` through D9. Any other difference is a finding.
- **Scenarios elsewhere are read, not rewritten**, by one requirement of `compose` ("Scenarios Written Before States Were Objects").

### D9. A plain fix on the way: interface-typed parameters are kept

`compose` says a parameter of "a class, interface, object or data class type" is kept by a share and compared by identity (by `==` for a data class of `val`s). The transform kept classes only. The fix: `is_keepable` and `is_kept_by_share` accept a word (`Any`, `Any?`, which an interface type lowers to); the kept parameter is read back with the word retain. It is compared by the word's `==`: identity for an object whose class declares no `equals` (every state), `equals` otherwise. For a data class with `var` properties reached through an interface this is `==` where the typed rule says identity; see Open Question 2. Its own commit, with a fixture from real source.

*Compile time:* one more test per parameter type.

### D10. Members track their caller: a hidden last argument, bound by the introducer (the second implementer)

**The owner's decision** on Open Question 1: build it now. **Built.** `@TrackCaller` on a member function or a member property of a class or an interface (library only, as every library annotation) marks what the declaration *introduces*: the function, or the getter and the setter of a property, first declared there in its hierarchy. Every override of a marked member tracks its caller whatever it writes, its default accessors included; a mark on an override of a member that does not track changes nothing. So `@TrackCaller override var value: T` in `MutableState` marks the setter, which `MutableState` introduces, and not the getter, which `State` introduces. A member that tracks takes its call's location as its last argument, exactly as a tracked function does (`library-state` D6), and every call passes it: direct, through a class table and through an interface table.

- *Where.* The flag is the ABI's member modifier `tracks_caller` (`prism-abi`, bit 6 of the modifiers' hash byte, `@TrackCaller ` in `prism abi`), read from the syntax in Phase 1. The checker binds it: `member_tracks_caller(id, key)` walks the hierarchy up to the introducer of the function or accessor and reads its mark (`checker/inheritance.rs`); a member call whose member tracks records its path in the file's tracked set (`method_calls.rs`), and so does the body of a member or accessor that tracks (`bodies.rs`). MIR then needs one line: a `Dispatched` callee whose member is tracked is passed `const caller_location` like a `Function` callee (`build/call.rs`). Codegen needed nothing: an indirect call's signature is the MIR call's parameters, and the body's last argument is its location already.
- *Rejected: the location in a static of the runtime*, which the brief recommended. Measured against the bound by reading what Cranelift emits on aarch64: the record's address is two instructions in either form (`adrp` and `add`, or a literal load and the branch over it in the JIT); the static's address is two more and the store one, five a call against the bound of two. A register argument is the two of the address and nothing else, needs no code of its own in tables, and its callee reads it for free. Not exercised by a case: a tracked member reached through a thunk, an override in another form than its introducer's (D9 of `generic-classes`); the thunk is a member body like any other, which the walk marks, but no fixture proves it.
- *Cost.* Run time: two instructions a call of a tracked member (the record's address into the argument register), none for any other call. Compile time: a hierarchy walk per member call and per member body whose receiver is a class or an interface, bounded by the hierarchy's depth (a few map lookups). Measured in "The second implementer".
- *What it would fix on the collections' members* (not applied in this round, as the owner asked): marking `MutableList`'s and `List`'s `get`, `set`, `removeAt`, `add(index, element)` and `subList`-like members would locate `IndexOutOfBoundsException` at the program's line (`execution` "An index error located and reported", `kotlin-collections` group 4), and the state list's changes during a pass at the program's line too. The cost is two instructions on every call of those members, `ArrayList`'s inline `get` path excepted, and every implementation of `MutableList` in a program taking the argument.

### D11. A loop over a state list walks its `ArrayList` (built by the third implementer)

The owner's decision 5 asks that a `for` over a `SnapshotStateList` allocate nothing and make no interface call per element; the owner's decision on D11's open question is that the state list's iterator stays Compose's and the loop does what it does. **Built**, as designed below, with the two deviations named at the end.

- *Declaration.* `@IterationList`, a library-only annotation (`prism_ast::ITERATION_LIST_ANNOTATION`), on one final member function of a final class, with a body, no parameters, no type parameters, not composable, whose written return type is an `ArrayList`: `@IterationList internal fun iterationList(): ArrayList<T> { observeRead(); return items }` in `SnapshotStateList`. A workspace file writing it is `E3002` (with the plain fix that made Phase 1 see the library's annotations on class members at all, its own commit); any other use in the library is `E4029` (`check_iteration_list` in `checker/classes.rs` for members, `check_annotations` for top-level declarations), six cases. The class's record in the type table holds the member's key (`ClassDef::iteration_list`), and its ABI entry the mark (`AbiModifiers::gives_iteration_list`, bit 7 of the modifiers' hash byte, `@IterationList ` in `prism abi`), so an importer knows it.
- *Descriptor.* `prism_object::TypeDescriptor` gains a last field at offset 120, `iteration`: the address of the member's function-table slot, written as a relocation to `<symbol>#slot` exactly as a class table's position is; null in every other descriptor. The descriptor grows from 120 to 128 bytes, so the tables around a class's descriptor move by 8 (`TABLES_OFFSET` 128, `DISPLAY_OFFSET` 136, `CLASS_TABLE_OFFSET` 200) and `OBJECT_LAYOUT_VERSION` goes from 4 to 5. *Rejected: the adapter of the design* (a unit function with a C signature, as the adapters of `Any`'s overrides). Those adapters exist because Rust calls them, with the protected call and a pending error; here generated code calls the entry, so it calls the member as a virtual call does: load the slot, load the code, `call_indirect` with the object, which the caller lends as it lends any member's receiver since `count-optimizer`'s convention change (before it, the call took one more share). An error the member raises unwinds like any call's (`iterationList` is a raise site, `raise::call_raises`), a reload that swaps the member's body is followed through the slot, and no function is generated.
- *Built-ins.* `ArrayListTest` (a `Bool`) becomes `IterationForm` (an `Int`, `iterationForm` in dumps): `0` for an `ArrayList` (its class test, as before), `1` for a reference whose descriptor's entry is set, `2` otherwise, in line. `IterationList` (`iterationList`) calls the entry. Both take `&collection` as the other `ArrayList` built-ins do.
- *Loop.* `lower_array_list_for` builds the forms the collection's static type allows (`Forms`): a class with the member (final, so always that form) takes the third form alone, with no `iterationForm` and no protocol; a value of the class `ArrayList` the first form and the protocol, as before; any interface type all three. The head switches on the form once an iteration, `0` first: on the `ArrayList` path that is one test of the form against zero, the instruction the `Bool` cost, so the `ArrayList` path's code per element is unchanged. The forms, against Compose's `StateListIterator` line by line:

| The third form | `StateListIterator` (Compose's, and the port's) |
|---|---|
| `list = iterationList(&collection)`, once, before the loop, into the iterator's local (the reviewer: the collection's local is never written, see "The reviewer") | `iterator()`: `observeRead()` (Compose's `readable`), then the iterator made with `list = stateList.toList()` |
| `expected = arrayListModifications(&collection)`, once | `private var structure = stateList.structure` |
| `limit = arrayListLength(&collection)`, once | `list.size` (the copy's size, which only the iterator's own `add`/`remove`/`set` refresh) |
| head: `cursor >= limit`, to the exit first | `hasNext() = index < list.size - 1` (`cursor` is `index + 1`) |
| `arrayListNext(&collection, cursor, expected)`, the `ArrayList` form's step in a block of its own (a block both tests reached cost the `ArrayList` path 2 instructions an element, measured): the count's check, then the word at the cursor | `next()`: `validateModification()` (`ConcurrentModificationException`), `validateRange(newIndex, list.size)`, `list[newIndex]` |
| `cursor = cursor + 1` | `index = newIndex` |
| the iterator's local dropped at the loop's end: the list's share released | the iterator and its copy dropped |

`validateRange` cannot fail after the head passed (the cursor is below the size), and while `structure` holds the list itself is the copy, element for element: every change of the length moves the count, and a `set` does not, in which case Compose reads the copy's element and Prism the list's (no snapshots: the one difference that remains, the port's too). The first form is unchanged: `cursor != length` read each iteration, as Java's `ArrayList.Itr.hasNext()`.

- *The owner's question, as decided, and what the code says.* The owner's decision keeps `hasNext()` Compose's, `index < size - 1`, and gave as its reason that a state list made shorter than the cursor ends its loop. Compose's `size` there is `list.size`, the copy the iterator was made with, not the list's current size, which the port read (`stateList.items.length`). Read line by line, Compose's iterator **raises** when the list is made shorter than the cursor in an iteration before the last (the copy's size still lets `hasNext()` pass, and `next()`'s `validateModification()` raises), and **ends without an error** when the list changes in any way during the last iteration (the copy's size ends it). So the port's iterator now holds the copy's size (`size`, refreshed by its `remove()`, as Compose's `list`), the loop's form tests the size read when the loop starts, and the two cases of `compose`, "A Loop Over a State List Ends as Compose's Iterator Does", hold Compose's answers: an element added in the last iteration ends the loop (an `ArrayList` raises), and two elements removed at the second of four raise (an `ArrayList` ends the loop after `2`). This follows the decision's rule (state code does what Compose's sources do; both-compile-different-results is a bug) and departs from its stated example: **a question for the owner** in "Open Questions" (6). Reversible: one line of the iterator and one operand of the form's test.
- *The operators' loops.* `count`, `indexOfFirst`, `forEach` and the other collection operators loop over an `Iterable<T>` (or `List<T>`) receiver, an interface: they take all three forms, and on a state list the third, so no operator needs anything (case `compose/a-loop-over-a-state-list-ends-as-compose-s-iterator-does--an-element-added-in-the-last-iteration` runs `count { }` over one).
- *Reads.* The read is registered once a loop, by the member, where `iterator()` registered it: `compose/a-composable-looping-over-a-state-list-recomposes-when-it-changes` (a `for` over the class and `count { }`, recomposed by an `add` and by a `set`).
- *Hot reload.* The entry is in the class's tables fingerprint (`tables_fingerprint` hashes the member's symbol, and the slot is one of the class's fillers; unit test `the_iteration_entry_is_part_of_the_tables`), so a class that gains, loses or moves the annotation changes its tables, which a reload answers by running `main` again ("A Reload That Changes a Class's Tables Runs main Again"). No reload can see it today: the annotation is the library's only, and a session never reloads a library file.
- *A `ConcurrentModificationException` of a loop over a state list* is now located at the program's `for`, as an `ArrayList`'s is, where it was at the iterator's line in `state_list_iterator.prism` (`compose/a-state-list-changed-while-it-is-iterated`, blessed).

## Costs and bounds

| Bound (a ceiling) | Before | After | |
|---|---|---|---|
| A state read in typed code, machine instructions | 292 | 110 | met (bound: +6) |
| A state write, new value, no reader | 967 | 475 | met (bound: +6) |
| Instances of the state family and the state list in the example apps | 24 (todo), 5 (counter) | 4 (todo: `mutableStateOf` for three types, `mutableStateListOf`), 1 (counter) | **missed**: the factories are generic functions, compiled per type until `generic-functions-once`; no member is instantiated |
| Todo cold start, instructions to `main` (`cold_start_timing`) | 219.2 M | 212.1 M (todo-warm 83.8 M, list 216.5 M, map-set 238.6 M, println 41.7 M) | **missed** by 5.1 M: see below |
| Counter click, frame instructions (allocations) | 67,639 (3) | 66,083 (2) | lighter; one allocation fewer (no `Rc` for the new `Int`) |
| Todo toggle, back to back / paced | 3,947,417 (3) / 3,953,444 (3) | 4,100,518 (3) / 4,106,136 (3) | **missed**: +3.9 % (+5.5 % of the record); see below |
| Todo typing, back to back / paced | 6,484,392 (3) / 6,504,842 (3) | 6,522,360 (4) / 6,525,963 (4) | instructions +0.6 %; **allocations missed**: one more, the loop's iterator (D5) |
| Counter empty click, todo empty click | 9,840 (0), 1,491,654 (0) | 9,840 (0), 1,491,654 (0) | equal |
| Todo resize | 19,526,032 (0) | 19,523,977 (0) | equal (the open miss of `main`, unchanged) |

The "after" column is the library of group 3 as it stands on the branch `state-objects-wip` (see "Status"), measured on 2026-11-20 with `PRISM_ASSERT_TIMING=1`; no record and no bound was edited.

**The toggle frame is heavier by 153,000 instructions**, 153 per item of the 1,000: the frame recomposes `LeftCount`, whose `todos.count { !it.done.value }` was an instance of the state list's own `count` (an index loop over the `ArrayList`, direct calls) and is now the collection operator `Iterable.count` over the list's iterator: two interface calls per element (`hasNext`, `next`), each retaining and releasing its receiver, and inside `next` a call of `validateModification` and of `ArrayList.get` with its bounds check. The state read inside the predicate got cheaper and does not make up for it. Where to take it back, in order of expected yield: `StateListIterator.next` reading the list's array and length directly, as `ArrayListIterator` does (the library, a few lines); `count-optimizer`'s lent receivers (no retain and release around a member call); the index loop of `kotlin-collections` D6 for a class that wraps an `ArrayList`.

**The typing frame allocates once more**: `for (todo in list.items)` in `TodoScreen` makes a `StateListIterator`, where the cursor protocol kept an `Int`. Compose allocates the same iterator. Nothing in the library removes it; a frame-allocated iterator needs escape analysis or `inline` iteration.

**The cold start does not come down as the plan expected.** The plan's figure was 31.1 M for 24 instances. Measured here from a shell, the same binary environment for both: 25 instances cost 224.3 M, 13 cost 222.1 M, 7 cost 218.0 M. So an instance of this size costs about 0.35 to 0.7 M, the whole state family about 6 M, and the todo app's distance to its bound (12 M) is not made of state instances. The remaining 7 instances are 4 state factories, 2 collection operators and `mutableListOf`.

## Status (2026-11-20): where the work stopped, and why

Done and green on the branch: this packet, and D9 as a plain fix (`Keep composable parameters of interface types`; `cargo test --workspace` 6,369 passed, one new fixture).

Written and not merged, on the local branch `state-objects-wip` (one commit on top of the tested head, **not green**): the library of D1 to D5 (`state.prism`, `snapshot_mutation_policy.prism`, `snapshot_state_list.prism`, `state_list_iterator.prism`, the two new files in `prism-library`'s table), the todo model's two imports, the mechanical conversion of D8's first rule (`&` dropped before `State`, `MutableState` and `SnapshotStateList` in 91 files: 85 fixtures and examples, 6 Rust test sources), and the first seven converted cases. With it the precompiled library builds without a warning, both example apps run their sessions with unchanged output under the allocation check, and `fixture_tests` reads 4,210 passed, 43 failed. The other test binaries were not run on it.

The 43, by kind (each is a decision of D8, none a surprise except the last two):

| Kind | Cases | What D8 says |
|---|---|---|
| A struct, a `Composition`, a `Modifier` or a function type as a state's value | 12 | `E4048`, or a data class where the fields are `val`s (`classes/the-settings-form-s-state-holder`, `compilation-and-abi/an-instance-over-a-struct-holding-objects--a-state`) |
| An ownership or borrow error about a state that is now accepted (`E5001`, `E5005`, `field accessed while borrowed`) | 7 | accepted programs, each with its line |
| Keeper cases where the state was the borrowed value (`E5005`) | 2 | the same case over a single-owner struct: the keeper is their point |
| `update`, the state list's own `count` and `indexOfFirst` (imports), a private field of the old struct | 5 | rewritten in Kotlin's form |
| The location of `state written during composition` | 4 | D6 |
| Dumps and reports naming the state's type (`composed-mir`, `mir`, `typed-tree`, slot dumps, a leak report, two error texts) | 11 | bless and read |
| **A reload that changes a remembered state's type argument** | 2 | **a finding: below** |

**Finding: a remembered state whose type argument changes under `--watch` is no longer reset.** `compose/changing-a-remembered-type-resets-that-state-only` and `hot-reload/a-changed-state-type-keeps-old-handles-with-old-code` edit `remember { mutableStateOf(0) }` into a state of a `String`. The slot's type was `MutableState<Int>`, then `MutableState<String>`: two records, so the slot was reset ("State Whose Type Changed Is Reset"). An interface type is a word from MIR on, so both are the slot type `Any`, the old object stays, and the new code reads an `Int` as a `String`: `panic: class cast: String cannot be cast to Int`. The same is true today of any remembered generic class (`remember { ArrayList<Int>() }` edited to `ArrayList<String>()`); state makes it the common case. This must be fixed before the library lands, in the compiler and for every generic class: see Open Question 4. It is the reason the work stopped before group 3 was green.

**Observed, not changed:** the content of `composition { ... }` in a plain function still holds borrows of what it names (`fun show(s: MutableState<Int>): Composition = composition { println(s.value) }` is `E5008`, as it is for any class value today): that is the keeper machinery, which `shared-function-values` removes. A lambda that escapes a function (`fun counter(): () -> Int { val n = mutableStateOf(0); return { n.value += 1; n.value } }`) is accepted.

## The second implementer (2026-11-20)

Started from `state-objects-wip` (4,210 passed and 43 failed in `fixture_tests`, as reported), with the owner's decisions on the five open questions. Commits on the branch, each green (`cargo test --workspace`):

1. **Fingerprint remembered slots and slot contracts by their written types** (Open Question 4, a plain fix on `main`'s library first). The class lowering keeps `remember`'s value type as written after its other type arguments, and a body's argument and result types as written where one names a class or an interface; a remembered value's slot record is keyed, named and fingerprinted by its written type (`<unit>#slot(...)`), and slot contracts and top-level value accessors hash the written types. A receiver over its own type parameters is hashed as lowered, so a class gaining a type parameter keeps its members' contracts (the case `hot-reload/an-override-s-form-changed-...--a-type-parameter-added` showed it). Two cases from real source: `remember { mutableListOf<Int>() }` edited to `String` is reset while a state beside it is kept (it was `class cast: Int cannot be cast to String` without the fix, checked), and a top-level `MutableList<Int>` edited to `String` keeps old code on old values.
2. **Fingerprint closures' contracts by their written types**: the same for a closure's function type and its captures, so the calculation and the handler of the case above report that their captures changed.
3. **Compare kept words by identity, strings and number boxes by value** (Open Question 2). The descriptor of a kept `Any`/`Any?` names `prism_rt_word_identical_at`; a closure's captured word is compared the same way, which makes a closure capturing a state comparable and kept by its handle (`compose/handler-capturing-a-state-handle-is-stable`, which ran `Plus` again on the library before this). Case `compose/a-kept-word-is-compared-by-identity`; the vararg case runs its call with elements again.
4. **The state library as classes**: the first implementer's library with D8's conversions finished. Kept and remembered slots are described by their written type, so slot dumps name `MutableState<String>` as before, without the `&`.
5. **Members track their caller** (D10, Open Question 1). The four location cases: three byte for byte `main`'s, one a column left where `&` was dropped.

**The 43 cases, by kind** (the table of "Status"): struct, `Composition`, `Modifier` or function type as a state's value, 12: `E4048` for 8 (5 function or struct-with-hook or keeper values, 2 `Modifier`, 1 `Composition`), a data class for 2 (the settings form, the instance over a struct holder), the leak report's callback a `fun interface` object (its report now names the model, the state, the callback object and the cycle through them), and the cache test's importer holding its struct in a `var` instead of a state; ownership errors now accepted, 7 (each with the line that made it an error; two that raised `field accessed while borrowed` now print the old value, as Kotlin does); keeper cases, 2 + 2 inline borrowck tests, over a single-owner struct; `update`, the state list's own operators, a private field, 5; the location, 4 (D10); dumps and texts, 11, blessed and read: a state's type is the word, kept parameters are shares and their slots name the written type, `remember<Any, MutableState<Int>>` shows the written type argument, the loop over a state list is Kotlin's protocol, `mutableStateOf(T)` is named with its parameter types since it is overloaded, error texts lose the `&`; the two reload cases, unchanged but for their instance counts (5 and 4 to 1). Inline Rust sources: `exclusivity_tests` (2), `cache_tests` (1), `library_tests` (4: the compose module's signatures, its files, comments on the policies, formatting), `transform_tests` (`K(s: MutableState<Int>)` is skippable, a delta of "Parameters That Can Be Kept"). New cases for the delta's scenarios that had none: 17 under `compose`, and `no_state_member_is_compiled_for_a_program` in `cli_workspace_tests`.

**Measured** (release, `PRISM_ASSERT_TIMING=1`, this branch's head): instances, counter 1 (`mutableStateOf<Int>`), todo 7 (four `mutableStateOf`, `mutableStateListOf`, `Iterable.count`, `Iterable.indexOfFirst`, `mutableListOf`: none a member). `app_frame_timing`: counter click 66,088 (2), -1.23 % of its record, its allocation record rewritten from 3 to 2 (no `Rc` for the new `Int`); todo toggle 4,100,472 / 4,104,644 paced (3), **+5.46 % / +5.56 %, missed** (the loop protocol over the state list in `Iterable.count`, D11); todo typing 6,522,359 / 6,523,866 (**4, missed**: the loop's iterator, D11), -0.13 % / -0.10 % in instructions; empty clicks equal; resize 19,523,866 (0), the open miss of `main`, unchanged. `cold_start_timing`: todo 212.9 M (bound 207 M, the open miss, 218.8 M on `main`), todo-warm 83.8 M, list 216.9 M, map-set 239.4 M, println 41.6 M. `compile_timing` (the whole suite): passed, no shape over a bound in instructions; over in time only, while other processes used 40 to 90 % of the cores, and reported undecided: `string-fields-4096` (count), `objects` (type, mir, borrow, lower), `sealed-whens` and `generic-overrides` (mir); `deep-hierarchies` and `object-expressions`, over in time on the first implementer's run, were within on this one.

**Not done**: D11 (the loop), so the toggle frame and the typing frame's allocation stay missed; task 3.3 (Compose's tests ported beside the library: only the delta's scenarios got cases, several of them Compose's `SnapshotStateListTests` in substance: iteration, removal through the iterator, concurrent modification); the documents of 5.2 and the archive.

## The third implementer (2026-11-20)

Started from `state-objects-library` (`44be019d`, 6,391 passed), with the owner's decision on D11's open question. Rebased on `main` at `2227b362` (the count optimizer's convention change) once D11 was built. Commits, in order:

1. **Reject the library's annotations on class members in workspace files** (a plain fix, its own commit): Phase 1 looked for them on top-level declarations and struct fields only, so `@TrackCaller` on a member (D10) was open to any program. Case `standard-library/annotations-on-class-members-outside-the-bundled-library-rejected`, its scenario in the main spec.
2. **D11, as built** (above), then **the state list's form under lent receivers**: after the rebase a member's receiver is lent, so `iterationList` borrows the collection, the loop drops the collection's share and keeps the list's in that local, and the third form walks the collection's local with the `ArrayList` form's step.
3. **`IllegalStateException` from an `ArrayList` iterator's `remove()` before `next()`** (a plain fix the ported `validateIterator_remove` found: Prism raised `NoSuchElementException`).
4. **Compose's tests (task 3.3)**, below.
5. **The step in a block of its own, and the records**: a step block reached from both tests (the `ArrayList`'s and the state list's) cost the `ArrayList` path 2 instructions an element after the convention change (39.1 against 37.1 in `collection_timing`), so each form has its own step block again; the lighter frames recorded by the rule.

**The two behaviours' cases** (`compose`, "A Loop Over a State List Ends as Compose's Iterator Does"): `--an-element-added-in-the-last-iteration` (a `for` over the class, over a `MutableList` parameter and `count { }` over a state list end after `3`, `4` and `5` without an error; the same edit of an `ArrayList` raises `ConcurrentModificationException`, status 101); `--the-list-made-as-short-as-the-cursor` (two elements removed at the second of four: an `ArrayList` ends after `2`, the state list raises) and `--…-in-a-loop-over-the-class`. Every expected line is read from `java.util.ArrayList.Itr` (`hasNext() = cursor != size`, `next()` checks `modCount` first) and from `StateListIterator` (`hasNext() = index < list.size - 1` over the copy, `next()` calls `validateModification()` first). Plus `compose/a-composable-looping-over-a-state-list-recomposes-when-it-changes`, `mir/a-loop-over-a-state-list-in-mir`, six `standard-library/iteration-list-misused-in-the-library--*` cases, and the unit test of the tables fingerprint.

**Compose's tests ported (task 3.3).** `SnapshotStateListTests.kt` has 66 tests; 25 are ported, as 26 cases `compose/compose-s-state-list-tests--<test>` (`validateIterator_remove` twice: the block on the copy, as the test runs it, and on the state list's own iterator, whose `remove()` after a `remove()` is Compose's `removeAt(-1)`, `IndexOutOfBoundsException`). Skipped, 41: the 23 `validate_subList*` tests and the 8 of `listIterator` (`validateListIterator*`, `validateIterator_previous_remove`, `canReverseUsingIterators`, `canIterateForwards`, `canIterateBackwards`), since Prism's `MutableList` has neither; the 8 of snapshots and threads (`stateListsCanBeSnapshot`, the five `concurrent*`, `modificationAcrossSnapshots`, `currentValueOfTheList`); `canCreateViaLambdaExtension` (the `SnapshotStateList(size) { }` constructor is not ported; other cases write the elements); `canShuffleTheList` (no `shuffle` or random source in the library; `canSortTheList` reverses instead of shuffling). From `SnapshotTests.kt`, the 7 tests of the mutable state that need no snapshot are ported as `compose/compose-s-state-tests--<test>` (creation, a read and a write outside a snapshot with `.value` for `by`, the equality and never-equal policies on a write of the held value, `toString` and its reads over `mutableStateOf` for `mutableIntStateOf`); every other test there takes a snapshot, a thread or a derived state, and is skipped. A read observer is seen as the recomposition a change gives (`readsOf` and `changesOf` have no Prism counterpart without snapshots). What they found, fixed as Compose's sources have it: the state list's `set` of an element equal to the one held changed and invalidated (Compose's `conditionalUpdate` compares the lists), its `toString` registered a read (Compose's reads the record without), and the `ArrayList` iterator's exception (commit 3).

**Measured** (release, `PRISM_ASSERT_TIMING=1`, the final head unless said):

| | branch before (main at `7b19cb1a`) | rebased, before D11 | after |
|---|---|---|---|
| todo toggle, back to back / paced (allocations) | 4,100,532 / 4,106,448 (3) | | 3,712,746 / 3,717,750 (2) |
| todo typing, back to back / paced (allocations) | 6,522,407 / 6,526,100 (4) | | 6,170,690 / 6,175,046 (3) |
| counter click (allocations) | 66,088 (2) | | 65,988 (2) |
| empty clicks, counter / todo | 9,840 / 1,491,654 | | 9,842 / 1,491,656 |
| todo resize (allocations 0) | 19,524,160 | 19,530,001 (one run) | 19,605,088 |
| `for` over an `ArrayList`, an element, through an interface / as `ArrayList` | 35.1 / 35.1 | 37.1 / 37.0 | 37.1 / 37.0 |
| cold start, todo (bound 207 M) | 212.9 M | | 215.5 M (main 217.5 M) |

The records of the toggle (3,888,316, 3 allocations) and the typing frame (6,530,589) are rewritten by the rule, lower, with their reason in `app_frame_timing.rs`: the loops over the state list, the screen's `for` and `LeftCount`'s `count { }`, make no iterator and no interface call an element. **The resize frame is heavier, the open miss of `main` added to**: 19,605,088, **+75,087 (+0.38 %) over the rebased branch before D11** (19,530,001; `main` 19,529,980). Not explained: the `ArrayList` path's code per element is the one before D11 (`collection_timing`, above), and builds that differ in a part of D11 the resize never runs move it by tens of thousands of instructions: without the third form in interface loops at all it read 19,602,296, with the two `Bool` tests of the form (`isArrayList`, `hasIterationList`) 19,597,179, with the state list's test not a raise site unchanged, with a shared step block 19,577,048. What is measured: the third form's setup, a `limit` local and the form's `Int` add a constant per loop over an interface (about 7,000 loops a frame); the rest moves with the function's register allocation. Left for the reviewer: not found within this round.

**Compile time** (`compile_timing`, release, `PRISM_ASSERT_TIMING=1`, the whole suite on the final head): **no shape over a bound in instructions.** Over in time only, while other processes used 1 to 85 % of the cores: `string-fields-4096` and `raise-sites-4096` (count), `sealed-subtypes` and `object-expressions` (`mir`), `closures-kept-past-blocks` and `list-operations-4096` undecided; `string-fields`, `sealed-subtypes` and `object-expressions` were over in time on the earlier implementers' runs too. `list-loops` at 4,096 loops: `lower` 8,210 M and `clif` 13,803 M instructions (x4.6 and x4.0 per x4); `while-loops` and `iterable-loops` x3.9 to x4.3 in every stage. A loop over an interface carries the third form's blocks: the MIR of `fun total(xs: List<Int>)` has 9 blocks more than before D11 (the state list's setup, its test and its step), its IR 89 blocks and 779 lines where the tenth implementer measured 76 and 647 (before the convention change); a loop over the state list class has the third form alone, fewer blocks than the protocol it replaces; a loop over `ArrayList` is unchanged. The todo `screen` unit's own cost was not measured apart (no per-unit figure in `--timings`); its loop over `list.items` is now the third form alone. The checker's cost: one class-record lookup per loop over a class type, one annotation test per member.

**Hot reload**: D11, above (the tables fingerprint). **`PRISM_INJECT=all`** on `vararg-parameters/elements-and-later-parameters--composable` passes on the rebased branch (kept words compared by identity, `fbaa3bd1`).

**Not done**: the documents of 5.2, the archive (5.3), task 4.1's count. The resize frame's figure.

## The reviewer (2026-11-20)

A fresh review, from `main` at `20d82b61`, by probes from real source run under the allocation check, with every entry injected (`--inject-error`, up to 400 entries) and with `PRISM_COUNTS=naive`. Two bugs, each fixed in its own commit with cases:

1. **The state list's changes that did not check the pass** (`Fix the state list's checks of a pass and its unchanged edits`). `remove`, `addAll`, `removeAll` and `retainAll` went through `changed(...)` without `prism_compose_check_write()`: in a composable, `s.remove(1)` changed the list and recomposed the pass's own scope instead of raising `state written during composition`, which the delta requires and which `remove` did before this change. In the same commit, `addAll` of nothing no longer moves the list's structure (an `ArrayList` counts it, as Java's does; Compose's `conditionalUpdate` leaves the list as it was, so a loop over it raised `ConcurrentModificationException` where Compose goes on), and `removeRange` checks its range as the `subList` of Compose's builder does and leaves an empty range alone. Cases `compose/a-state-list-changed-during-a-pass--{remove, add-all, remove-all, retain-all}`, `compose/a-change-that-leaves-a-state-list-as-it-was`; their scenarios in the delta.
2. **A count pair on every loop over an interface** (`Fix a count pair on every loop over an interface`). Since "the state list's form under lent receivers", the third form dropped the collection's local and moved the state list's `ArrayList` into it. A local the loop writes cannot be walked through the lent reference it was given, so every loop over an interface-typed collection, a state list or not, retained its collection when it started, recorded it in the shadow frame and released it when it ended: `fun total(xs: List<Int>)` over an `ArrayList` of two elements ran 131 machine instructions a call before D11, 153 on `main`, 132 with the fix, which puts the list's share in the iterator's local, as D11 was first built, and never writes the collection's local. The `mir` delta says so.

**The resize frame's 75,000 instructions** (attack 9). Measured with the frame's own counter: `c6c67e0b` (before D11) 19,529,949, `61b39a4c` (D11) 19,614,137, `main` 19,604,990, the fix above 19,610,105 (no resize loop walks a lent interface parameter: the measure policies take `&List<NodeMeasurable>`). A probe that counted the instructions of program code by kind of call from the toolkit, nested calls excluded (not committed), put the whole difference in the measure policies' own code: +22.8 M instructions over the session's 908,312 policy calls, 25 a call, the element measurer unchanged. The policies' work is their loops over `measurables`. Then, building variants: growing the descriptor by 8 bytes on `c6c67e0b` moves nothing (19,529,945); dropping the third form from interface loops leaves +64,000; creating the loop's exit block where it was before D11, which makes the MIR of a policy-shaped loop identical to `c6c67e0b`'s but for the form's type (`Int` for `Boolean`) and its constants, moves nothing; the form as a `Byte` adds 30,000. The CLIF of the `ArrayList` path is then the same instruction for instruction, the display's offset aside. So the cost is Cranelift's register allocation and branch layout over the form's `i32` and its constants (`0` for an `ArrayList` where the `Boolean` was `1`), with two more loop-carried values when the third form is built: it moves by 1 to 7 instructions a loop in either direction between shapes (a loop over a lent `List<Int>`: +1; over a borrowed `&List`: -3 to +7). Not waste in the IR, and not removed here; recorded as a `ROADMAP.md` follow-up (a loop's head in the register allocator: the form tested once, before the loop, by duplicating the header per form).

**Attacks that found nothing**: states shared through references, classes, data classes (`==` of two holders of one state is `true`), lists and maps of states, states of a nullable, a list, a state, a `Double` (NaN written over NaN invalidates nothing; `-0.0` over `0.0` does), a `Long`, an enum entry, a data class, the three policies, a state outliving its group and its composition, read in a composition it was not made in, a lambda keeping a state; no leak under injection in any of them. A state list holding objects that hold its owner: the leak report names the program's cycle, and nothing of the composition is in it. Loops over a state list through the class, `MutableList`, `List`, `Iterable`, `Collection`, a nullable, a temporary, nested, with `break`, `continue` and `return`, a reassigned variable, an interface default and a generic class's member, and `filter`, `map`, `sum`, `joinToString`, `forEach`: Compose's results, balanced under injection. A user class over `Iterable` takes the protocol. The iterator's `remove()` twice: Compose's `IndexOutOfBoundsException`. Members tracking their caller: a generic `MutableState` implementation in another file, an override of an open one, written directly, through `MutableState`, through the base class and by a compound assignment: each error located at the program's write (a concrete override of `value`, which would need a thunk, is rejected by the checker today, so that path cannot be built). Kept words: NaN, `-0.0`, a boxed `Long`, an enum entry, `null`, a `Char`, a data class (identity, so it runs again), a remember key of `-0.0`. A reload that changes `MutableState<List<Int>>` to `MutableState<List<String>>` and a state of a state's type argument: both slots reset; the same type written instead of inferred keeps the state. Every reader of a descriptor's layout goes through `prism-object`'s constants. The converted fixtures sampled (an `E5005` and an `E5001` case now accepted, the drop-hook value now `E4048`): each still tests its point, and the accepted programs print what Kotlin prints.

**Found and left** (`ROADMAP.md`): a restart scope stays a reader of a state it stopped reading until that state's next write, so such a write recomposes it once more (the runtime's records forget readers only on a write); a captured local whose type is written and the same local inferred (a lent `&MutableState<Int>`) give different closure contracts, so that edit reports that the closure's captures changed; a `set` during a loop over a state list gives the new element where Compose's iterator reads its copy (D11, no snapshots). Not Kotlin, outside this change: `for (x in a) for (y in b) ...` is a syntax error (a `for` statement as a `for` body or as an `if` branch without braces).

**Task 4.1** is answered by the tables of "Status" and "The second implementer" (the 43 cases by kind, the 91 files whose `&` was dropped); no further count was made.

## Risks / Trade-offs

- **The diagnostic of D6** is worse until members track callers.
- **A loop over a state list allocates** (D5). If the frame records show it, the todo app's screen is where; the fix is not in the library (Compose allocates the same iterator) but in the compiler (`inline-functions`, or an index loop for a class that declares one).
- **Interface dispatch on every read and write.** Measured above: still 2.6 times lighter than the borrow it replaces. `count-optimizer`'s lent parameters remove the retain and release of the receiver around each call.
- **`==` of a boxed `Double` through the policy** is Kotlin's boxed equality (NaN equals NaN), which is what "Kept Numbers Compare as Kotlin's Boxed Values" asks.

## What a reviewer should attack

1. D4: any path on which the runtime could hold a counted reference to a state or a state to a scope; a record released twice or never (an object destroyed during a pass, a state in a top-level value, a reload).
2. D5: every `MutableList` member of the state list against Compose's, for a read that does not register and a write that does not invalidate or does not check the pass; the iterator after `remove()`, after the list changed, on an empty list.
3. D9: a word that is an immediate, a string or `null` kept as a parameter (retain and release must both test the tag), and a restart reading it back.
4. D8's conversions: a case whose intent was lost by dropping `&` or by becoming accepted.
5. D2: a program that relied on a read lending storage that outlives a write (the old "kept for readers") and now reads a share.

## The decisions I am least sure of

- **D6**: shipping the library before member caller tracking. The alternative order (tracking first) delays the prerequisite of `shared-function-values` by a compiler change.
- **D3's two overloads**: a deviation in the declaration for 0.7 M per state type, to be undone later.
- **D9's `==`** for words (Open Question 2).

## Migration Plan

1. The packet. 2. The plain fix of D9. 3. The library (D1 to D5) with the examples and the fixtures of `compose`, `standard-library`, `example-apps`, then the other specs' fixtures and the inline sources of the Rust tests. 4. Dumps blessed per spec and read. 5. Measurements, documents, archive. Nothing is deleted from the compiler.

## Open Questions

*Answered by the owner on 2026-11-20 (see "The second implementer"): 1 built now (D10); 2 identity, except a string and a box of a number; 3 two overloads, as built; 4 fixed first, as plain fixes; 5 a loop over a state list walks its `ArrayList` (D11, designed, not built).*

1. **Member caller tracking before or after archiving.** Recommended: implement `ROADMAP.md`'s "`@TrackCaller` on member functions" as the next change and restore the two scenarios; do not hold `shared-function-values` for it.
2. **How an interface-typed parameter is compared.** The word's `==` (built; a data class of `var`s behind an interface compares by `equals`) or identity always (Compose's strong skipping for an unstable type; a string or a boxed number behind `Any` then never skips). Recommended: identity for a word whose object is not a string or a box, decided in the runtime's word comparison used for kept slots; one function, reversible.
3. **Whether `mutableStateOf` gets its default value back now** at 0.7 M per state type. Recommended: no; with `generic-functions-once`.
4. **How a reload sees that a remembered value's type argument changed** (the finding in "Status"). Options: (a) the slot record of a `remember` carries a fingerprint of the value's source type, type arguments included, computed where the typed tree is lowered (one hash per `remember`, no run-time cost outside a reload), so a changed type argument resets that slot, as the spec says; (b) a reload that changes the type of any remembered value runs `main` again, as a layout change does; (c) accept the class-cast error. Recommended: (a), as its own plain-fix-sized change before group 3 lands; (b) loses the state the spec promises to keep; (c) turns an edit into a crash.
5. **The toggle frame's 3.9 %** ("Costs and bounds"). Recommended: the direct read in `StateListIterator.next` first, measured; if the frame is still over its record, hold group 3 until `count-optimizer`'s lent receivers land and measure again, rather than recording a heavier frame.
6. **Which size a state list's `hasNext()` compares the index with** (the third implementer, D11). The owner's decision kept Compose's `index < size - 1` and gave as its reason that a state list made shorter than the cursor ends its loop; in Compose's source `size` is the size of the copy the iterator was made with, so that edit raises there, and a change in the last iteration ends the loop. Built: Compose's reading (the size when the loop started), with a case for each behaviour against an `ArrayList`'s. The alternative, the list's current size as the port read it, ends the loop on the shorter list and raises on an element added in the last iteration: it matches neither Compose nor Kotlin's `ArrayList` in every case. Recommended: keep Compose's. Reversible: one line of `StateListIterator` and one operand of the form's head.
