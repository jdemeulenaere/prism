# Proposal: data-enum-sealed

## Why

A Kotlin model is a `data class`, a closed set of states is a `sealed interface` with `data object` and `data class` leaves matched by `when (state) { is ... }`, and a fixed set of choices is an `enum class`. Prism has none of them: it has its own `struct` (a value held inline, moved and borrowed) and its own algebraic `enum` matched by constructor patterns, and every one of these Kotlin forms is `E2001` today. Two things wait on this packet (row 12 of `docs/design/surface.md` §8): the flag day of `kotlin-collections`, whose owner decided that the 90 or so fixture cases and the examples holding `List<SomeStruct>` go from `struct` to `data class` once, there (its D5, answered 2026-11-16); and gate 1, whose six study programs declare 7 data classes, 2 sealed interfaces, a `data object`, an enum class and 8 `copy` calls (`design.md`, "The study programs' lines").

## What Changes

- **Data classes**: `data class Todo(val id: Int, val title: String)`, generic ones included (`data class Pair<out A, out B>`), with Kotlin's generated `equals`, `hashCode`, `toString`, `copy` with named and default arguments, and `componentN`, each with Kotlin's exact results (checked against Kotlin 2.1). A data class is an object of a final class (the memory model's "it boxes for now"); its equality, hash and text are entries of its type descriptor generated from its layout, as a Rust record's will be (`interop.md`).
- **Identity of data classes** (for the owner, design D5): `===` on a data class whose properties are all `val` is rejected with help naming `==`, as Kotlin rejects it on value classes, so that storing such values inline later stays invisible; everywhere else identity is Kotlin's.
- **Destructuring through `componentN`**: `val (a, b) = pair`, `for ((k, v) in map)` (once maps exist), `{ (a, b) -> }`, with `_` and written types; `componentN` as an `operator` member or extension. Destructuring a `struct` keeps its field names until stage 7.
- **Enum classes**: entries with constructor arguments, properties, members, `name`, `ordinal`, `toString()`, `hashCode()`, `compareTo` and `<`, `entries`, `valueOf` (raising Kotlin's `IllegalArgumentException` message). Entries with bodies, enum classes implementing interfaces, nested enum classes and untyped body properties left this packet at its review (the owner's decision) for `enum-class-bodies`, and are `E2001` saying what to write. An enum value is its ordinal in typed code and a narrow immediate with a registered type id in a word, so an enum in an `Any`, a list or a map key allocates nothing (D9).
- **Objects**: `object`, `data object` (`toString()` its name, Kotlin's hash), nested objects and `companion object`, each one instance made on first access as a top-level value is.
- **Sealed classes and interfaces**: direct subtypes declared in the sealed type's file (`surface.md` §1), listed in its ABI entry so that any file's `when` is exhaustive without reading another file's body.
- **Kotlin's `when`**: branch conditions `is T`, `!is T`, `in e`, `!in e` and values beside today's patterns, Kotlin 2.2's guard (`is Success if s.refreshing ->`), smart casts of the subject in its branches, exhaustiveness over sealed hierarchies, enum classes, `Boolean` and nullables; a `when` statement over a sealed type or an enum class must be exhaustive, as in Kotlin 1.7 and later; a subject that no branch matches at run time raises Kotlin's `NoWhenBranchMatchedException`.
- **Composables keep objects**: a parameter of a class, interface, object or data class type is kept by a share and compared by identity, an all-`val` data class by `==`, an enum class by its value (D8).
- **`hashCode()` on numbers, `Char` and `Boolean`** in typed code, Kotlin's formula (the rejection D-017 listed goes).
- **Type aliases**: `typealias Name<T> = Type` at top level, expanded at each use; a separable group (D13).
- Not here: value classes (`value-classes`, with the toolkit's `Dp`, `Color` and `Size`, D15); enum `values()` (arrays), `enumValues<T>()` (`reified`); sealed subtypes in other files; properties declared in an enum entry's body; function types as data class properties (`shared-function-values`). Today's `struct` and `enum` stay accepted until stage 7's codemod (D14).

## Capabilities

### New Capabilities

- `enum-classes`: Kotlin's enum classes: declaration, entries, their properties and members, `name`, `ordinal`, `entries`, `valueOf`, equality, hash, text and order, their word form, and costs.

### Modified Capabilities

- `classes`: data classes and their generated members, identity of data classes, objects, data objects and companion objects; the study programs' data classes.
- `inheritance`: sealed classes and interfaces, the same-file rule.
- `patterns`: Kotlin's `when` conditions, exhaustiveness over sealed types and enum classes, exhaustive `when` statements, destructuring through `componentN` in declarations, loops and lambdas.
- `type-system`: type aliases; enum class values as words.
- `syntax`: the declaration forms, `when` conditions, destructuring lambda parameters, `typealias`; the forms no longer rejected.
- `compose`: objects, data classes and enum class values as keepable parameters.
- `code-generation`: data class descriptor entries, enum class words, object storage.
- `execution`: the texts, hashes and errors of the new forms; their costs against targets.
- `compilation-and-abi`: the ABI entries of data classes, enum classes, objects, sealed types and type aliases.
- `hot-reload`: objects, enum classes and sealed hierarchies across reloads.
- `formatting`: the new declarations printed.
- `standard-library`: `hashCode()` of numbers, `Char` and `Boolean`.
- `generics`: data classes, objects and enum classes as type arguments.

The diagnostics catalog's rows are edited in place by the tasks, and `E4050` is added there (design D17).

## Impact

- `crates/prism-lexer`, `crates/prism-parser` (`parser.rs` `parse_declaration_after_annotations`, `parser/classes.rs`, `parse_when_branch`, `parse_pattern`, lambda headers), `crates/prism-ast` (`ClassDecl`, `WhenPattern`, a `TypeAliasDecl`), `crates/prism-formatter`.
- `crates/prism-abi` (`class.rs` entries: the `data`, `sealed` and `enum` kinds, entries, subtypes, objects, aliases).
- `crates/prism-typechecker` (`checker/classes.rs`, `inheritance.rs`, `patterns.rs`, `statements.rs` `infer_when`, `smart_casts.rs`, `exhaustiveness.rs`, `words.rs`, `operator_declarations.rs`, `names.rs`), `crates/prism-typed-tree` (an enum class type, generated members), `crates/prism-mir` (`build/pattern.rs`, `build/control_flow.rs`), `crates/prism-codegen` (`glue.rs`, `equality.rs`, `tables.rs`, `layout.rs`, `representation.rs`, `unit.rs` top-level storage), `crates/prism-runtime` (two error kinds), `crates/prism-compose-transform/src/stability.rs`.
- `library/prism/core` (a member file's `hashCode()` of scalars); `examples/apps/todo` (`Filter` as an enum class).
- New tests: `data_programs.rs` (generator with a Kotlin oracle), `data_timing.rs`, `compile_timing` shapes; fixtures under `classes`, `enum-classes`, `inheritance`, `patterns` and the other specs touched.
- Run time: a data class costs what a class costs (construction 9.1 ns against 1.8 for today's struct of three properties, measured); `==` and `hashCode` are glue (targets in D20); an enum costs what today's enum costs. Compile time: per data class, members derived from its header and glue per layout; targets in D19.
- Decision-log candidates for the orchestrator: data class identity (D5); enum classes as immediates (D9); class values kept by composables (D8); `struct` and `enum` kept until stage 7 (D14).
