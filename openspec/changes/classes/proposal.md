# Proposal: classes

## Why

[D-004](../../../docs/decision-log.md) makes classes shared objects with Kotlin's syntax, and [D-007](../../../docs/decision-log.md) takes Kotlin's declarations whole. Today the only way to share a value is `Rc(struct)` written by hand, with `.clone()` at every second use, methods as extension functions outside the type, and the errors `E5001`, `E4017`, `E4028` and `E4037` wherever the value is used as Kotlin code uses an object. Stage 2 of the migration ([`docs/design/memory-model.md`](../../../docs/design/memory-model.md)) replaces that with `class`. `object-headers` (stage 1) gave every share a header and a type descriptor, and `uniform-words` gave it a word form, so a class instance can be an object from its first day.

This packet is the surface and the semantic core of stage 2 ([`docs/design/surface.md`](../../../docs/design/surface.md), packet 8). Everything after it in stage 2 builds on a class: interfaces and inheritance, generic classes, data, enum, sealed and value classes, delegation.

## What Changes

Everything is additive: `struct`, `Rc` and every existing program keep working until stage 7.

- **`class` declarations with Kotlin's syntax.** A primary constructor with `val`, `var` and plain parameters and defaults; properties with initializers; `init` blocks; member functions; member properties with getters and setters, `field` and `private set`; secondary constructors; visibility on members and constructors; nested classes; `this`. `class`, `init`, `constructor`, `field`, `get` and `set` are words only where a class reads them, so no existing program changes.
- **An instance is a shared object.** A variable of class type holds a reference. Assigning, passing, returning, capturing and storing a class value share the object with no syntax; `var` properties are writable through any reference; `==` and the new `===` are identity; a class value converts to `Any` without a conversion and is tested and cast back (`is`, `as`); `toString()` and `hashCode()` have Kotlin's defaults.
- **Lowered as the share of a struct** during the hybrid period, by the machinery of `Rc<T>`, with one addition: a use of a class value that would move another value takes a share instead. So `E5001`, `E4017` and `E4037` never fire on a class value, and `E4028` fires only for a captured `var` local, whatever its type, until captured variables are shared (`inline-functions`). A borrow of an object locks the variable that holds the reference and nothing inside the object, so a lambda kept in a local does not make a later property write an error (`E5004` today, through an `Rc`). The design states how every ownership rule treats a class value and why programs that mix classes with structs, references and `Rc` stay sound.
- **Properties of single-owner types keep today's rules for fields of shares** until stage 3: a `String` or `List` property is lent, not copied (`E4017` with help naming `.clone()` where a value is taken), and a `var` property of such a type keeps the field guard.
- **Kotlin's construction order**, with `this` usable from the start. A read of a property before its initialization gives zero, `false` or `null` for a number, a `Boolean` or a nullable, and for any other type is a located run-time error (`uninitialized property`), which becomes `UninitializedPropertyAccessException` with `exceptions-surface`. One linear pass per class removes the check from reads it proves, reports a property no path initializes, and reports a direct read before initialization, as Kotlin does.
- **Members before extensions, and every enclosing receiver implicit.** A member wins over an extension of its name. A bare name resolves through each enclosing receiver, innermost first, where today only the innermost is consulted.
- **The ABI entry of a class** holds its header, its constructors and its non-private members' signatures, with whether each property has default accessors (for smart casts and direct access). It holds no private member, no initializer and no body. A member whose type is not written is listed by name only and is usable in its file; a use from another file is `E4043`.
- **Object layout is in no dependent's code.** Another file reads a stored property at an offset its unit loads from a cell the linker fills. A private property can change without rechecking or regenerating any other file. Measured: a cross-file read through an accessor call costs 0.75 ns more than a direct read, and one through an offset costs at most 0.35 ns more.
- **Hot reload.** Methods and constructors are reloaded like functions. A reload that changes a class's layout runs `main` again in a fresh program.
- **Leak reports name classes** by their declared name and construction site, and a class's descriptor traces the objects its properties hold.
- New error codes: `E4042` (a property not initialized, or read before it is), `E4043` (a member used from another file without a written type), `E4044` (a class or member declaration that breaks a rule of its form).
- `class_timing`, beside `share_timing`; the `compile_timing` shapes `class-objects`, `class-members` and `nested-receivers`.

Not in scope, each with what this packet leaves ready (design, "What comes next"):

- **Generic classes**, compiled once over words: the packet `generic-classes`, right after this one.
- **Function values that can be shared** (a lambda read out of a property as a value, environments as counted objects built in the frame and promoted on store): the packet `shared-function-values`.
- Interfaces and inheritance, overriding the members of `Any`, data, enum, sealed and value classes, `object` and `companion object`, `inner` classes, `by` delegation, `lateinit`, member extensions, `inline` functions, shared captured variables.

## Capabilities

### New Capabilities

- `classes`: class declarations and their members, construction and initialization, what a class value is and how it is shared, compared and printed, nested classes, member visibility, and how the ownership rules treat class values during the hybrid period.

### Modified Capabilities

- `syntax`: the grammar of class declarations, constructors, members, accessors and `init` blocks; `===` and `!==`; the words that stay identifiers.
- `extension-functions`: class members take precedence over extensions; every enclosing receiver is implicit (the requirement "Only the Innermost Receiver Is Implicit" is replaced).
- `ownership`: a class type is `Clone` and never `Copy`; consuming a class value takes a share; what `E5001`, `E4017` and `E4028` mean for class values.
- `references`: borrows of and into objects; `var` properties and the field guard; owning and kept closures capturing class values; class values as arguments of composables.
- `compilation-and-abi`: the ABI entry of a class and what its hash covers; members without a written type; layout outside the ABI.
- `typed-tree`: class types, shares, property accesses, constructor and member bodies, initialization checks.
- `mir`: class values as shares of their contents, the share operation, constructor bodies, initialization checks.
- `code-generation`: class descriptors, objects allocated zeroed, symbols of constructors and members, property offsets loaded from cells filled at link, class types in fingerprints.
- `execution`: construction order, early reads, identity, text and hash defaults, drop order, class names in leak reports.
- `hot-reload`: methods reloaded like functions; a changed class layout runs `main` again.
- `formatting`: class declarations and members printed.
- `diagnostics` (catalog rows, edited in place as its changes always are): the new `E4042`, `E4043` and `E4044`, and the rows of `E2001`, `E4003`, `E4007`, `E4010`, `E4017`, `E4028`, `E4037`, `E5001` and `E5004`.

## Impact

- `crates/prism-lexer`, `crates/prism-ast`, `crates/prism-parser` (and its `outline.rs`), `crates/prism-formatter`: class declarations, members, accessors, `===`.
- `crates/prism-abi`: `ExportedSymbol::Class`, its hash, `AbiType` for class types.
- `crates/prism-typed-tree`: `Type::Class`, `TypeDef::Class`, the share node, bodies of constructors, members and accessors.
- `crates/prism-typechecker`: new `checker/classes.rs` (declarations, members, constructors) and `class_initialization.rs` (the definite-initialization pass); `structs.rs`, `method_calls.rs`, `names.rs`, `ownership.rs`, `properties.rs`, `captures.rs`, `durability.rs`, `types.rs`.
- `crates/prism-mir`: the share rvalue, constructor bodies, class types lowered to shares of contents; `crates/prism-borrowck`: the new rvalue in its visitors, and loans that stop at an object.
- `crates/prism-codegen`: class contents in `layout.rs`, descriptors in `unit.rs`, property offset cells and class layouts in `artifact.rs` and `link.rs`, nominal fingerprints in `contract.rs`, identity in `equality.rs`, layout changes in `reload.rs`.
- `crates/prism-runtime`: a zeroed object allocation, `PanicKind::UninitializedProperty`; `crates/prism-object`: a descriptor flag for classes.
- `crates/prism-cli`: `watch.rs` (a layout change restarts), `compile_timing.rs`, `class_timing.rs`, about 200 fixtures, the first of them ports of the model classes of `docs/design/studies/user-code-samples/*.kt`.
- Compile time: one linear pass per class body (initialization), one hash lookup per member access, one lookup per enclosing receiver for a bare name; no stage is added.
- Other packets: `uniform-words` must be applied first. Secondary constructors and overloaded members are resolved by `overloads`; their task group waits for it. `smart-casts` gains stable `val` properties of classes.
- Decision-log candidates, for the orchestrator: object layout reached through cells filled at link and never compiled into dependents; a class-layout change restarting the program under `--watch`.
