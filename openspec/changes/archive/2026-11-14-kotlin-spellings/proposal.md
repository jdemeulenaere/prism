# Proposal: kotlin-spellings

## Why

[D-005](../../../docs/decision-log.md) decides that where Prism spells something differently from Kotlin for no gain, it takes Kotlin's spelling: in the user-code study the six programs differ from their Kotlin originals in 12.3% of lines as Prism is spelled today and 2.0% with Kotlin's spellings, and gate 1 allows 10%. This is packet 1 of [`docs/design/surface.md`](../../../docs/design/surface.md) §8. It needs nothing from the memory model, so it lands in stage 0, and every fixture written after it can be written once, in the final surface.

## What Changes

The change is additive: every spelling accepted today stays accepted, and means what it meant, until the `old-surface-removal` packet.

- **`@Composable`** marks a composable function (`@Composable fun Screen()`), a composable function type (`@Composable () -> Unit`, `@Composable RowScope.() -> Unit`, `@Composable (() -> Unit)?`), a lambda (`@Composable { ... }`; a lambda is still composable by its expected type without it) and, new, an extension property's getter (`@Composable get() = ...`). `compose fun` and `compose (...) -> ...` stay and mean the same. The parser turns both spellings into the one flag every later stage already reads, so the checker, the ABI hash, the compose transform and the dumps cannot tell them apart.
- **`Boolean`** names the boolean type; `Bool` stays accepted as the same type.
- **The compiler prints Kotlin's spellings**: a type is printed `Boolean` and `@Composable () -> Unit` in diagnostics, dumps and ABI text, and `E4008` speaks of `@Composable`. No source of an existing fixture changes; the snapshots that print a type are blessed again.
- **`const val`** at top level: a `val` of type `Int`, `Double`, `Boolean`, `Char` or `String` whose initializer is a constant expression (`E4038` otherwise). Other files read it as they read any top-level value; nothing is inlined.
- **`++` and `--`**, prefix and postfix, on locals, fields, properties and indexed elements, with Kotlin's values (`x++` is `x` before the change, `++x` after). Built in for `Int` and `Double`; they were reserved and rejected (`E2001`).
- **Annotations in Kotlin's syntax**: arguments (`@OptIn(ExperimentalMaterial3Api::class)`, `@Suppress("UNUSED_PARAMETER")`), use-site targets (`@file:JvmName("Utils")`, `@get:JvmName("x")`), and annotations on parameters, types, expressions, local declarations and accessors as well as on declarations and fields.
- **A set of annotations is accepted and ignored** in every file, so that their lines port unchanged: `@OptIn`, `@Stable`, `@Immutable`, `@Preview`, `@Suppress`, `@Deprecated` and the `@Jvm...` family. Any other name is an error naming it (`E4001`). The library's own six annotations keep their rules (`E3002`, `E4029`).

**BREAKING**, for programs that relied on a rejection: `x++` and `@Stable fun f()` in a workspace file are now accepted.

Not in scope (other packets of the surface design): numeric types, packages and imports (so `@Composable` needs no import yet), visibility, classes and `annotation class` declarations, `inc` and `dec` operator functions (packet 13), formatting rules beyond printing the new forms (`kotlin-format`).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `syntax`: `@Composable` on function declarations and function types; annotations with arguments and use-site targets, and where they may stand; `++` and `--` as operators; the `const` modifier.
- `type-system`: `Boolean` and `Bool` as one type, printed `Boolean`; `@Composable` and `compose` function types as one type; constant expressions of a `const val`; typing of `++` and `--`.
- `compose`: composables spelled `@Composable`, composable getters, lambdas marked `@Composable`.
- `standard-library`: which annotations exist (the library's, `@Composable`, the ignored set), and unknown ones rejected.
- `compilation-and-abi`: spellings and ignored annotations outside the ABI; `const` and composable getters inside it.
- `typed-tree`: how an increment is recorded.
- `execution`: what `++`, `--` and `const val` do when a program runs.
- `formatting`: the new forms printed as written.
- `mir`, `code-generation`, `operators`: the scenarios that quote a printed `Bool`.
- `system-invariants`: the compose invariant names `@Composable fun`.
- `diagnostics` (catalog rows, edited in place as its changes always are): `E2001`, `E3002`, `E4001`, `E4002`, `E4003`, `E4008`, and the new `E4038`.

## Impact

- `crates/prism-lexer`: one token per annotation, with its target and argument text.
- `crates/prism-ast`, `crates/prism-parser`: annotations on files, parameters, types, expressions, statements and accessors; `@Composable` folded into `is_compose`; `const`; `ExprKind::Increment`.
- `crates/prism-abi`: `Boolean`; `const` and composable getters in entries; `E3002` only for the library's annotations.
- `crates/prism-typechecker`: annotation names, constant expressions, increments, `Boolean`, the lambda annotation.
- `crates/prism-typed-tree`: the printed spellings of types. `crates/prism-mir`, `crates/prism-compose-transform`, `crates/prism-codegen`: no change of behaviour; their snapshots print `Boolean`.
- `crates/prism-formatter`: prints the new forms as written, and nothing else (the formatter is being reworked by `kotlin-format`).
- `AGENTS.md` §2 and `openspec/config.yaml`: invariant 6 reworded to name `@Composable fun`.
- Compile time: no stage or analysis is added. Each annotation costs one name comparison, each increment what a compound assignment costs, each `const val` one walk of its initializer.
