# Proposal: writable-extension-properties

## Why

C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21) moves `MutableState` into a pure library: "I just want `MutableState` to be in a pure separate library that the compiler isn't aware of." Its `value` is read and written as a property (`count.value += 1`, `draft.value = it`), and today only an `intrinsic var` property can be assigned (syntax "Intrinsic Writable Properties"); a property written in Prism is read-only (`var Int.twice: Int get() = 2` is `E2001`, extension-functions "An Extension Property Read Calls Its Getter": assigning one is `E4003`). Kotlin has writable extension properties with a getter and a setter; Prism needs them before the state can leave the compiler.

Fourth C9 packet, after `mutable-fields-through-references` (a setter writes its receiver's `var` fields through its shared `this`; a getter may lend a guarded field and hand its access to the caller). `library-state` declares `MutableState<T>.value` with it.

## What Changes

- **`var` extension properties with a getter and a setter**, Kotlin's syntax (user direction 2026-10-21 through `library-state`; the form autonomous): `var Counter.count: Int get() = n set(value) { n = value }`. The setter's body is an extension body with a shared receiver and one parameter, named as written (`set(value)`), whose type is the property's type, or `T` for a property of reference type `&T`, whose setter replaces the referent's value.
- **Assigning a property calls its setter** with a shared borrow of the receiver and the value moved in; a compound assignment reads through the getter and writes through the setter, the receiver evaluated once. A read still calls the getter. Assigning a property without a setter stays `E4003`.
- **A property of reference type** (`var <T> Box<T>.value: &T get() = &stored set(value) { stored = value }`) is read as a borrow tied to its receiver, copied out where a `Copy` value is expected, and its getter may lend a guarded field (its access is handed to the caller, `mutable-fields-through-references` D5).
- **The ABI** records the setter (writability is already recorded for intrinsic properties); a setter's body is not in the ABI. **The formatter** prints `set(value)` after the getter, on its own line.
- **Not in scope**: `private set` and other setter visibilities, member (non-extension) properties, backing fields (`field`), delegated properties (`by`, C3).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `syntax`: `var` extension properties with `get` and `set`.
- `extension-functions`: setters, assignments and compound assignments of properties, setter bodies.
- `compilation-and-abi`: setters in exported property entries.
- `formatting`: setters printed after getters.
- `execution`: properties written through setters.

## Impact

- `crates/prism-ast`/`prism-parser` (`set(value)` after the getter, `var` properties), `crates/prism-formatter`.
- `crates/prism-typechecker` (setter bodies as extension bodies, assignment and compound-assignment targets that are properties), `crates/prism-typed-tree` (a property-write node or a setter call), `crates/prism-abi` (exported setters).
- `crates/prism-mir` (setter bodies and calls), `crates/prism-codegen` (setter symbols and slots; hot reload swaps setter bodies as functions).
- Fixtures; the `extension-properties` compile-timing shape gains writes.
