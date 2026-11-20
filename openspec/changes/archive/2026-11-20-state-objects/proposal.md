# Proposal: state-objects

## Why

`State<T>` and `MutableState<T>` are single-owner structs today, with their members written as generic extension functions, and `SnapshotStateList<T>` is a generic struct too. Three things follow, none of which a Kotlin developer expects.

- A state cannot be held twice. `remember { mutableStateOf(0) }` gives a borrow of a value in a composition slot, a lambda the composition keeps reaches it through a pointer into that slot (`CaptureMode::Pointer`, the durability analysis, `E4037`), a composable takes `&State<Int>`, and a model that holds a state is moved or borrowed like the state. `shared-function-values` cannot land on this: a freely shared lambda cannot hold a pointer into a slot (its D7 and "Order").
- Every state type is compiled again in every program. Of the todo app's 25 instances, 15 are the state family's (`mutableStateOf`, `MutableState.value`, `value#set`, `State.drop`, `State.replace`, for `Boolean`, `Filter` and `String`) and 9 the state list's over `Rc<Todo>`; the counter's 5 are all the state family's. They are part of why the todo app's cold start is over its bound (219.2 M instructions to `main`, bound 207 M).
- A read lends a reference into the state (`&T`), so the runtime keeps every replaced value for the compositions that read it (`keepForReaders`), each value is in an allocation of its own (`Rc<T>`), and a read in typed code runs an access window around the call.

In Kotlin and Compose a state is an object: `interface State<out T> { val value: T }`, `interface MutableState<T> : State<T> { override var value: T }`, implemented by one class. `generic-classes` (D-020) built what that needs: a generic class compiled once over words, in the precompiled library.

## What Changes

- **`State<out T>` and `MutableState<T>` are Kotlin's interfaces**, implemented by the shared class `SnapshotMutableStateImpl<T>`, ported from Compose's `SnapshotState.kt`. `mutableStateOf(value, policy = structuralEqualityPolicy())` has Compose's signature, with `SnapshotMutationPolicy<T>` and its three policies (`structuralEqualityPolicy`, `referentialEqualityPolicy`, `neverEqualPolicy`) from `SnapshotMutationPolicy.kt`.
- **`SnapshotStateList<T>` is a class implementing `MutableList<T>`**, so every collection operator of `/prism/collections` works on it and observes it.
- **A state is a reference.** `remember { mutableStateOf(0) }` gives a share of the object; a lambda captures it by sharing; a composable takes `State<Int>`; a class or a data class holds one as a property. **BREAKING**: `&State<T>`, `&MutableState<T>` and `&SnapshotStateList<T>` parameters lose their `&` (a borrow of `MutableState<Int>` is no borrow of `State<Int>`; the reference itself converts, as in Kotlin).
- **`s.value` gives the value, not a borrow of it**: a copy of a number, a share of an object. **BREAKING**: a struct, an enum, a `List` value type or a function type as a state's value is `E4048`, as for any generic class; a function type waits for `shared-function-values`, and the error's help says so already.
- **BREAKING**: `MutableState.update` leaves the library. Compose has no such member; `neverEqualPolicy()` is its way to invalidate on every write.
- **Programs that were ownership errors about a state are accepted**: a state used after it was given to a function or captured (`E5001`), a state captured by a kept lambda from a frame (`E4037`), a state written through a `val`.
- **Nothing in the compiler changes.** The checker, the transform and the backend know nothing of state; `@ObservableRead`, `@Embedded`, `keepForReaders` and the durability analysis lose their only library users and stay until `shared-function-values` group 7 deletes them.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `compose`: what a state is, creating, reading and writing one, mutation policies, state lists as `MutableList`, what stops being an error.
- `standard-library`: the state library's files and declarations; `@ObservableRead` and `keepForReaders` unused by it.
- `execution`: where the state rules' run-time errors are located.

`references` ("Observable Reads Are Durable" and the requirements about kept lambdas capturing state by pointer) keeps its text: the machinery stays for the struct values that still use it, and `shared-function-values` removes both.

## Impact

- **Order.** First of stage 4; before `shared-function-values` (its prerequisite) and `generic-functions-once` (which then compiles `mutableStateOf` and `mutableStateListOf` themselves once).
- **Code.** `library/prism/compose/runtime/` (`state.prism` rewritten, `snapshot_mutation_policy.prism` new, `snapshot_state_list.prism` rewritten), the toolkit files that hold or take a state, `examples/`, the fixtures and inline test sources that write `&State<T>`, `update`, or a struct as a state's value, and the dumps of programs that use state. No compiler crate; `prism-compose` only if the observation entries need a located form (D6).
- **Performance.** Bounds in `design.md` ("Costs and bounds"): no frame record heavier, no allocation count higher, a read or a write at most 6 instructions over today's, no instance of the state family's members in the example apps, the todo app's cold start under 207 M.
- **Deleted from the library.** The `State<T>` struct and its `Rc<T>` storage, `State.drop`, `State.replace`, `MutableState.update`, the state list's cursor protocol (`iterator(): Int`, `hasNext(&Int)`, `next(&mut Int)`).
