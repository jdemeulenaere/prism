# Proposal: property-delegation

## Why

Nearly every Compose sample begins `var count by remember { mutableStateOf(0) }`. Prism rejects `by` in the parser (`E2001`), so a port writes `val count = remember { mutableStateOf(0) }` and `count.value` at every use: the most frequent line-for-line difference from a Kotlin original in UI code, and the first thing the blind porting test will hit. The user-code study's six programs delegate every variable their lambdas capture.

## What Changes

- **`val x by e` and `var x by e`** for local variables and for properties of classes, with Kotlin's meaning: the delegate is evaluated once and kept; a read calls its `getValue`, a write its `setValue`.
- **The operator conventions `getValue` and `setValue`**, as members or extensions, with Kotlin's signatures, and a minimal `KProperty<*>` that carries the property's name.
- **The state library's delegates**, as Compose declares them (`State<T>.getValue`, `MutableState<T>.setValue`), and `lazy { }` once function values can be kept.
- **A lambda that captures a delegated local captures the delegate**, as in Kotlin, so a `var` delegated to a state needs no cell.

Not in this packet: class delegation (`class A : B by b`), `provideDelegate`, `Delegates.observable` and map delegates, delegated top-level and extension properties.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `operators`: the requirements added here. Task 1.1 writes the MODIFIED deltas of `syntax` (`by` after a property or a local; it leaves the `E2001` list), `type-system` (the property's type from `getValue`, no smart cast on a delegated property), `classes` (a delegated property's hidden delegate, its initialization order), `mir` and `typed-tree`, `compose` and `ui` (the state delegates; the examples), `standard-library`, `diagnostics`.

## Impact

- **Order.** After `state-objects` (the delegates are extensions on the state interfaces). `lazy` after `shared-function-values`.
- **Code.** `prism-parser`, `prism-formatter`, `prism-typechecker` (resolution of the two operators, the captured delegate), `prism-mir` (reads and writes as calls), `library/prism/compose/runtime/` and `/prism/core/` (`KProperty`, `lazy`), the example apps and the guide.
- **Performance.** A delegated read is a direct call of `getValue`. Bounds in `design.md` D6.
