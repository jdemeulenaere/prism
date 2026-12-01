# Design: property-delegation

## Context

**Baseline.** `main` at `fec7f63e` (reconciled 2026-12-01, after `state-objects`, `kotlin-collections`, `exceptions-surface`, and `shared-function-values` Groups 1–4). `by` is refused by the parser (`syntax`: "a delegate (`by`), also after a supertype" in the `E2001` list). Operator conventions exist for arithmetic, comparison, indexing, `invoke`, iteration and `componentN` (`operators`), resolved to members or extensions at the call. `inline operator fun` parses and enters the ABI (`shared-function-values` D4), and unmarked function parameters are keepable shared function values (`shared-function-values` D2/D4), so `lazy { }` can land directly now. State is implemented as shared classes behind Kotlin's interfaces (`state-objects`) in `library/prism/compose/runtime/state.prism`. Compose declares its delegates as extensions (`SnapshotState.kt`): `inline operator fun <T> State<T>.getValue(thisObj: Any?, property: KProperty<*>): T = value` and `inline operator fun <T> MutableState<T>.setValue(thisObj: Any?, property: KProperty<*>, value: T) { this.value = value }`. The user-code study: every variable the six programs' lambdas capture is a delegate.

## Goals / Non-Goals

**Goals.** Kotlin's `by` for locals and class properties, to the letter where it is supported. Compose's own declarations compile unchanged. A delegated read as cheap as the call it is.

**Non-Goals.** Class delegation; `provideDelegate`; `Delegates.observable`, `vetoable`, `notNull`, map delegates; delegated top-level and extension properties; reflection beyond a property's name.

## Decisions

### D1. The form and where it may stand

`val name: T by expression` and `var name: T by expression`, the type optional, as a local declaration and as a property in a class body (including `open`/`override`, visibility modifiers, and a visibility-only default setter such as `private set` on a delegated `var`, matching Kotlin 2.1). Elsewhere `by` stays `E2001`, with a message that names the form (`class A : B by b`, top-level `val x by e`, extension properties, primary constructor parameters, interface properties, enum class properties without a written type). A delegated property has no initializer, no backing field and no custom `get()`/`set(...)` body, as in Kotlin.

### D2. What it means

The expression is evaluated once, where an initializer would be, and kept: in a hidden local for a local, in a hidden stored `val` property (in declaration order, for the class's initialization pass and layout fingerprint) for a property. A delegated class property synthesizes a getter (and setter for `var`) calling `this.<hidden>.getValue(this, property)` / `this.<hidden>.setValue(this, property, value)`, so cross-file callers, `open`/`override`, `private set`, early-read checks, and hot reload work through the existing class property machinery without ABI changes. A read of a local `name` is `delegate.getValue(null, property)` and a write (including compound assignments `+=` etc. and `++`/`--`) is `delegate.setValue(null, property, value)`, where `property` is D4's object. The two operators are resolved once at `by` as operator calls are: a member first, then the file's extensions, then its imports'; `getValue` takes `(thisRef, property)` and `setValue` takes `(thisRef, property, value)` (any return type on `setValue` is ignored, matching Kotlin 2.1; `property` must accept `KProperty<*>` or a supertype such as `Any`/`Any?`, checked at declaration with `E4035`); a missing, unmarked, or mistyped operator is `E4002` at `by` naming `getValue`/`setValue` and the signature it looked for. The property's type is `getValue`'s result when none is written, and is checked/coerced against it when one is.

*Compile time:* two operator resolutions per delegated declaration, once, not per use.

### D3. No smart cast, and what a lambda captures

A delegated property or local is not a stable value: a test of it narrows nothing, as in Kotlin (`E4006` / `E4002` with help naming the delegated property). A lambda that reads or writes a delegated local captures the hidden delegate, by value/share, so the lambda and its scope share the state through the delegate and no cell is made (`shared-function-values` D6 applies to plain `var`s only; `E4028` is never emitted for reading/writing a delegated `var` local whose delegate is shareable or `Copy`).

### D4. `KProperty`

`/prism/core/k_property` declares `public interface KProperty<out V> { public val name: String }`. `prism-runtime` exports one `SingleInterfaceDescriptor` (`prism_rt_kproperty_descriptor`) with `KPROPERTY_INTERFACE_ID` and a one-slot interface table for `name`. For each delegated declaration the compiler emits one 24-byte static object (`STATIC_COUNT_WORD`, `&prism_rt_kproperty_descriptor`, pointer to the unit's static string literal for the property's name); passing it is loading a static address with zero heap allocation, and it works even when the file does not import `/prism/core/k_property` (including `property.name`, `is`/`as KProperty<*>`, `Any`, `==`/`hashCode`/`toString`). Nothing else of Kotlin's reflection exists; a member other than `name` is unresolved.

### D5. The library's delegates

In `library/prism/compose/runtime/state.prism`, Compose's two extensions as `SnapshotState.kt` declares them (`public inline operator fun <T> State<T>.getValue` and `MutableState<T>.setValue`). In `/prism/core/lazy.prism`: `public interface Lazy<out T> { public val value: T; public fun isInitialized(): Boolean }`, `public fun <T> lazy(initializer: () -> T): Lazy<T>` (single-threaded, caches `null` using a boolean flag or sentinel without re-running `initializer`, clears `initializer` to `null` once initialized so captured objects are released, and leaves uninitialized to retry if `initializer` throws, matching Kotlin's `UnsafeLazyImpl`), and `public operator fun <T> Lazy<T>.getValue(thisRef: Any?, property: KProperty<*>): T = value`.

The example apps and the guide move to `by` where their Kotlin originals have it; the line-difference script of gate 1 is run before and after.

**Gate 1 line-difference measurement (`docs/design/studies/user-code-samples/line-diff.py`, excluding `package`, `import`, blank and comment lines).** Comparing the six paired Kotlin originals (`940` body lines) against their Kotlin-aligned Prism ports (`with all` five surface alignments) **before `by`** (every delegated state written as `val x = ...` with `.value` reads/writes, as Prism required prior to this packet) vs **after `by`**:

| Pair | Kotlin body lines | Before `by` | After `by` | Saved by `by` |
|---|---:|---:|---:|---:|
| `calc` | 167 | 0 (0.0%) | 0 (0.0%) | 0 (0.0 pp) |
| `chat` | 195 | 17 (8.7%) | 7 (3.6%) | −10 (−5.1 pp) |
| `counter` | 41 | 6 (14.6%) | 2 (4.9%) | −4 (−9.8 pp) |
| `feed` | 212 | 8 (3.8%) | 6 (2.8%) | −2 (−0.9 pp) |
| `settings` | 189 | 22 (11.6%) | 2 (1.1%) | −20 (−10.6 pp) |
| `todo` | 136 | 21 (15.4%) | 2 (1.5%) | −19 (−14.0 pp) |
| **All** | **940** | **74 (7.9%)** | **19 (2.0%)** | **−55 (−5.9 pp)** |

Without `by`, three of the five UI samples exceed Gate 1's 10% ceiling (`counter` 14.6%, `todo` 15.4%, `settings` 11.6%); with `by`, every pair is under 5% and overall divergence drops from 7.9% to 2.0%. In the compiling example apps under `examples/`, moving to `by` rewrote 5 of 23 body lines (21.7%) in `apps/counter/main.prism`, 13 of 91 body lines (14.3%) in `apps/todo/{model,screen}.prism`, and 17 of 228 body lines (7.5%) in `demo/ui/ui.prism` (along with both hot-reload `.v2` copies). (Comparing the compiling `examples/apps/{counter,todo}` directly against the Phase-3 study originals `counter.kt`/`todo.kt` remains 109.8% / 93.4% both before and after because those study originals also depend on Phase-3 toolkit widgets such as `ViewModel`, `LazyColumn`, `OutlinedTextField`, `FilterChip`, and `MaterialTheme`.)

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
- **Unread `by lazy { ... }` capturing `this` on a class property.** `UnsafeLazyImpl` clears `initializer = null` on first read; before first read (or if a property is never read), `Host -> UnsafeLazyImpl -> lambda -> Host` is a reference cycle until D-024's self-capturing-lambda packet lands.

## What a reviewer should attack

1. The order of evaluation and initialization in a class with delegated and ordinary properties, against Kotlin.
2. A delegated local captured by two lambdas and written by both; one captured by a lambda kept past its scope.
3. Resolution: a member and an extension both present, a generic delegate, a `getValue` whose result needs a conversion.
4. A delegated property read before its delegate is initialized.

## Open Questions

1. Whether `provideDelegate` is needed by anything the reference apps port. Recommended: no; add it when a library asks.
