# Proposal: packages-and-imports

## Why

[D-007](../../../docs/decision-log.md) gives Prism Kotlin's packages and imports: this is packet 4 of [`docs/design/surface.md`](../../../docs/design/surface.md) §8. Today each file is a module, a sibling is imported by its file name and another package by a path (`import /prism/compose/ui`), and no library name is in scope without an import. None of the 191 import lines of the user-code study ports, and every multi-file port must be told which file declares what.

It lands in stage 1 so that the fixtures stage 2 adds are written once, with Kotlin's imports. It also sets what a file depends on for the rest of the project: the names it mentions, which is the form Rust packages will take ([interop](../../../docs/design/interop.md) §5).

## What Changes

- **A package is a namespace.** The files of `a.b` are the `.prism` files of `<root>/a/b/`. A file sees the non-private declarations of its package's other files without an import. The directory must still match the `package` declaration, which is what discovers the root with no marker file.
- **Kotlin's imports**: `import a.b.C`, `import a.b.*` and `import a.b.C as D`, for functions, values, types and extensions.
- **Default imports**: `kotlin.*`, `kotlin.annotation.*`, `kotlin.collections.*`, `kotlin.comparisons.*`, `kotlin.io.*`, `kotlin.ranges.*`, `kotlin.sequences.*` and `kotlin.text.*`. **BREAKING**: `println(1)` and `listOf(1)` in a file without imports were `E4001`, and now resolve.
- **Kotlin's resolution order**: explicit imports, then the package, then star imports, then the defaults.
- **The package index.** An outline pass lists each file's package, imports and top-level names without parsing a body; a package's index is the outlines of its files, cached by content. A file that cannot be outlined is an error for its package (`E2001`). **BREAKING**: an unimported sibling was never read.
- **What is compiled.** A file is parsed, checked and compiled when a name resolves into it, starting from the entry file. The other files of a referenced package are outlined and nothing more.
- **Compilation avoidance by mentioned name.** A file's check key covers, for each name it mentions, where the name is declared and that file's ABI hash. The member module stops being an input of every file.
- **Two files of a package declaring one non-private name is an error** (`E1009`), as is an import that names nothing (`E1010`).
- **Members need no import.** A field of a value is usable wherever the value is, as in Kotlin, from the definition its ABI records. **BREAKING**: `E4014` is retired.
- **The bundled library moves under Kotlin's and Compose's package names**: `kotlin`, `kotlin.io`, `kotlin.collections`, `kotlin.system`, `androidx.compose.runtime` and its `snapshots` package, `androidx.compose.ui` and its `graphics`, `unit`, `text`, `layout`, `semantics` and `node` packages, `androidx.compose.foundation` and its `layout`, `shape`, `text` and `selection` packages, `androidx.compose.material3`, and `prism`, `prism.compose` and `prism.compose.ui` for what has no Kotlin name. The roots `kotlin`, `kotlinx`, `androidx` and `prism` are reserved (`E1008`). `design.md` maps every current module and declaration to its package.
- **`internal`**, Kotlin's modifier: visible in the whole workspace, or for a library file in the whole library. The toolkit's shared plumbing, which `package` visibility kept inside `prism.compose`, needs it once its files are in five packages.
- **Root-anchored and sibling imports stay accepted** until `old-surface-removal`, as imports of every non-private name of their file; `import /prism/<module>` reaches the files that took over that module. No existing fixture source is edited for this change, except the few whose outcome was the old rule.
- **Build cache, `--explain-cache`, hot reload and the resolver** follow: a cached index entry per package, library files shown by their new paths, a watch session watching the directories of the packages a program references, each directory read once.

Not in scope: the default visibility, the written-type rule and the removal of `package` visibility (`public-by-default`, the next packet); importing a nested name (an enum entry, with packet 12); overloads (packet 6: until then a name resolves in the first level that declares it); Rust packages and `.kt` sources (the index and the keys leave room); rewriting fixtures and examples to the new imports (the stage 7 codemod).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `package-resolution`: packages as namespaces, Kotlin's imports, the outline and the package index, what is reached, the reserved roots, directory reads.
- `syntax`: the import forms, the `internal` modifier.
- `type-system`: the levels a top-level name resolves through, `internal` visibility, members without an import.
- `extension-functions`: extensions resolved through the same levels.
- `compilation-and-abi`: what Phase 1 binds type names through, what Phase 2 reads, compilation avoidance by mentioned name, a definition's visibility in the ABI.
- `build-cache`: check keys, index entries, what `--explain-cache` lists.
- `hot-reload`: watched files and directories, a change to a file that is only outlined.
- `standard-library`: the library's packages and files, default imports, legacy module paths, member files, how scenarios written before the move are read.
- `diagnostics`: help naming the import of an unresolved name; catalog rows (edited in place) for `E1002`, `E1003`, `E1006`, `E1008`, `E4007`, `E4012`, the new `E1009` and `E1010`, and `E4014` retired.
- `formatting`: the new import forms and `internal` printed as written.
- `system-invariants`: the wording of the export boundary and of what an artifact depends on.

## Impact

What it invalidates, counted on 2026-11-14 over 2,786 fixture cases:

- **Sources: about 18 of 3,033.** 8 fixtures expect a library name to be unresolved without an import, 5 expect `E4014`, 4 test that library files import what they use, and 1 has a sibling that cannot be read. No directory among the 49 that hold two or more `.prism` files declares one non-private name twice, and no fixture writes a dotted import.
- **Snapshots: 49 files** name a library file or declaration by its path (18 `stderr.snap`, 12 `typed-tree.snap`, 10 `mir.snap`, 5 `composed-mir.snap`, 2 `stdout.snap`, 1 `instances-mir.snap`, 1 `layout.snap`), blessed again when the files move.
- **Rust: 46 files** name a library path (`cache_tests.rs` 64 times, `run_cli_tests.rs` 50, `library_tests.rs` 33), and the intrinsic catalog, the member module list and `COMPOSE_RUNTIME_MODULE` name modules by path.
- **Specs: 194 lines in 18 specs** name a library path. The requirements whose behaviour changes are modified here; the others are read through one rule ("Scenarios Written Before the Library Moved") until the codemod.

Code: `crates/prism-parser` (import forms, `internal`, the outline), `crates/prism-ast`, `crates/prism-resolver` (index, scopes, the graph), `crates/prism-library` (files, packages, legacy table), `crates/prism-abi` (binder, `internal`, a definition's visibility), `crates/prism-typechecker` (levels, visibility, members), `crates/prism-cli` (keys, cache entries, `--explain-cache`, watch), `crates/prism-formatter`, `library/` (23 files in 22 packages for today's 9 modules).

Compile time: one lexing pass per file of each referenced package, cached by content; one hash lookup per distinct name a file mentions, per package in its scope. Three `compile_timing` shapes are added (`package-files`, `mentioned-names`, `star-imports`).

It must not be applied at the same time as `numeric-tower`: both edit every library file.
