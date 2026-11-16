# Proposal: class-constructors-and-overloads

## Why

`classes` left out its task group 9: a class may declare one member function per name and no secondary constructor (`E4010` and `E4044` today). Kotlin's collections need both, and `kotlin-collections` starts as soon as this lands: `MutableList` declares `add(index, element)` beside the `add(element)` it inherits from `MutableCollection`, `addAll` likewise, and `ArrayList` and `HashMap` have several constructors. Ported view models and exception classes use them too. Two differences from Kotlin that earlier reviews recorded sit in the same code and are fixed with it.

## What Changes

- **Overloaded member functions** in classes, interfaces and object expressions: several members of one name told apart by their parameter types, chosen at a call as top-level functions and extensions are chosen (`overloads`: shape, then types, each argument checked once, the most specific candidate, `E4041`). A class's member set of a name holds what it declares and what it inherits; a subclass extends an inherited set, an interface's overloads meet a class's, and an override overrides the member of its name whose parameter types it has.
- **Members before extensions, per signature, as Kotlin applies it**: the members of a name are the first level of a call's candidates and the extensions the next, so a member that accepts the call wins and an extension is reached when no member does. An extension in the class's file with the name and parameter types of a member stays `E4010`; one with other parameter types is accepted.
- **Table keys and symbols** (D-015, D-019): a member keeps the key `name()` and the symbol `m::m.C.name` unless its name is overloaded where it is introduced, when both carry its parameter types (`add(Int, E)`). An override takes the key of what it overrides. No existing program changes a key, a symbol, a slot or a table.
- **Secondary constructors**: `constructor(...) : this(...)`, and in a class without a primary constructor, constructors that call `super(...)` or nothing (`: super()` implied). Kotlin's order: the delegate's arguments, the delegate, then the body; in a class without a primary constructor the superclass's construction, the property initializers and `init` blocks, then the body. A class's constructors are one overload set at `C(...)`, at `this(...)`, and at a subclass's supertype call or `super(...)`. **New grammar**: `: super(...)` after a constructor's parameters.
- **The initialization pass over constructor bodies**: a property without an initializer assigned on every path of every constructor that does not delegate (`E4042`), a `val` assigned at most once and never by a delegating constructor's body (`E4003`), a direct read before assignment rejected (`E4042`), and an object zeroed when a raise site can come before every property is written (`error-unwinding`).
- **Errors**: `E4044` for a constructor that does not delegate where a primary constructor exists, for a delegation cycle and for a missing `super(...)` whose superclass has no constructor without arguments; `E4045` for a supertype written with arguments in a class without a primary constructor. No new code.
- **Two fidelity fixes**: a lambda passed where both a `fun interface` overload and a function-type overload fit chooses the function type, as Kotlin does (`E4041` today); after `x is Named` on an `x: Shape`, a member of `Shape` is still found (`E4006` today), looked up in the narrowed type, then in the other known types and the declared type.
- **Hot reload**: a member or a constructor that becomes overloaded changes its symbol, which the reload reports as it reports a function's; a key that changes changes the class's tables, which runs `main` again (D-019).
- **Not in scope**: a class joining two inherited members of one name and different parameter types under one key from two supertypes that each declare the name once (rejected with `E4046`, "not supported yet"; D4 of the design), `@JvmOverloads`, named constructors' `invoke`, property overloads, secondary constructors in object expressions (Kotlin has none either).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `classes`: overloaded member functions; secondary constructors, their delegation, order and overload choice; the initialization pass over constructor bodies; the rejection of secondary constructors removed.
- `inheritance`: overriding by signature among overloads; overload sets inherited and extended, across a class and its interfaces; a superclass's constructor chosen among several; `super(...)` in a class without a primary constructor.
- `extension-functions`: members before extensions per signature.
- `type-system`: a lambda prefers a function-type overload to a `fun interface` one; the members of the declared type after a type test.
- `syntax`: `: super(...)` after a secondary constructor's parameters.
- `compilation-and-abi`: table keys of overloaded members.
- `code-generation`: symbols of overloaded members and constructors.
- `hot-reload`: a member or constructor that becomes overloaded.

## Impact

- `crates/prism-parser` and `crates/prism-ast` (`super(...)` delegation), `crates/prism-formatter` (printing it).
- `crates/prism-typechecker`: `checker/classes.rs` (member sets, constructors), `checker/overloads.rs` (members as a level, constructors as a set, the lambda tie-breaker), `checker/method_calls.rs`, `checker/names.rs`, `checker/inheritance.rs` (keys, overrides by signature), `checker/smart_casts.rs`, `class_initialization.rs`, `types.rs` (keys from ABI entries).
- `openspec/specs/diagnostics/spec.md`: the catalog rows of `E4044`, `E4045` and `E4046` gain the uses this change adds.
- `crates/prism-typed-tree/src/hierarchy.rs` (keys), `crates/prism-codegen` (symbols, constructor forms).
- Tests: fixtures under `classes/`, `inheritance/`, `type-system/`, `extension-functions/`, `hot-reload/`; `crates/prism-cli/tests/hierarchy_programs.rs` extended; a `compile_timing` shape.
