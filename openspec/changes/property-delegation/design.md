# Design: property-delegation

## Context

**Baseline.** `main` at `ed2a6571` (2026-11-20). `by` is refused by the parser (`syntax`: "a delegate (`by`), also after a supertype" in the `E2001` list). Operator conventions exist for arithmetic, comparison, indexing, `invoke`, iteration and `componentN` (`operators`), resolved to members or extensions at the call. State is being ported to shared classes behind Kotlin's interfaces (`state-objects`). Compose declares its delegates as extensions (`SnapshotState.kt`): `inline operator fun <T> State<T>.getValue(thisObj: Any?, property: KProperty<*>): T = value` and `inline operator fun <T> MutableState<T>.setValue(thisObj: Any?, property: KProperty<*>, value: T) { this.value = value }`. The user-code study: every variable the six programs' lambdas capture is a delegate.

## Goals / Non-Goals

**Goals.** Kotlin's `by` for locals and class properties, to the letter where it is supported. Compose's own declarations compile unchanged. A delegated read as cheap as the call it is.

**Non-Goals.** Class delegation; `provideDelegate`; `Delegates.observable`, `vetoable`, `notNull`, map delegates; delegated top-level and extension properties; reflection beyond a property's name.

## Decisions

### D1. The form and where it may stand

`val name: T by expression` and `var name: T by expression`, the type optional, as a local declaration and as a property in a class body. Elsewhere `by` stays `E2001`, with a message that names the form. A delegated property has no initializer, no backing field and no accessors of its own, as in Kotlin.

### D2. What it means

The expression is evaluated once, where an initializer would be, and kept: in a hidden local for a local, in a hidden stored property (in declaration order, for the class's initialization pass) for a property. A read of `name` is `delegate.getValue(thisRef, property)` and a write is `delegate.setValue(thisRef, property, value)`, where `thisRef` is the object for a class property and `null` for a local, and `property` is D4's object. The two are resolved as operator calls are: a member first, then an extension the file imports; a missing or mistyped one is an error at the `by` that says which operator and signature it looked for. The property's type is `getValue`'s result when none is written, and is checked against it when one is.

*Compile time:* two operator resolutions per delegated declaration, once, not per use.

### D3. No smart cast, and what a lambda captures

A delegated property is not a stable value: a test of it narrows nothing, as in Kotlin. A lambda that reads or writes a delegated local captures the hidden delegate, by value, so the lambda and its scope share the state through the delegate and no cell is made (`shared-function-values` D6 applies to plain `var`s only).

### D4. `KProperty`

`/prism/core/k_property` declares `interface KProperty<out V> { val name: String }`. For each delegated declaration the compiler emits one static object that implements it; passing it is passing an address. Nothing else of Kotlin's reflection exists; a member other than `name` is unresolved.

### D5. The library's delegates

In `library/prism/compose/runtime/`, Compose's two extensions as it declares them, in the file Compose has them in. In `/prism/core/lazy`: `fun <T> lazy(initializer: () -> T): Lazy<T>`, `interface Lazy<out T> { val value: T; fun isInitialized(): Boolean }` and its `getValue`, on one thread (no synchronization modes), after `shared-function-values` since it keeps its initializer.

The example apps and the guide move to `by` where their Kotlin originals have it; the line-difference script of gate 1 is run before and after.

### D6. Bounds

| What | Bound |
|---|---|
| A read of a local delegated to a state | the state read plus 4 instructions (two arguments that are constants, one direct call) until `inline` functions are expanded |
| A delegated declaration | no allocation beyond its delegate; the property object is static |
| Code without `by` | unchanged; no `compile_timing` shape heavier |
| Frame records of the example apps after they move to `by` | within 2%, allocations equal |

### D7. Staging

1. Deltas. 2. The grammar and the formatter. 3. Locals: the hidden delegate, the two operators, `KProperty`, captures. 4. Class properties, with the initialization pass and hot reload of a class that gains one. 5. The state delegates; the examples and the guide; gate 1's script. 6. `lazy`, when it can land. 7. Measurements.

## Risks / Trade-offs

- **Every read is a call until `inline` expands.** D6's first row is the price; it is a direct call of a two-instruction body.
- **A delegated property in a class changes its layout by a hidden property.** The layout rules and the reload fingerprint already cover a stored property.

## What a reviewer should attack

1. The order of evaluation and initialization in a class with delegated and ordinary properties, against Kotlin.
2. A delegated local captured by two lambdas and written by both; one captured by a lambda kept past its scope.
3. Resolution: a member and an extension both present, a generic delegate, a `getValue` whose result needs a conversion.
4. A delegated property read before its delegate is initialized.

## Open Questions

1. Whether `provideDelegate` is needed by anything the reference apps port. Recommended: no; add it when a library asks.
