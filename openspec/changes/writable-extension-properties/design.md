# Design: writable-extension-properties

## Context

See `proposal.md`. Fourth packet of C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21). The user's direction it serves: "I just want `MutableState` to be in a pure separate library that the compiler isn't aware of" (`library-state`). Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990`, plus `mutable-fields-through-references` (setters write `var` fields through a shared `this`; returned borrows hand their accesses to the caller). Every MODIFIED block was copied from the current main text.

**Dependencies.** Needs `mutable-fields-through-references`. `library-state` uses it for `MutableState<T>.value`.

Current state:

- Extension properties have a getter only (`core-library-in-prism` D6): `public val Int.dp: Dp get() = Dp(this)`, read as a call of the getter with a shared receiver (extension-functions "An Extension Property Read Calls Its Getter"); a property may have a reference type (`val <T> Pair<T>.first: &T get() = &a`), tied to its receiver by the elision rules. Assigning one is `E4003` ("has no setter"); `var` before a non-intrinsic property is `E2001` (syntax "Extension Property Declarations Are Restricted").
- `intrinsic var` declares a writable property the compiler provides (`MutableState<T>.value`), with its writability in the ABI (compilation-and-abi, "the property's writability").
- Compound assignments typecheck as `t = t op v` with `t` written once (type-system "Compound Assignment Typing").

## Goals / Non-Goals

**Goals:**
- Kotlin's writable extension properties, so a library type can expose a value that reads and writes run its own code.
- Reads, assignments and compound assignments that cost one call each and no analysis of accessor bodies at the use.

**Non-Goals:**
- Setter visibility (`private set`), backing fields, member properties, delegated properties (`by`).
- Mutable getters (`s.value.add(x)` mutating through a property): a getter's result is a value or a shared borrow; in-place mutation goes through functions of the type (`library-state`'s state lists).

## Decisions

### D1. Kotlin's `var` property with `get` and `set` (autonomous)

`visibility? var <type parameters>? Receiver.name: Type get() ... set(value) ...`: the getter as today (an expression or a block), then, after a newline or on the same line, `set`, a parenthesized parameter name (optionally with its type, which must be the setter's parameter type) and a block or `=` expression. A `var` property without a setter, a `val` property with one, a setter before the getter or two setters are `E2001`. `set` is a keyword only there, as `get` is.

Rejected: **an `operator fun T.setValue(...)` convention**: not Kotlin for properties, and the assignment syntax would need to find it by name.

**Compile-time cost.** One optional clause in the property parser.

### D2. The setter's parameter type, and properties of reference type (autonomous)

The setter's parameter has the property's type, except that a property of type `&T` (or `&T?`) has a setter taking `T` (or `T?`): reading gives a borrow of the current value, and assigning gives a new value to put in its place, which is the shape a state's value needs (`var <T> MutableState<T>.value: &T`). A property of type `&mut T` cannot be `var` (`E2001`), since a setter could not be given a value of type `&mut T` meaningfully.

**Compile-time cost.** One type rule at the declaration.

Rejected: **requiring getter and setter types to match exactly** (Kotlin's rule): a reference-typed property could then only be assigned a reference, which nothing could store (struct fields hold no references).

### D3. Setter bodies are extension bodies with a shared receiver (autonomous)

A setter's body is checked as the body of an extension function with a shared receiver (`this: &R`), the property's type parameters and one parameter of the setter's type, returning `Unit`: it writes the receiver's `var` fields through `this` (`mutable-fields-through-references`), may call functions and may not be composable. A reload swaps an edited setter's body at its next call, as a function's.

Rejected: **a `mut` receiver for setters**: a property assigned through a shared reference (the common case after C9, `todo.title = x` style) could not call it, and `var` fields are writable through a shared `this` anyway.

### D4. Assignments call the setter; compound assignments read then write (autonomous)

`r.name = v`, where `name` resolves to a writable extension property of `r`'s type (fields and members first, as for reads), calls the setter with a shared borrow of `r` and `v` checked against the setter's parameter type in a consuming position. `r.name op= v` evaluates `r` once, reads through the getter (copied out when the property's type is a reference to a `Copy` value), applies the operator, and calls the setter; the getter's accesses end before the setter runs when the value holds no borrow (`mutable-fields-through-references` D6). Safe navigation (`r?.name = v`) calls the setter only when `r` is not null. Assigning a property without a setter stays `E4003` ("has no setter"), with help naming `set(value)`.

**Compile-time cost.** One property lookup per assignment target that is not a field, as reads do.

### D5. ABI and formatting (autonomous)

An exported `var` property records its setter's presence and parameter type in its ABI entry, covered by the hash; a setter's body is not in the ABI, so editing it recompiles no importer. `prism abi` prints `public var Counter.count: Int`. `prism fmt` prints the setter on its own line after the getter, indented one level when the getter is: `    set(value) { n = value }` or a block broken as a function's.

### D6. Costs (autonomous summary)

Compile time: one clause per declaration, one lookup per assignment target, linear; the `extension-properties` shape gains a write and a compound assignment per function. Run time: an assignment is one call; a compound assignment two.

## Risks / Trade-offs

- **[Reference-typed `var` properties are not Kotlin]** → Kotlin has no borrows; `&T` getters exist already (`val <T> Pair<T>.first: &T`), and the setter's `T` parameter is the one Prism-specific rule, stated in the syntax and extension-functions specs.

## Migration Plan

No source changes. `intrinsic var` stays until `library-state` removes its one user.

## Open Questions

None for the user beyond the recorded decisions.
