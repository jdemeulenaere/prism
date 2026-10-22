# Design: library-state

## Context

See `proposal.md`. Sixth packet of C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21). The user's direction: "I just want `MutableState` to be in a pure separate library that the compiler isn't aware of" — "`MutableState`/`State`/`mutableStateOf` become ordinary Prism in `/prism/compose/runtime`, with no compiler knowledge (no state places, state versions, intrinsic state handles or state-specific checks). Observation goes through the compose runtime's ordinary entry points, as Compose's snapshot state does." Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990`, plus every earlier C9 packet. `composable-arguments-outlive` removes weak references, versions, capture functions and `WeakReference` and modifies `standard-library`'s state declarations and "Intrinsic Structs", which this packet rewrites or removes; the implementer re-bases on the landed text.

**Reconciliation (apply, 2026-10-22).** Re-based on the main specs after `composable-arguments-outlive` was archived (`78d0b6e1`). The MODIFIED blocks were copied again from the main text: standard-library "Library Annotations" (its keeper scenario lost `attached`), execution "Live Runtime Objects Are Reported" (its handler scenario keeps a value for a group) and the execution requirement the packet named "State Errors Are Runtime Errors at the Access", whose main name is "State Errors End the Program Where They Happen" (its scenario "Location of a write during composition" kept, the creation scenario added beside it). code-generation "Intrinsic State Handles Travel as Words" is now "State Objects Travel as Words". A sweep of the main specs for in-place changes of a state's value, cells, retirement and intrinsic structs found requirements the packet had left out, now in its deltas: compose "Every Restartable Composable Can Skip" and "A Scope Restarted Alone Finds Its Arguments Alive" and references "Arguments Reached Through an Rc Keep a Share" (their lists become `mutableStateListOf`), ui "A Removed Item's Handlers Never Reach Its Freed State" (likewise) and "Handlers Run Outside Composition" (no retirement), compose "Hooks of Values a Composition Releases Run After the Pass" (a state no composition read drops its value when the pass releases it, so `drop held` comes before `removed`), "State Whose Type Is Unchanged Survives a Reload" and "State Whose Type Changed Is Reset" (no cells), standard-library "Writable Intrinsic Properties" (removed with `intrinsic var`), and example-apps "The Todo App Adds Items From Its Text Field", "The Examples Hoist Their State" and "Hot Reload Keeps the Apps' State" (the items in a `SnapshotStateList<Rc<Todo>>`, no cells). The scenarios of removed requirements that still hold move to remaining ones, keeping their names and fixtures: "State declarations are imported", "Assigning the value of a read-only handle" (`E4003`, no setter) and "A state of an Int is not Copy" join standard-library "The State Library". Packet 5 left the states compiler-known as this packet expects (`checker/state.rs`, `build/state.rs`, `StateOperation`, cells with flags and retirement, the intrinsic catalog), without weak handles or versions. Every file and function the tasks name exists as named.

**Dependencies.** Needs `struct-field-defaults` (the observation field's default), `mutable-fields-through-references` (writing `stored` through `&State<T>`; getters handing their accesses to callers, D5; copy reads ending at once, D6), `writable-extension-properties` (`MutableState<T>.value`'s setter) and `composable-arguments-outlive` (nothing captures states weakly; no state versions).

Current state:

- `State<T>`, `MutableState<T>` and `WeakReference<T>` are intrinsic structs (standard-library "Intrinsic Structs"); `mutableStateOf`, `value` (`intrinsic val`/`intrinsic var`), `update`, `weak` and `get` are intrinsics (after `composable-arguments-outlive`, `weak`, `get` and `WeakReference` are gone).
- The type checker types `s.value` by its own rule (`crates/prism-typechecker/src/checker/state.rs`): a copy for `Copy` values, a state place otherwise; `E4031` for writes in composable contexts, `E4032` for `mutableStateOf` outside `remember`, `E4017` for moving or compound-assigning a non-`Copy` value; `&MutableState<T>` converts to `&State<T>` and lookups fall back to `State` (type-system).
- The MIR lowers state operations to compose runtime calls and, outside composable contexts, brackets borrows of a state's value with flags (`crates/prism-mir/src/build/state.rs`); code generation passes state objects as one word.
- The compose runtime stores each value in a cell with a generational handle, reader registrations, a version, a borrow flag, and retirement: a dropped state's cell is freed after the next pass (`crates/prism-compose/src/state.rs`).

## Goals / Non-Goals

**Goals:**
- State as ordinary Prism, with Compose's API (`mutableStateOf`, `value`, `State<T>`, `MutableState<T>`, `mutableStateListOf`), and the same observable behaviour: reads register their restart scope, writes invalidate readers unless equal, writes during a pass and unremembered creation are errors at the program's call.
- The compiler keeps no knowledge of state: two generic library annotations and one generic intrinsic are the only additions.
- Fewer allocations: a state's value lives in its struct.

**Non-Goals:**
- Snapshots, multi-threaded state, `derivedStateOf`, `CompositionLocal`, delegated properties (`by`).
- Static errors for writes in composable contexts and unremembered state (Compose has neither; a lint could come later).
- A state-based text field.

## Decisions

### D1. State is ordinary Prism (user direction 2026-10-21)

`/prism/compose/runtime` declares, in Prism:

```
public struct State<T> {
    private var stored: Rc<T>
    private val observer: Observer = Observer(prism_compose_observable_create())
}
operator mut fun <T> State<T>.drop() { keepForReaders(stored.clone(), observer.word) }
public struct MutableState<T> { @Embedded private val state: State<T> }

@TrackCaller public fun <T> mutableStateOf(value: T): MutableState<T>
@ObservableRead public val <T> State<T>.value: &T get()   // registers the read, lends the contents of `stored`
@ObservableRead public var <T> MutableState<T>.value: &T get() set(value)
@TrackCaller public fun <T> MutableState<T>.update(transform: (&T) -> T)
```

`Observer` is a private struct of the file holding the runtime's record word, with a drop hook that releases the record. The value is held through an `Rc` so that each write gives it new storage and the replaced value can be kept alive for the composition's readers (D13); `State`'s drop hook hands its current value to them the same way. `State<T>` and `MutableState<T>` are move-only (a struct with a non-`Copy` field), invariant, and compare by `==` structurally, which includes their observation records, distinct for distinct states, so two states are equal only when they are the same state, as today's identity comparison.

**Compile-time cost.** None in the compiler; the library's generic bodies are instantiated per value type used, as any generic library code.

### D2. Reads register the current scope and lend the value (user direction 2026-10-21 for observation through ordinary entry points; the shape autonomous)

`State<T>.value`'s getter calls `prism_compose_observable_read(observer.word)`, which registers the innermost restart scope of the running pass as a reader (once per record and scope, as today) and does nothing outside a pass, then returns a borrow of `stored`'s contents. The borrow through the guarded field `stored` hands its access to the caller (`mutable-fields-through-references` D5): it lasts to the end of the caller's statement, or of the block of the `val` the read initializes, and a `Copy` value copied out ends it at once (D6). So `count.value + 1`, `for (t in todos.value)` and `println(name.value?.length ?: 0)` read as today, and a conflicting write while the value is borrowed is `field accessed while borrowed` instead of `state accessed while borrowed`.

### D3. Writes invalidate readers unless the value is equal (autonomous)

`MutableState<T>.value`'s setter checks that no pass runs (`prism_compose_in_pass()`; otherwise `state written during composition`, D6), compares the new value with `stored` through `structurallyEqual` (D5), and when they differ hands the current share to `keepForReaders` (D13), writes `stored = Rc(value)` (an exclusive access to a guarded field; new storage, so every reference to the old value differs by address) and calls `prism_compose_observable_write(observer.word)`, which invalidates the readers and forgets them. An equal value is dropped and invalidates nothing. `update(transform)` calls `transform(&stored)` and writes the result as the setter does, invalidating its readers whatever it returns (as `update` does today). A compound assignment `count.value += 1` is a getter read and a setter call (`writable-extension-properties` D4).

A state's value is no longer changed in place through `value`: the getter lends it shared, so `todos.value.add(x)` is `E4003`, the error of any getter that lends (its message says that the getter of `value` lends it shared, its help suggests a new value through the setter; the compiler cannot name `mutableStateListOf`). A `var` field of the value stays writable through the lent borrow, as through any reference, without invalidating the readers, as in Kotlin. Lists that change in place are `SnapshotStateList<T>` (D4); other values are replaced (`s.value = next`) or updated (`s.update { ... }`).

Rejected:
- **A mutable getter** (`s.value.add(x)` taking an exclusive access and invalidating): Kotlin has no such accessor; Compose itself does not observe in-place changes of a state's object, and recommends `mutableStateListOf`.
- **Keeping `update(transform: (T) -> T)`** (moving the value out and back): a field cannot be left empty while `transform` runs, which today's cell allowed.

### D4. `mutableStateListOf` and `SnapshotStateList<T>` (autonomous)

Compose's observable list joins the library: `mutableStateListOf<T>(vararg elements: T): SnapshotStateList<T>`, a struct holding a private `var` list and an `Observer`, with reads registering (`size`, `isEmpty`, `operator get`, `indexOfFirst`, `count`, the cursor protocol of `for`, and `toList(): &List<T>` lending the whole list) and changes invalidating (`add`, `removeAt`, `remove`, `clear`, `operator set`), each written in Prism over the list's own members. Changes during a pass are `state written during composition`.

Rejected: **only replacement** (`items.value = items.value.plus(x)`): a copy of the list per change, and Compose's own answer is the observable list.

*As implemented (apply).* `isEmpty()` is a function, as on `List<T>`; `set(index, element)` has a shared receiver, as every change of the list has, and since the review it is an `operator` (D15), so `list[i] = x` works on a list held by a `val` or a composition; `remove(element: &T)` compares with `structurallyEqual`. The library writes its searches as loops over its own list, so `/prism/compose/runtime` imports only `/prism/core`. An element a cursor loop over a state list binds is a borrow returned by `next`, never durable (the list changes in place): `E4037` labels it and suggests `List<Rc<T>>`, as the todo app's `SnapshotStateList<Rc<Todo>>` does.

### D5. `structurallyEqual`, a generic equality intrinsic (autonomous)

Type parameters have no equality until traits exist (type-system: "type parameters have no equality ... until traits exist", probed). `/prism/core` gains `public intrinsic fun <T> structurallyEqual(a: &T, b: &T): Bool`: per instance, `T`'s equality (its `equals` operator, or structural equality of structs, enums, nullables, lists and boxes, or the contents of shares), and for function values their closure code and captures as kept closures compare; `false` for a type without equality. Its body is the equality glue code generation already makes per type.

Rejected: **`==` on type parameters**: a generic body would compile against types that have no equality, an error found per instance, against "checked once at the declaration".

### D6. Run-time state errors at the program's call: `@TrackCaller` (autonomous)

`state written during composition` (a setter, `update` or a state list change while a pass runs) and `state created during composition outside remember` (`mutableStateOf` while a pass runs outside a `remember` calculation and outside a top-level value's initializer, `prism_compose_in_remember()`) are run-time errors raised by the library. To keep today's locations (the program's `s.value = 0`, not the library's line), the library annotates these functions and accessors `@TrackCaller`, a library annotation after Rust's `#[track_caller]`: an annotated function receives its call's location as a hidden argument, and every located run-time error raised in its body (its externals' errors and its fields' access conflicts) is reported at that location; a call from one annotated function to another passes the location on.

**Compile-time cost.** One hidden argument per call of an annotated function, decided from the callee's ABI entry (the annotation is in the ABI). **Run-time cost.** One word per such call.

*As implemented (apply).* The hidden argument is the address of a static caller location record of the calling unit (the file name's address and length, the line and the column, `prism_runtime::CallerLocation`), defined once per line and column; the MIR builder appends it to every call of an annotated callee as the constant `caller_location` (an `Int` word), and an annotated body's last argument receives it (`Body::caller_location`), so a body forwards its own record to the annotated functions it calls and its located errors (`prism_rt_panic`, the located list operations, field access conflicts) read the record instead of their own span. An annotated *external* takes the record as a last pointer argument, so the library raises its errors through two located entries, `prism_compose_check_write` and `prism_compose_check_create`, rather than through `prism_compose_in_pass`/`_in_remember` and a separate error entry: one runtime call per write or creation either way. A property's annotation applies to its getter and setter. A composable cannot be annotated (`E4029`): the compose transform rewrites its calls.

Rejected: **errors at the library's line**: every state error would point into `library/prism/compose/runtime.prism`.

### D7. `&MutableState<T>` converts to `&State<T>` through `@Embedded` (autonomous)

The conversion and lookup fallback that type-system states for state handles become a library annotation on a struct field, `@Embedded` (Go's embedded fields): a borrow of a struct (or an argument of the struct's type borrowed implicitly) converts to a borrow of its embedded field where the field's type is expected, and a member or extension looked up on the struct and not found continues on the embedded field's type. At most one field per struct is embedded; it must be a `val` field; the annotation is library-only (`E3002` in workspace files, `E4029` when misused). Type arguments are solved through the conversion as through today's. So `fun show(s: &State<Int>)` takes a `MutableState<Int>`, and `State<T>`'s extensions apply to `MutableState<T>`, with no rule naming either type.

Rejected:
- **Removing `State<T>`** until traits exist: every composable taking `&State<T>` (Compose's read-only view) would take `&MutableState<T>`, against Compose's API, and dozens of scenarios would change.
- **Keeping the state-specific conversion**: against the user's direction.

**Compile-time cost.** One more conversion test where a borrow's referent type differs; one more lookup step after a miss.

*As implemented (apply).* The conversion is an adjustment of the type checker's argument and reference coercions that builds a borrow of the field (`&(*r).state`, or `&m.state` for an argument borrowed implicitly), so later stages see an ordinary field borrow and no layout assumption is made; inference matches an argument against its parameter through the embedded field's type; a method, extension or property lookup that misses on the struct continues on the field's type, the receiver projected to the field. One level is followed. The embedded field's index is recorded in the struct's ABI entry and definition (covered by the hash, printed `@Embedded` by `prism abi`) and in the type table, where only the type checker reads it.

### D8. The compiler forgets state (user direction 2026-10-21)

Removed: the intrinsic structs `State` and `MutableState` (and with them the intrinsic-struct catalog and `intrinsic struct` declarations, which have no entry left), `intrinsic var` (no writable intrinsic property remains), state places (`ExpressionKind::StatePlace`), `BuiltinFunction::State*`, `checker/state.rs`, state flags and guards in MIR (`build/state.rs`), state operations and handles in code generation, cell records, retirement glue, and the runtime's cells, flags, versions and deferred frees. `E4031` and `E4032` are retired (do not reuse), and the state clauses of `E4017`, `E4029`, `E5006` and `E5008` go. `remember` and `key` stay compiler-known (they are the composition protocol, not state).

### D9. Observation records (autonomous)

`crates/prism-compose/src/state.rs` becomes a table of observation records: per record, its reader scopes (registered once per scope, forgotten on write or when the scope leaves its composition), behind a generational word so that a stale word is a runtime misuse rather than a wrong record. `prism_compose_observable_create`, `_read`, `_write` and `_release` (the drop hook's call) are its entry points. Releasing a record forgets its readers at once: nothing can read a dropped state (its owner dropped it; `composable-arguments-outlive` keeps every holder of a reference alive), so no deferral is needed. The allocation check reports live observation records where it reported state cells.

### D10. System invariant 6 (user direction 2026-10-21)

The invariant's text "state objects (`MutableState<T>`) owned like any value, whose contents live in runtime cells that never move. Generational state handles MUST remain an implementation detail of the runtime and of the closures the composition keeps" becomes "state objects (`MutableState<T>`), ordinary library values owned like any value, whose observation the compose runtime keeps". Its scenario "State owned by data" holds unchanged. AGENTS.md §2 and `openspec/config.yaml` follow.

### D11. Hot reload (autonomous)

A remembered state is a remembered value of a library struct type; its slot's type fingerprint covers `State<T>`'s fields, so a state survives a reload exactly when its value type is unchanged, as today, and a reset computes it again in new storage (`composable-arguments-outlive` D9). The library's own bodies are not reloaded unless the library changes.

### D12. Costs (autonomous summary)

- **Compile time.** Less: no state rules, no flags, no state operations; library generics instantiated per value type. The shapes `state-accesses` and `guarded-state-accesses` are replaced by `library-state-uses` (reads, writes and compound assignments of states of `Int`, `String` and a list type in composables and handlers).
- **Run time.** A read: the getter call, one runtime call, and the access of the guarded field. A write: the setter call, the in-pass check, the equality test, an access and the invalidation. No cell allocation per state. Measured with the 1,000-item sessions and `crates/prism-compose/tests/runtime_timing.rs` against today's numbers.

*As measured (apply, 2026-10-22, release builds of `78d0b6e1` before and of this change after, same machine, back to back).* Twenty million reads of a `MutableState<Int>` outside a pass: 3.5 ns each before, 15 ns after (the getter's runtime call, its location record and the guarded field's access); twenty million writes of distinct values: 14.5 ns before, 50 ns after, with one allocation per write (the new `Rc`), as predicted. In the apps, a counter click allocates 5 times per frame against 4 (the `Rc`), a keystroke in the 1,000-item todo app 4 against 5 (the text field's clone is gone) and a toggle 13 against 12; frames that change nothing allocate nothing and live allocations stay constant, as before. Back-to-back typing recomposes in 0.20 ms against 0.18 ms and a toggle in 0.020 ms against 0.010 ms; the paced sessions of `app_frame_timing` are dominated by the core clocking down between inputs (the display list, native code this change does not touch, measured 0.72 ms paced against 0.10 ms back to back), so their typing median (2.1 ms against the 2 ms target, 0.6 ms before) and the cold first frame (51 to 53 ms against 50 ms, 46 ms before) missed on this machine. Measuring kept values showed two allocations per write the design did not predict, a vector of the compositions a value waits for and one of the values a pass releases; the first composition is now held inline and the second vector reused. `many_readers_of_one_state` registers a reader in 14 ns (16 to 18 ns before). `compile_timing` passes with `PRISM_ASSERT_TIMING=1`; `library-state-uses` grows `borrow` x4.46 per x4 and `compose` x4.8 to x5.8 at 4,096 uses (a follow-up).

### D13. A state's value stays valid until its readers recompose: `@ObservableRead` (revised 2026-10-22 at the orchestrator's request; autonomous)

*Why.* After `composable-arguments-outlive`, a borrow returned by a call is not durable, so `Text(name.value)` and `TextField(value = draft.value, ...)`, the most common lines of Compose code, would need a clone per pass. The guarantee they need is the one Compose's snapshots give: a value read during composition stays valid until the composables that read it have recomposed.

**The annotation.** `@ObservableRead`, a library-only annotation (`E3002` in workspace files) on a function or property getter returning a borrow, states: "the borrow this call returns stays valid at least until every composition whose scopes registered the read has ended a later pass, and the value it points at gets a new address whenever it changes". The compiler treats the result of a call of such a function (from its ABI entry) as a durable root for composable arguments and kept closures' captures (`composable-arguments-outlive` D2), whatever its receiver; the steps below it follow D2 (a `var` field still ends durability). The compiler knows the annotation, never the state types. Plain `var` fields and getters without the annotation keep `E4037` and its help.

**The library's side.** `State<T>` holds its value as `Rc<T>`. Before a write replaces it, the setter (and `update`, and `State`'s drop hook) calls `keepForReaders(stored.clone(), observer.word)`, a generic intrinsic of `/prism/compose/runtime` (composition protocol, as `remember` is; lowered to a compose runtime call with the value and its drop glue): when the record has readers, the runtime keeps the share until each composition those readers belong to has ended its next pass (or is disposed), then drops it; with no reader, it drops it at once. Readers are registered only during passes and forgotten on each write, so "the record has readers" is exactly "a composition may hold a reference into this value". The write then puts the new value in a new `Rc`, so the old and new values never share an address.

**Soundness.**
- *Skipped children.* A caller that read the state is a reader and is invalidated by the write; in the next pass it reruns and passes the new value's address, which differs from the kept one, so children compare different and run again (no stale UI); an equal write changes nothing and children keep skipping correctly.
- *Restart alone.* A child keeping a pointer into the old value restarts alone only when its ancestors are valid, but the reader ancestor that gave it the pointer was invalidated by the write, and invalid scopes recompose in tree order, so the ancestor runs first and passes the new address or removes the child.
- *Events between a write and the pass.* No pass is needed before the next event: the old value is kept until the readers' compositions have passed, so a handler of a child not yet recomposed reads (or writes the `var` fields of) the old value, which is alive, as a Compose handler sees its snapshot. Writes through such a handler to the old value's own fields are not seen by the new value; values that must be shared across writes are `Rc` items, as the todo list's are.
- *Several writes before a pass.* The first write after a read keeps the old value; later writes find no reader (they were forgotten) and drop the values they replace at once, which no composition saw, so memory stays bounded by one kept value per state and pass.
- *Several compositions.* The kept value waits for every composition whose scopes read it, each of which recomposes its readers in its next pass.
- *Dropped states.* A state dropped while read (its item removed) hands its value to the readers the same way, so children removed in the same pass never point at freed memory.
- *Hot reload.* A kept value keeps its drop glue (old modules stay mapped); a reset state is a new state with new storage (`composable-arguments-outlive` D9).
- *Outside passes.* Borrows of the value in handlers and plain code still hold the guarded field's access (`mutable-fields-through-references`), so a write while one is held is `field accessed while borrowed`.

**Compile-time cost.** One ABI flag per call. **Run-time cost.** One allocation per write (the new `Rc`, as Compose allocates a state record per write); one runtime entry per write and drop, keeping a share only when the state has readers; kept shares freed at the end of the next pass of their compositions.

Rejected:
- **A clone at each call** (`Text(name.value.clone())`): a copy per pass for the most common line.
- **Making every call result durable when its inputs are**: unsound for getters of plain `var` fields (`composable-arguments-outlive` D2).
- **Deferring every replaced value to the next pass, read or not**: unbounded memory for loops writing a state outside composition.

### D14. A `Copy` property read into a binding is a copy (autonomous, found while applying)

`val id = nextId.value` bound a `&Int` lent by the getter, holding the access to `stored` for the binding's block, so the todo app's `nextId.value = id + 1` stopped with `field accessed while borrowed`. A Kotlin property read gives a value. So an unannotated `val` or `var` initialized by an extension property read whose type is `&T`, `T` `Copy`, binds a copy of the value (`T`), and the getter's access ends with the copy; other reads, and every non-`Copy` value, keep the borrow. It is a rule of property reads, naming no state type.

Rejected: **leaving the borrow** (a `Copy` state value read into a local would hold the state against every later write in the block), and **copying every `&T` call result bound by `val`** (functions returning `&Int` keep returning a reference). **Compile-time cost.** One type test per unannotated binding.

*Plain fix found while applying.* A call whose result may hold a borrow and whose receiver is reached through a guarded `var` field ended the receiver's access with the statement even when a `val` held the result (`val v = a.b.first`), so a use of `v` was `E5006`; the receiver's access now lasts as long as the binding, as the call's own does (references, "Returned Borrows Hand Their Accesses to the Caller", scenario "A receiver reached through a guarded field holds its access with the result").

### D15. `set` operators may have a shared receiver (review, autonomous)

`list[i] = v` on a `SnapshotStateList` needs the indexed-assignment convention, which required a `mut` `set` (`operator-conventions`), and a state list is held by a `val` or a composition. A type that changes through its `var` fields is written through any reference, as Kotlin writes through any reference, so `set`, like `get` and `next`, may now take a shared receiver; only a consuming `set` is `E4035`. `SnapshotStateList<T>.set` is an `operator`. The operators spec's scenario "set needs a mutable receiver" becomes "set does not consume its receiver", beside a new "A shared set writes through a val".

Rejected: keeping the plain function `list.set(i, v)` (unlike Kotlin and Compose); a separate convention for shared writes. **Compile-time cost.** None: one receiver-mode test per declaration, as before.

### D16. A replaced value is dropped after the write (review, autonomous)

`State<T>.replace` assigned `stored = Rc(value)`, which drops the old share under the exclusive access the write holds (`mutable-fields-through-references`), so a drop hook of the old value that read its own state (through a top-level value) ended the program with `field accessed while borrowed`, and one that wrote it too. The library now takes a share of the old value first, assigns the new one (the old count stays above zero, so nothing is dropped under the access), then hands the old share to `keepForReaders`, which keeps it for the readers or drops it at once, outside any access, before the readers are invalidated. A hook so sees the new value and may write the state, whose nested write replaces the value again (compose, "A Replaced Value Is Dropped After the Write"). `update` goes through the same `replace`; `State`'s own drop hook was already outside any access to its fields.

Rejected: keeping the run-time error (safe, but a Kotlin property write never fails this way); dropping the old value before storing the new one (a hook would see freed storage).

## Review (2026-10-22)

A fresh review probed the change with `.prism` programs under `--check-allocations` and headless sessions with `dump recompositions`: observable reads given to children that skip or restart alone while handlers write once or several times per event; values kept for two compositions, for a composition disposed mid-keep and for one that never runs another pass; a state dropped while read (its item removed, its holder's `var` field replaced, a state moved out of a list during a pass); hot reload resetting a read state; a runtime error mid-pass under `--watch`; `mutableStateListOf` element writes while rows hold their elements; generic holders of states; and the located errors of `@TrackCaller` (writes and creation during a pass, list writes during a pass, conflicts while iterating, an index out of range). Every kept value was freed exactly once and never early. `grep` finds no knowledge of `State`, `MutableState` or `SnapshotStateList` in the compiler crates. It fixed:

- **A use after free through a returned composition** (plain fix, references "Returned Borrows Hand Their Accesses to the Caller"): a function building a composition whose content captured a borrow through a guarded field (an observable read outside a pass, or `&b.items[0]`) and returning it ended the field's access when it returned, so a later write freed what the composition showed. A body returning a keeper now hands its accesses to its caller, as one returning a reference does.
- **`s[i] += 1` on a state list** (plain fix, references "Copy Reads and Assigned Values End Their Accesses Early"): an argument holding no borrow but computed from a call that lends one (`set(i, get(i) + 1)`) kept the access the call handed over until after the call, so `set` conflicted with it.
- **A drop hook reading or writing its own state** (D16).
- **`list[i] = v`** (D15).
- **The layout of a block getter beside a setter** (formatting): `prism fmt` put the getter's closing brace at the start of a line above the indented setter; a block getter beside a setter now goes on its own line, indented as the setter, as Kotlin writes both.

**Performance** (release builds of `78d0b6e1` and of this change side by side, interleaved runs, on a machine whose other load could not be stopped):

- *Paced typing* was not slowed by this change as recorded: the pre-change build measures a paced typing median of 1.9 ms against 2.07 ms on the same machine, interleaved (0.6 ms in the earlier record came from a quieter machine). Back to back, typing recomposes in 0.170 ms before against 0.187 ms with the packet as implemented: the screen's loop over 1,000 items through the state list's cursor protocol (`hasNext` and `next` calls, each with field accesses) and a getter call per row. Caching the list's length in a `Copy` field (no access in `hasNext`) and the faster reads below bring it to +4% (0.208 against 0.216 ms in a busier run).
- *A read* cost four runtime calls of the access stack, two calls through the function table (the `MutableState` getter called `State`'s) and a thread-local lookup of the observation record; *a write* an allocation, three accesses, the equality glue, two runtime calls looking up the record and one more for the keep. The `MutableState` getter now reads the embedded state's fields itself, and outside a pass the read, write and creation checks return after one load of a process-wide count of running passes: 20 million reads take 8 ns each (13 ns before the review, 4 ns before the change); writes stay at 42 ns (14 ns before the change), dominated by the new `Rc` (a third of the time) and the accesses (a fifth).
- *The cold first frame* grew from 46 to 51.5 ms with the packet as implemented, all of it compilation (`--timings`: front end +1.8 ms, code generation +2.8 ms; the first frame itself is unchanged): the state library's code is compiled per value type, 56 more functions for the todo app's four state types and one state list, where intrinsic states needed none. The review removed the functions that bought nothing: the instance of a field default per type (`Observer`'s, now constructed explicitly), `write` (folded into the setter), the equality glue a kept value's record carried (`keepForReaders` records only drop glue now) and the clone glue of every `Rc` type (a share's clone is now four instructions in place): 62 instance functions became 44, and the cold first frame is 51.3 ms against 46.1 ms. The rest is the code the state library really needs per type; ROADMAP follow-ups record sharing instances across types of one layout and Phase 2's parallel code generation.

**Checks at archive.** `cargo test --workspace`, fmt and clippy clean; the examples check, format and run (headless UI entries with empty stderr). `app_frame_timing` (release, with other processes using two cores): cold first frame 49.3 ms (met), warm 5.4 ms, toggle recomposition median 0.264 ms (met), typing recomposition median 2.15 ms and the toggle and typing frame p99 missed, as at the previous archive. `compile_timing` passed with `PRISM_ASSERT_TIMING=1` on its second run (the first flagged lexing and type-checking shapes this change does not touch); `library-state-uses` grows `compose` ×4.9 to ×6.0 per ×4 (a follow-up). `runtime_timing` passed.

## Risks / Trade-offs

- **[Writes in composable contexts become run-time errors]** → `E4031` caught `count.value += 1` in a composable body at compile time; now it is `state written during composition` when it runs. Compose reports neither statically.
- **[In-place changes of a state's value]** → `todos.value.add(x)` is `E4003`; the help names `mutableStateListOf`. Any program changing a state's list in place migrates.
- **[Kept old values]** → a state read during composition keeps its previous value alive until its readers' compositions have passed (D13): at most one per state and pass.
- **[Three library annotations]** → `@Embedded`, `@TrackCaller` and `@ObservableRead` are library-only for now; making them available to programs is a separate decision.

## Migration Plan

**BREAKING**: `s.value.add(x)` and other in-place changes of a state's value (`mutableStateListOf`, `update`); `E4031`/`E4032` cases become run-time errors; `update`'s transform borrows its argument (`count.update { it * it }` still works, `it` being `&Int`); `intrinsic struct` and `intrinsic var` are no longer accepted in the library. The todo app's `TodoList.items` becomes a `SnapshotStateList<Rc<Todo>>`.

## Open Questions

None for the user beyond the recorded decisions.
