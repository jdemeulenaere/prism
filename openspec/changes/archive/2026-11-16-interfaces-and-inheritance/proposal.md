# Proposal: interfaces-and-inheritance

## Why

[D-007](../../../docs/decision-log.md) takes all of Kotlin's inheritance, and `classes` (merged 2026-11-15) stops at a final class without a supertype. Five of the six study programs need more on their first lines: `class TodoViewModel : ViewModel()`, `class ParseException(message: String, val position: Int) : Exception(message)`, `interface PostsRepository` with `override suspend fun loadPosts()`. Everything after this packet in stage 2 is written against it: the collections are interfaces (`stdlib-core`), exceptions are a class hierarchy (`exceptions-surface`), sealed types and data classes override `equals` (`data-enum-sealed`), and the state library stops needing `@Embedded` once `MutableState<T>` can be a `State<T>`.

This is packet 9 of [`docs/design/surface.md`](../../../docs/design/surface.md). It decides what later packets cannot change cheaply: how a call finds its function when the receiver's class is not known, and what of that is in a file's ABI.

## What Changes

Everything is additive: no accepted program changes meaning.

- **Interfaces.** `interface` declarations with abstract functions and properties, default bodies, private helpers and super-interfaces. A value of interface type is a word. `fun interface` with SAM conversion from a lambda. Type parameters on interfaces left this change for `generic-classes` (the owner, 2026-11-16; `design.md`, "For `generic-classes`") and are `E4044` until then.
- **Inheritance.** Single inheritance from `open` and `abstract` classes and any number of interfaces; `override` required and checked against the supertypes' ABI entries; members final by default; `final override`; abstract and open properties; `protected`; `super.f()` and `super<T>.f()`; a subclass constructor calling its superclass's.
- **Construction across the hierarchy** in Kotlin's order, with `this` an object of the constructed class from the first step: a superclass constructor that calls an override sees the subclass's properties as `classes` defines an early read (zero, `false`, `null`, or the `uninitialized property` error).
- **`Any` as the root.** `equals`, `hashCode` and `toString` are the first three members of every class and can be overridden. `==` on class values calls `equals`; identity stays the default and stays inline where no override can exist. The runtime reaches an override through the descriptor's equality, hash and text entries, so `Any`-typed code, `println`, templates and the collections to come see it too.
- **Subtype tests.** `is`, `!is`, `as`, `as?` to and from class and interface types, and `is` facts: `if (x is Circle) x.radius` narrows a stable path, by the pass and the record `smart-casts` left.
- **Object expressions**, `object : Listener { ... }`, as anonymous final classes that capture as closures that own their captures do. SAM conversion is an object expression the compiler writes.
- **Dispatch.** A call of a final member stays the direct call of today. A call of an open member loads its slot from the class's table, at a fixed offset after the object's type descriptor. An interface call finds the interface's table by one probe of a per-class hashed directory before the descriptor. Classes and interfaces have 64-bit ids derived from their names; `is` on a class compares one entry of a display of ancestors. Measured in a scratch model on the reference machine: a virtual call costs the same as a direct call when its branch is predicted (0.76 ns), an interface call 0.25 ns more, `is` of a class 0.02 ns over a field read and of an interface 0.26 ns.
- **The ABI.** A class's and an interface's entry records its supertypes and each member's modifiers. Table positions follow from the entries alone, in a canonical order, so no dependent holds a number that a private member can move, and nothing is resolved at link but sizes. A file's ABI records the entries of the supertypes its exports reach, so a changed base signature rechecks subclasses and their users, and nothing else.
- **Subclass layout without the superclass's.** A class whose superclass is declared in another file reaches its own properties from a base cell the linker fills, as `classes` does for offsets.
- **Hot reload.** Bodies of overrides and default methods are swapped like functions. A reload that changes what a class's tables hold (a supertype, an overridable member's signature, an override added or removed) runs `main` again, as a layout change does.
- **Devirtualization** only within a file: final classes and members, `super` calls, and members of a class private to its file that no class of the file overrides.
- New error codes `E4045` (`InvalidSupertype`), `E4046` (`InvalidOverride`) and `E4047` (`AbstractMemberNotImplemented`) (`E4048`, `TypeArgumentNotAnObject`, left with generic interfaces); new cases of `E4044`, `E4007`, `E4039` and `E2001`.
- `dispatch_timing`, and the `compile_timing` shapes `deep-hierarchies`, `wide-interfaces`, `many-overrides` and `interface-calls`.

Not in scope, each named in the design with what is left ready:

- **Sealed classes and interfaces, data and enum classes, `object` and `companion object` declarations, Kotlin's `when` with `is` branches**: `data-enum-sealed`.
- **Generic classes and generic interfaces** (`class Box<T>`, `interface Source<T>`), with the conventions of overrides and their thunks: `generic-classes`. **Bounds other than markers and variance**: `generics-surface`; this packet fixes how a bounded call dispatches.
- **Member extensions and `@DslMarker`**, which `classes` assigned here: a small packet `member-extensions`, before `toolkit-as-compose`.
- **The exception classes and `ViewModel`**: `exceptions-surface` and `toolkit-as-compose`. **Porting the state library** off `@Embedded`: stage 4.

## Capabilities

### New Capabilities

- `inheritance`: interfaces, class inheritance, overriding, abstract members, `protected`, `super`, the members of `Any`, object expressions and SAM conversion, and what within a file is called without dispatch.

### Modified Capabilities

- `classes`: `==` calls `equals`; a member named like a member of `Any` needs `override`; casts and tests accept subclasses.
- `syntax`: interface declarations, supertype lists, the modifiers, `super`, object expressions; the forms still rejected.
- `type-system`: subtyping between classes and interfaces; tests and casts on class and interface values; `is` facts.
- `extension-functions`: inherited members before extensions.
- `ownership`: interface values are shared like class values.
- `compilation-and-abi`: entries of interfaces, supertypes and modifiers in class entries, the supertypes a file's ABI records, table positions from entries.
- `typed-tree`, `mir`: interface types, virtual and interface calls, upcasts, object expressions.
- `code-generation`: type ids, the tables around a class descriptor, the three calls, subtype tests, entries for overrides of `Any`'s members, convention thunks, base cells.
- `execution`: construction order across a hierarchy, failed casts, `dispatch_timing`.
- `hot-reload`: which edits of a hierarchy swap code and which run `main` again.
- `formatting`: the new declarations printed.
- `standard-library`: `Any`'s members and their defaults for objects.
- `diagnostics` (catalog rows, edited in place): `E4045` to `E4047`, and the rows of `E4044`, `E4007`, `E4039` and `E2001`.

## Impact

- `crates/prism-ast`, `crates/prism-parser` (`parser/classes.rs`, a new `parser/interfaces.rs`), `crates/prism-formatter`: the declarations, modifiers, `super`, object expressions.
- `crates/prism-abi`: `class.rs` (supertypes, modifiers), a new `interface.rs`, reachable supertypes in `lib.rs`.
- `crates/prism-typed-tree`: `Type::Interface`, hierarchy records, `Callee::Virtual` and `Callee::Interface`, upcast and test nodes.
- `crates/prism-typechecker`: new `checker/inheritance.rs` (supertypes, overrides, tables), `checker/interfaces.rs`, `checker/object_expressions.rs`; `types.rs` (the subtype relation), `classes.rs`, `method_calls.rs`, `words.rs`, `flow.rs`, `smart_casts.rs`, `class_initialization.rs`, `captures.rs`.
- `crates/prism-mir`: the two callees, upcasts, tests with class and interface targets.
- `crates/prism-codegen`: a new `tables.rs` (ids, class tables, directories, thunks, entry adapters), `unit.rs`, `lower.rs`, `artifact.rs`, `link.rs`, `reload.rs`, `contract.rs`, `dump.rs`.
- `crates/prism-object` (the tables record, layout version 3), `crates/prism-runtime` (`word.rs`, `type_registry.rs`, `object.rs`).
- `crates/prism-cli`: `watch.rs`, `compile_timing.rs`, a new `dispatch_timing.rs`, about 180 fixtures, the first of them the hierarchy lines of `docs/design/studies/user-code-samples/*.kt`.
- The library's member module of `Any` gains `equals` and three default functions.
- Compile time: one pass per class over its supertypes' members (linear in the table it builds), one memoized probe per inherited member lookup, one set per file for devirtualization; no stage is added.
- Other packets: needs `classes` archived before this is (three of its requirements are modified). `error-returns` and `exceptions-surface` change how a failed cast is raised, not where. Generic interfaces moved to `generic-classes`.
- Decision-log candidates, for the orchestrator: ids of classes and interfaces as constants derived from names, checked at link; tables at fixed offsets around the descriptor, positions from the ABI; a change of a class's tables restarting the program under `--watch`.
