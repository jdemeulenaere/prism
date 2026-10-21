# Design: library-state

## Context

See `proposal.md`. Seventh packet of C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21). The user's direction: "I just want `MutableState` to be in a pure separate library that the compiler isn't aware of" — "`MutableState`/`State`/`mutableStateOf` become ordinary Prism in `/prism/compose/runtime`, with no compiler knowledge (no state places, state versions, intrinsic state handles or state-specific checks). Observation goes through the compose runtime's ordinary entry points, as Compose's snapshot state does." Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990`, plus every earlier C9 packet. `composable-arguments-outlive` removes weak references, versions, capture functions and `WeakReference` and modifies `standard-library`'s state declarations and "Intrinsic Structs", which this packet rewrites or removes; the implementer re-bases on the landed text.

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
    private var stored: T
    private val observer: Observer = Observer(prism_compose_observable_create())
}
public struct MutableState<T> { @Embedded private val state: State<T> }

@TrackCaller public fun <T> mutableStateOf(value: T): MutableState<T>
public val <T> State<T>.value: &T get()          // registers the read, lends `stored`
public var <T> MutableState<T>.value: &T get() set(value)
@TrackCaller public fun <T> MutableState<T>.update(transform: (&T) -> T)
```

`Observer` is a private struct of the file holding the runtime's record word, with a drop hook that releases the record. `State<T>` and `MutableState<T>` are move-only (a struct with a non-`Copy` field), invariant, and compare by `==` structurally, which includes their observation records, distinct for distinct states, so two states are equal only when they are the same state, as today's identity comparison.

**Compile-time cost.** None in the compiler; the library's generic bodies are instantiated per value type used, as any generic library code.

### D2. Reads register the current scope and lend the value (user direction 2026-10-21 for observation through ordinary entry points; the shape autonomous)

`State<T>.value`'s getter calls `prism_compose_observable_read(observer.word)`, which registers the innermost restart scope of the running pass as a reader (once per record and scope, as today) and does nothing outside a pass, then returns `&stored`. The borrow of the guarded field `stored` hands its access to the caller (`mutable-fields-through-references` D5): it lasts to the end of the caller's statement, or of the block of the `val` the read initializes, and a `Copy` value copied out ends it at once (D6). So `count.value + 1`, `for (t in todos.value)` and `println(name.value?.length ?: 0)` read as today, and a conflicting write while the value is borrowed is `field accessed while borrowed` instead of `state accessed while borrowed`.

### D3. Writes invalidate readers unless the value is equal (autonomous)

`MutableState<T>.value`'s setter checks that no pass runs (`prism_compose_in_pass()`; otherwise `state written during composition`, D6), compares the new value with `stored` through `structurallyEqual` (D5), and when they differ writes `stored` (an exclusive access to a guarded field) and calls `prism_compose_observable_write(observer.word)`, which invalidates the readers and forgets them. An equal value is dropped and invalidates nothing. `update(transform)` calls `transform(&stored)` and writes the result as the setter does, invalidating its readers whatever it returns (as `update` does today). A compound assignment `count.value += 1` is a getter read and a setter call (`writable-extension-properties` D4).

A state's value is no longer changed in place through `value`: the getter lends it shared, so `todos.value.add(x)` is `E4003`. Lists that change in place are `SnapshotStateList<T>` (D4); other values are replaced (`s.value = next`) or updated (`s.update { ... }`).

Rejected:
- **A mutable getter** (`s.value.add(x)` taking an exclusive access and invalidating): Kotlin has no such accessor; Compose itself does not observe in-place changes of a state's object, and recommends `mutableStateListOf`.
- **Keeping `update(transform: (T) -> T)`** (moving the value out and back): a field cannot be left empty while `transform` runs, which today's cell allowed.

### D4. `mutableStateListOf` and `SnapshotStateList<T>` (autonomous)

Compose's observable list joins the library: `mutableStateListOf<T>(vararg elements: T): SnapshotStateList<T>`, a struct holding a private `var` list and an `Observer`, with reads registering (`size`, `isEmpty`, `operator get`, `indexOfFirst`, `count`, the cursor protocol of `for`, and `toList(): &List<T>` lending the whole list) and changes invalidating (`add`, `removeAt`, `remove`, `clear`, `operator set`), each written in Prism over the list's own members. Changes during a pass are `state written during composition`.

Rejected: **only replacement** (`items.value = items.value.plus(x)`): a copy of the list per change, and Compose's own answer is the observable list.

### D5. `structurallyEqual`, a generic equality intrinsic (autonomous)

Type parameters have no equality until traits exist (type-system: "type parameters have no equality ... until traits exist", probed). `/prism/core` gains `public intrinsic fun <T> structurallyEqual(a: &T, b: &T): Bool`: per instance, `T`'s equality (its `equals` operator, or structural equality of structs, enums, nullables, lists and boxes, or the contents of shares), and for function values their closure code and captures as kept closures compare; `false` for a type without equality. Its body is the equality glue code generation already makes per type.

Rejected: **`==` on type parameters**: a generic body would compile against types that have no equality, an error found per instance, against "checked once at the declaration".

### D6. Run-time state errors at the program's call: `@TrackCaller` (autonomous)

`state written during composition` (a setter, `update` or a state list change while a pass runs) and `state created during composition outside remember` (`mutableStateOf` while a pass runs outside a `remember` calculation and outside a top-level value's initializer, `prism_compose_in_remember()`) are run-time errors raised by the library. To keep today's locations (the program's `s.value = 0`, not the library's line), the library annotates these functions and accessors `@TrackCaller`, a library annotation after Rust's `#[track_caller]`: an annotated function receives its call's location as a hidden argument, and every located run-time error raised in its body (its externals' errors and its fields' access conflicts) is reported at that location; a call from one annotated function to another passes the location on.

**Compile-time cost.** One hidden argument per call of an annotated function, decided from the callee's ABI entry (the annotation is in the ABI). **Run-time cost.** One word per such call.

Rejected: **errors at the library's line**: every state error would point into `library/prism/compose/runtime.prism`.

### D7. `&MutableState<T>` converts to `&State<T>` through `@Embedded` (autonomous)

The conversion and lookup fallback that type-system states for state handles become a library annotation on a struct field, `@Embedded` (Go's embedded fields): a borrow of a struct (or an argument of the struct's type borrowed implicitly) converts to a borrow of its embedded field where the field's type is expected, and a member or extension looked up on the struct and not found continues on the embedded field's type. At most one field per struct is embedded; it must be a `val` field; the annotation is library-only (`E3002` in workspace files, `E4029` when misused). Type arguments are solved through the conversion as through today's. So `fun show(s: &State<Int>)` takes a `MutableState<Int>`, and `State<T>`'s extensions apply to `MutableState<T>`, with no rule naming either type.

Rejected:
- **Removing `State<T>`** until traits exist: every composable taking `&State<T>` (Compose's read-only view) would take `&MutableState<T>`, against Compose's API, and dozens of scenarios would change.
- **Keeping the state-specific conversion**: against the user's direction.

**Compile-time cost.** One more conversion test where a borrow's referent type differs; one more lookup step after a miss.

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

## Risks / Trade-offs

- **[Writes in composable contexts become run-time errors]** → `E4031` caught `count.value += 1` in a composable body at compile time; now it is `state written during composition` when it runs. Compose reports neither statically.
- **[In-place changes of a state's value]** → `todos.value.add(x)` is `E4003`; the help names `mutableStateListOf`. Any program changing a state's list in place migrates.
- **[`TextField(value = draft.value.clone())`]** → unchanged from `composable-arguments-outlive`.
- **[Two library annotations]** → `@Embedded` and `@TrackCaller` are library-only for now; making them available to programs is a separate decision.

## Migration Plan

**BREAKING**: `s.value.add(x)` and other in-place changes of a state's value (`mutableStateListOf`, `update`); `E4031`/`E4032` cases become run-time errors; `update`'s transform borrows its argument (`count.update { it * it }` still works, `it` being `&Int`); `intrinsic struct` and `intrinsic var` are no longer accepted in the library. The todo app's `TodoList.items` becomes a `SnapshotStateList<Rc<Todo>>`.

## Open Questions

None for the user beyond the recorded decisions.
