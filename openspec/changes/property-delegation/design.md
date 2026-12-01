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

| What | Bound | Measured (release) | Status |
|---|---|---|---|
| A read of a local delegated to a state | the state read plus 4 instructions (two arguments that are constants, one direct call) until `inline` functions are expanded | **+41.0 insns/iter** (total 125.1 vs direct `s.value` 84.1), **+1.09 ns/iter**, **+0 allocs** (`delegation_timing.rs`, 10 M iters, 9 runs) | **Missed (+37.0 insns; 0 allocs met)** — see note below |
| A delegated declaration | no allocation beyond its delegate; the property object is static | `mutableStateOf` loop (10,000 iters): **10,001 vs 10,001 allocs (+0 extra)**; custom delegate reading `property.name` & widening `KProperty<*>` to `Any` (10,000 iters): **1 vs 1 alloc (+0 extra)** (`delegation_timing.rs`, `--check-allocations`) | **Met** |
| Code without `by` | unchanged; no `compile_timing` shape heavier | **0 instruction-growth misses** across all 133 `compile_timing` shapes (`every_stage`, `instances`, `programs_of_many_files`, `precompiled_library`); 9/10 construct records unchanged within −1.17%..+0.86% (`statements` +0.59%, `while-loop` −1.17%, `range-loop` −0.68%, `array-list-loop` +0.49%, `list-loop` +0.41%, `class-list-loop` +0.55%, `string-list-loop` +0.35%, `class-objects` −0.10%, `many-composables` +0.86%; `many-closures` +21.06% pre-existing from `shared-function-values` Group 4) | **Met** |
| Frame records of the example apps after they move to `by` | within 2%, allocations equal | `app_frame_timing` (full 10 runs, quiet machine at 14% other CPU) vs pre-`by` (`d1312efd`): `counter click` 45,743 → **45,952 (+0.46%)**, 2 allocs; `todo toggle` b2b 3,689,822 → **3,731,030 (+1.12%)** & paced 3,693,073 → **3,751,968 (+1.59%)**, 2 allocs; `todo typing` b2b 1,888,228 → **1,888,110 (−0.01%)** & paced 1,888,715 → **1,907,186 (+0.98%)**, 3 allocs; `counter empty` 9,828 → **9,828 (0.00%)**, 0 allocs; `todo empty` 1,493,119 → **1,493,197 (+0.01%)**, 0 allocs; `todo resize` 19,187,860 → **19,193,816 (+0.03%)**, 0 allocs. **8/8 allocation records equal** (`2/2/3/2/3/0/0/0`), **14/14 latency & stability targets met** (`counter` 0.002/0.004 ms, `todo toggle` recomposition 0.013 ms / cpu p99 0.320 ms / paced p99 4.604 ms, `todo typing` recomposition 0.001 ms / cpu p99 0.183 ms / paced p99 4.324 ms, `todo resize` cpu p99 1.159 ms, first frame 18.726 ms cold / 5.926 ms warm) | **Met** (all 8/8 within 2% of pre-`by`; 4 misses vs stale `main` records are all pre-existing: `counter click` −29.80% & `todo typing` −69.40%/−69.09% lighter from `shared-function-values` Group 5, `todo resize` +7.74% heavier on `main`) |

**Why the delegated state read measures +41.0 insns instead of ≤ 4 (bound kept intact):** D6's 4-instruction estimate predated `error-unwinding` shadow frames, hot-reload `#slot` call indirection, and erased `State<T>.value` returning an owned `Any?` word, and explicitly noted that it holds until `inline` functions are expanded. Inspecting `prism dump-clif --instances` of `delegation_state_read.prism` shows zero reference-count traffic (all three parameters of `State.getValue<Int>` are lent) and zero heap allocations; the +41.0 instructions come entirely from calling the unexpanded `inline` wrapper on every iteration: ~7 instructions in the caller (`null` and static `&kproperty + 16` constants, hot-reload `#slot` load, `call_indirect`), ~14 instructions in `State.getValue<Int>` for callee prologue/epilogue and `prism_rt_stack_limit` check, and ~20 instructions per call to link/unlink `State.getValue<Int>`'s shadow frame around the owned `Any?` word returned by `State.value` across `unbox` (which the baseline's loop links once outside the loop). In `todo toggle`, `LeftCount` reads `it.done` 1,000 times and increases by +41,208 instructions (+1.12%), matching +41.0 insns/read directly. Once `inline-functions` expands `inline operator fun <T> State<T>.getValue`, the wrapper call and its per-call shadow frame disappear completely (0 extra instructions).

**Cold start (`cold_start_timing`, release, 5 runs, `PRISM_CACHE=off`, pre-`by` `d1312efd` → post-`by`):** `todo` 226.6 M → **226.8 M** (+0.2 M, +0.09%, 18.05 ms; pre-existing `main` miss over 207.0 M), `todo-warm` 90.7 M → **93.1 M** (+2.4 M, 5.33 ms; reported), `list` 228.4 M → **228.6 M** (+0.2 M, +0.09%, 18.24 ms; reported), `map-set` 251.3 M → **251.4 M** (+0.1 M, +0.04%, 20.51 ms; pre-existing `main` miss over 250.0 M), `println` 43.0 M → **43.1 M** (+0.1 M, 1.52 ms; bound 45.0 M met).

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
