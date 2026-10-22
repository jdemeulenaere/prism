# Proposal: library-state

## Why

C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21): "I just want `MutableState` to be in a pure separate library that the compiler isn't aware of": `MutableState`/`State`/`mutableStateOf` become ordinary Prism in `/prism/compose/runtime`, with no compiler knowledge (no state places, state versions, intrinsic state handles or state-specific checks); observation goes through the compose runtime's ordinary entry points, as Compose's snapshot state does.

Today states are intrinsic structs: the type checker types `s.value` by its own rule (state places, `E4017` and `E4031`/`E4032` checks), the MIR lowers state operations and flags, code generation knows state handles as words, and the runtime stores values in cells retired and freed after the next pass. After `mutable-fields-through-references` (a `var` field written through `&MutableState<T>`, guarded by accesses that a getter hands to its caller), `writable-extension-properties` (`var` properties with setters) and `composable-arguments-outlive` (no weak captures, no versions), none of that is needed.

Sixth C9 packet; `examples-with-model-objects` follows it.

## What Changes

- **State is a Prism library** (user direction 2026-10-21): `/prism/compose/runtime` declares `State<T>` (its value in a private `var` field, beside an observation handle whose drop hook releases it), `MutableState<T>` (holding a `State<T>`), `mutableStateOf`, `State<T>.value` (a getter registering the read and lending the value), `MutableState<T>.value` (a getter and a setter), `update` and `SideEffect`, all ordinary Prism.
- **Observation through ordinary entry points**: the compose runtime keeps observation records (readers, no values, no flags, no versions); a getter registers the current restart scope as a reader, a write invalidates the readers unless the new value is equal (`structurallyEqual`, a generic equality intrinsic of `/prism/core`), and dropping a state releases its record at once.
- **Run-time rules in the library**: writing a state during a pass is `state written during composition`, and creating one during a pass outside `remember` is `state created during composition outside remember`, both reported at the program's call through a new library annotation, `@TrackCaller` (Rust's `#[track_caller]`). A borrow of a state's value is a borrow of a guarded field, so a conflicting write is `field accessed while borrowed`.
- **The static state rules go**: state places, state flags and guards, `E4031` (writes in composable contexts) and `E4032` (`mutableStateOf` outside `remember`) are retired; their cases are the run-time errors above, as Compose reports them by lint. A state's value cannot be changed in place through `value` (the getter lends it shared): `mutableStateListOf` and `SnapshotStateList<T>`, Compose's observable list, are added to the library, and `update` takes `(&T) -> T`.
- **A state's value can be passed to composables without a copy** (revised 2026-10-22): `Text(name.value)` and `TextField(value = draft.value, ...)` work, through a third library annotation, `@ObservableRead`, on the `value` getters: the compiler treats such a call's result as durable, and the library keeps the promise by giving each written value new storage (`Rc<T>`) and keeping the replaced one alive, through a generic compose-runtime intrinsic `keepForReaders`, until the compositions that read it have recomposed. Plain `var` fields keep `E4037`.
- **`&MutableState<T>` still converts to `&State<T>`**, through a new library annotation, `@Embedded`, on `MutableState`'s `State<T>` field: a borrow of a struct converts to a borrow of its embedded field, and member lookups that miss on the struct continue on it. The compiler knows the annotation, not the types.
- **Intrinsic structs and `intrinsic var` go**: with `State` and `MutableState` in Prism, the intrinsic-struct catalog and writable intrinsic properties have no entry left and are removed.
- **System invariant 6** is amended (user direction 2026-10-21): state objects are ordinary library values owned like any value; no generational handles remain in the runtime's state.
- **Examples**: the todo app keeps its items in `mutableStateListOf<Rc<Todo>>()`; no other source change.
- **Not in scope**: snapshots and multi-threading, `derivedStateOf`, `CompositionLocal`, delegated properties (`by`, C3), a state-based `TextField`.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `compose`: states written in Prism; reads, writes, equal writes, state lists; run-time state errors; the static state rules, cells, flags and retirement removed.
- `type-system`: embedded fields lend borrows and continue lookups (the state conversion, generalized).
- `standard-library`: the state library, `@Embedded`, `@TrackCaller`, `structurallyEqual`; intrinsic structs and state intrinsics removed.
- `typed-tree`, `mir`, `code-generation`: state values, built-ins, operations, flags, handles, cell records and retirement removed.
- `references`: values written into a state are ordinary setter arguments.
- `syntax`, `formatting`, `compilation-and-abi`: `intrinsic struct` and `intrinsic var` removed.
- `execution`: state errors located at the caller; observation records in the allocation check; retired cells removed.
- `system-invariants`: invariant 6 amended.
- `example-apps`: the todo list's items in a state list.

## Impact

- `library/prism/compose/runtime.prism` (the state library), `library/prism/core.prism` (`structurallyEqual`).
- `crates/prism-typechecker` (`checker/state.rs` removed; `@Embedded` conversions and lookups; `@TrackCaller`; intrinsic catalog entries removed in `intrinsics.rs`), `crates/prism-typed-tree` (`IntrinsicStruct`, `ExpressionKind::StatePlace`, `BuiltinFunction::State*` removed), `crates/prism-mir` (`build/state.rs`, `StateOperation` removed), `crates/prism-borrowck` (state flags), `crates/prism-compose-transform` (none left), `crates/prism-codegen` (state handles, cell records, retirement glue; caller-location arguments).
- `crates/prism-compose` (`state.rs` becomes observation records; entry points `prism_compose_observable_*`, `prism_compose_in_pass`, `prism_compose_in_remember`; state cells, flags, versions and retirement removed), `crates/prism-ui` (none).
- `crates/prism-ast`/`prism-parser`/`prism-formatter`/`prism-abi` (`intrinsic struct`, `intrinsic var` removed; annotations).
- `examples/apps/todo/model.prism`; fixtures; `openspec/specs/diagnostics/spec.md` (`E4031`, `E4032` retired; `E4017`, `E4029` and `E5006` texts); `openspec/specs/system-invariants/spec.md` and AGENTS.md §2; compile-timing shapes `state-accesses` and `guarded-state-accesses` replaced by `library-state-uses`.
