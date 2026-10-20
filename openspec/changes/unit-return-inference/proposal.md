# Proposal: unit-return-inference

## Why

A `public` or `package` function with a block body must today write `: Unit` (`public fun greet(name: String): Unit { ... }`), because the type checker rejects it without one (`E4011`), although Phase 1 already records it as returning `Unit`. Kotlin needs no `: Unit` on any block body. The user agreed item **C6** of the post–Milestone 2 review (`docs/milestone-2-review-notes.md`, user, 2026-10-20): "a block-bodied function without a return type returns `Unit`, `public` and `package` ones included (Kotlin's rule)". It also settles the open `ROADMAP.md` item "Unify the missing-return-type rule", where Phase 1 (`E3001`) and the type checker (`E4011`) disagree on exactly this case.

## What Changes

- **A block-bodied function without a return type returns `Unit` at every visibility**: plain functions, extensions, `operator` functions and `compose fun`s alike, as private ones already do. `public fun greet(name: String) { println(name) }` is valid, its importers see `greet` as returning `Unit`, and `prism abi` prints it as returning `Unit`.
- **Exported expression bodies still declare their type**: `public fun twice(x: Int) = x * 2` stays an error (`E3001` from Phase 1, `E4011` from the type checker alone), because its type would come from its body. The two stages now apply one rule; `E4011` narrows to expression bodies, with help that names both fixes (declare the type, or use a block body).
- **The single-file compilation unit invariant is amended** (user direction 2026-10-20): exported declarations declare explicit parameter types, and explicit return types except that a block body without one returns `Unit`, which Phase 1 reads from the syntax alone. `AGENTS.md` §2 and `openspec/config.yaml`'s summary follow.
- **`return value` in a block body without a return type** is a return type mismatch (`E4005`) as it is in a private one today, with help saying that such a body returns `Unit` and suggesting the type to declare. Return types are never inferred from `return` statements.
- **Library declarations without a body** (`intrinsic`, `external`) without a return type return `Unit` at every visibility, as Phase 1 and the intrinsic catalog already read them.
- **`: Unit` written or not is the same signature**: same ABI hash, same typed tree. `prism fmt` keeps whatever was written (it neither adds nor removes `: Unit`).
- **Migration**: the redundant `: Unit` of block-bodied functions in `library/` and `examples/` is removed, so the shipped code reads as Kotlin.
- **Not in scope**: inferring exported expression bodies' types (it would make Phase 1 read bodies); omitting the type of an exported top-level `val` (`E3001` unchanged); function types (`() -> Unit` keeps its result).

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `system-invariants`: the explicit-types scenario of "Single File as Compilation Unit and Explicit Export Boundaries" allows a block body without a return type, which returns `Unit`.
- `syntax`: "Mandatory Explicit Types on Exported Declarations" gains the block-body rule and its scenario.
- `type-system`: `E4011` only for exported expression bodies; a block body without a return type returns `Unit` at every visibility; `return value` in such a body is `E4005`.
- `compilation-and-abi`: Phase 1 records an exported block body without a return type as `Unit`, with the same hash as one writing `: Unit`; a cross-file call of such a function.
- `formatting`: a written `: Unit` is kept, and none is added.

## Impact

- `crates/prism-typechecker/src/checker.rs` (`function_signature_symbol`; the help of a `return` in an unannotated block body), `crates/prism-typechecker/src/error.rs` (`MissingReturnType` doc and message), `crates/prism-cli/src/diagnostics.rs` (the `E4011` and `E4005` help, the `E3001` help); the `E3001` and `E4011` rows of `openspec/specs/diagnostics/spec.md`'s catalog and the note below them, edited in place (the catalog holds no requirement).
- `crates/prism-abi` unchanged in behaviour; its tests gain the same-hash scenario.
- Tests: `checker.rs`'s `test_exported_function_missing_return_type_e4011`, `cli_workspace_tests.rs`'s `test_cli_binary_missing_return_type_e4011`, new fixtures under `crates/prism-cli/tests/fixtures/{type-system,compilation-and-abi,syntax,system-invariants,formatting}/`.
- `library/prism/**/*.prism` and `examples/**` (removed `: Unit`), `AGENTS.md` §2, `openspec/config.yaml` context line.
- Compile time: none; the rule is a different branch of one existing match per declaration.
