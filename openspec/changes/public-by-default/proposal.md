# Proposal: public-by-default

## Why

[D-007](../../../docs/decision-log.md) gives Prism Kotlin's visibility: this is packet 5 of [`docs/design/surface.md`](../../../docs/design/surface.md) §8. Today a declaration without a modifier is private to its file, so the first error of every multi-file port is `E4001` for a function the other file plainly declares, and every shared declaration costs a changed line. An exported declaration must also write its type where it is declared (`E3001`), which rejects `fun main() = application { … }` once it is public.

It lands in stage 1, after `packages-and-imports`, so that the fixtures stage 2 adds are written once with Kotlin's visibility. It is one of the four flips that cannot be additive (surface.md §8): the sooner, the fewer fixtures it edits.

## What Changes

- **`public` is the default.** A top-level declaration without a modifier is visible in every package. `private` hides it in its file, `internal` in its workspace (or, for a library file, in the library). **BREAKING**: an unmarked declaration was private.
- **`package` visibility keeps its meaning** until `old-surface-removal`: visible in its package's directory. Nothing new is written with it, and that packet's codemod rewrites it to `internal`.
- **Fields follow the same default**, as they already do: an unmarked field is visible wherever its struct is. An unmarked field of an unmarked struct is now visible everywhere.
- **The written-type rule.** Phase 1 reads a declaration's type from its own text: written parameter types; a written return or value type; `Unit` for a block body; the literal's type for a value initialized with a literal, `const` included. A function with an expression body and no return type, or a value with another initializer and no type, is inferred in Phase 2 at every visibility, as only private ones were. **BREAKING**: `E3001` and `E4011` are retired.
- **Such a declaration is usable in its file only.** The ABI records what is written of it and no type, so it still clashes (`E1009`) and shadows. A use from another file is the new `TypeNotWritten` (`E4042`), located at the use, with the declaration as a second location and help quoting the line to write (`package fun help(): Int = 1`). Nothing is reported while it is used in its own file only.
- **Inferred types are kept for that diagnostic alone.** A file's check leaves the types it inferred for such declarations beside its result, in memory and in its check entry. They are in no ABI hash and no key, so no result depends on another file's body.
- **The entry point is not a name of its package.** A top-level `fun main` without a receiver is neither listed for other files nor part of its file's ABI, so two programs of one directory do not clash and do not reach each other.
- **Dumps and listings.** `prism dump-typed-tree` prints a declaration's visibility only when it is not the default, so `private` appears and `public` does not. `prism abi` lists the unmarked declarations, and one without a written type as `(no written type)`.
- **The library writes every modifier.** It already does (298 of 301 declarations; the other three are drop hooks), and a check keeps it so. An `external fun` without a modifier is `public`, which `E4029` rejects.
- **Invariant 1 is reworded** in `AGENTS.md`, `openspec/config.yaml`, `README.md` and the `system-invariants` spec: what crosses a file boundary has a type Phase 1 reads from the declaration's text.

Not in scope: `protected`, member visibility and `private set` (packets 8 and 9); the overridden member's type for an `override` (packet 9); delegates (`by`, packet 13), which the rule already covers as initializers without a written type; removing `package` (`old-surface-removal`); per-declaration ABI hashes (`ROADMAP.md`); a second syntactic source of types, "a call of a non-generic function or constructor", which `design.md` evaluates and leaves out (D11).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `system-invariants`: the default visibility and what Phase 1 requires of a declaration; the requirement on single-file units is replaced under a new name, since its scenario names state the old default.
- `syntax`: the default, the modifiers, which declarations may omit their type, and how scenarios written before the flip are read.
- `type-system`: unmarked declarations used from other files, inference of a declaration without a written type at every visibility, `E4042`, `internal` declarations without a written type.
- `compilation-and-abi`: what Phase 1 extracts, a declaration without a written type in the ABI and its hash, the literal's type, the entry point and hooks left out, inferred types kept for diagnostics, what rechecks.
- `build-cache`: check entries hold the inferred types; no key covers them.
- `package-resolution`: unmarked declarations of a package's other files, the entry point, imports of private and of untyped names, scenarios whose sources now write `private`.
- `extension-functions`: unmarked extensions are visible to other files.
- `diagnostics`: the rendering of `E4042`, a related location in another file; catalog rows (edited in place) for the new `E4042`, the retired `E3001` and `E4011`, and `E1009`, `E4007`, `E4013`, `E4029`.
- `typed-tree`: the dump's visibility prefix.
- `standard-library`: library declarations write their visibility; externals.

## Impact

Counted on 2026-11-15 at `4c878121`, by rewriting a copy of the corpus (`public` written on every unmarked declaration whose type Phase 1 reads today) and running today's `prism check`, `prism run` and the dumps on it (`design.md`, D14):

- **Fixtures: 26 cases of 3,070 change.** 12 expect an unmarked declaration to be hidden (`E4001` in 8, `E4006` in 2, `E1010` in 1, one `E4035` among several in 1); 2 declare one unmarked name in two files of a package (now `E1009`); 10 expect `E3001`; 2 library cases declare unmarked externals. No `stdout.snap`, `stderr.snap`, MIR or layout snapshot changes, and none of the 111 `typed-tree.snap` files with the dump's new prefix rule. Of 7,313 top-level declarations, 6,737 are unmarked.
- **Examples: no source changes.** None of their 83 declarations lacks a written type; the two `main`s of `examples/apps/todo` need the entry point rule.
- **Library: no declaration changes visibility.**
- **Rust: about 20 tests** are named after the private default (`prism-abi` 10, `cache_tests.rs` 3, the parser, the resolver, the AST), and the 15 programs of `crates/prism-cli/tests/benchmarks/`, one directory, share 8 names: their 25 helpers are marked `private`.
- **Type forced by the rule: no line** of the six Kotlin samples as written, of the examples or of the fixtures (D4, D11 for the counts of each variant).

Code: `crates/prism-ast` (the modifier as written), `crates/prism-parser` (the default, the outline), `crates/prism-abi` (every declaration but private ones, types read from text, the retired errors), `crates/prism-resolver` (the entry point in the index), `crates/prism-typechecker` (`checker/declarations.rs`, `bodies.rs`, `imports.rs`, `names.rs`, `calls.rs`, `extensions.rs`, `operator_declarations.rs`, `error.rs`), `crates/prism-typed-tree` (the dump), `crates/prism-cli` (`workspace.rs`, `diagnostics.rs`, `cache.rs`, `main.rs`), `crates/prism-formatter` (reads the modifier from the tree).

ABI and compile time: every unmarked declaration enters its file's ABI, so a signature edit of an unmarked helper rechecks the files that mention a name of its file; marking it `private` keeps it out. A body edit still rechecks nothing. Measured roughly with today's compiler on a loaded machine, exporting every declaration costs 3% to 8% of an uncached check (D12); the shapes `exported-declarations`, `inferred-declarations` and `untyped-uses` are added to `compile_timing`.

It must be applied after `packages-and-imports` is archived, and not at the same time as `overloads`: both edit how a name's candidates are chosen.
