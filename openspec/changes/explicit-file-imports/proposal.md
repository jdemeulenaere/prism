# Proposal: explicit-file-imports

## Why

The user decided ([D-013](../../../docs/decision-log.md)) that a file is a module and sees only the files it imports, and that files stay small. `packages-and-imports`, archived the same day, went the other way: a declaration of any file of a directory was visible without an import, the compiler outlined every file of a package to find where a name came from, a broken file that nothing used failed the build, and a run's cost grew with the size of a package instead of with what a file used. In the user's words: "I really don't like the complexity and prefer the old syntax where we would explicitly import the files we were depending on", and "the 'file is a compilation unit' is meant to make building super fast, and huge files go against that."

This change undoes that change's semantics and keeps what did not depend on them, then splits the bundled library into small files so that the principle is true of the library first.

## What Changes

- **A file sees only what it imports. BREAKING** against `packages-and-imports`: no visibility between the files of a directory without an import, no default import (`println` needs `import /prism/core`), and built-in types with their members in scope everywhere, as before.
- **Imports are the two original forms**: `import /a/b` from the root and `import b` beside the importing file. **BREAKING**: dotted imports (`import a.b.C`), star imports and `import ... as` are removed. A dotted import is `E1006` with help naming the file import to write; a star or an alias is `E2001`.
- **Removed**: the package index and the outline pass, name resolution by level, dependencies by mentioned name (the table of implied names, mention keys), the reserved roots `kotlin`, `kotlinx` and `androidx`, the library's Kotlin package names, the legacy import table, the watch of outlined files and package directories, `E1009` and `E1010`, and "members need no import": `E4014` and the original rule for extensions return.
- **Kept**: `internal` visibility (visible within one root: the workspace, or the bundled library); a type the file may not name hides its fields; an entry given under another case is one file; `E1003`'s wording for a file without a package; a unit entry that holds its file's summary; syntax trees shared between a graph and its store; the `resolve` line of `--timings`.
- **A file that nothing imports is never read**: a broken draft beside a program breaks nothing, in a check, a run or a watch session. A file's check key is its content and the ABI hashes of the files it imports.
- **The bundled library is split into small files**, 68 where there were 23, under the reserved root `prism` and Compose's module split: `/prism/core`, `/prism/core/...`, `/prism/collections/...`, `/prism/compose/{runtime,ui,foundation,layout,material3}/...`, one component or concept per file after Compose's own source files (`button`, `text`, `column`, `padding`, `remember`, `state`). No file exceeds 200 lines, which a library test enforces. **BREAKING**: `import /prism/collections` and `import /prism/compose/<module>` name directories, not files; the error lists the files to choose from.
- **Every Prism source of the repository is converted** to explicit imports of the small files: the library, `examples/`, and every fixture and session.
- **The per-file cost is measured and reduced** where it is contained, since a UI program now loads many small units: the figures per unit are recorded in `design.md`.

Not in scope: classes and overloads (their packets build on a file's direct imports); precompiling the library with the compiler (D-009); Rust packages, which will be imported by path like a file (D-008).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `package-resolution`: only imported files are read; the import forms; the reserved root `prism` alone; packages as namespaces, the index, outlines, default imports and `E1009`/`E1010` removed.
- `syntax`: the two import forms; star imports and aliases rejected.
- `type-system`: two imports giving a name; `E4014` again; `internal` across the files of a root; resolution by level and named variants removed.
- `extension-functions`: extensions resolved through the file and its imports.
- `compilation-and-abi`: types bound through direct imports; compilation avoidance by direct imports' ABI hashes; member modules as inputs of every workspace file; mention names and definition visibility removed.
- `build-cache`: check keys over direct imports; `--explain-cache`; index entries removed.
- `hot-reload`: the program's files and its unresolved imports' targets are watched, nothing else.
- `standard-library`: the library's files and their size limit, member files, library files importing what they use, the reading rule for scenarios written before the split; Kotlin's and Compose's package names and legacy module paths removed.
- `diagnostics`: help naming the file to import; catalog rows edited in place (`E1002`, `E1003`, `E1006`, `E1008`, `E2001`, `E4007`, `E4012`, `E4014` live again, `E1009` and `E1010` retired).
- `formatting`: imports printed and sorted as the two forms.
- `system-invariants`: a file sees only what it imports; the build graph is read from the files; an artifact depends on direct imports' ABI hashes.
- `execution`: what the `resolve` line of `--timings` measures.

## Impact

- Code: `crates/prism-parser` (imports, no outline), `crates/prism-ast`, `crates/prism-resolver` (graph by imports; `index.rs` and `scope.rs` deleted), `crates/prism-library` (file list, member modules, one reserved root), `crates/prism-abi` (binder over direct imports, no definition visibility), `crates/prism-typechecker` (`imports.rs`, `names.rs`, `scope.rs`, `members.rs`: one import layer, `E4014`, the member scope), `crates/prism-cli` (workspace, cache keys and entries, `--explain-cache`, watch, the import help), `crates/prism-codegen` (test support).
- Sources: `library/` (68 files), `examples/`, about 3,100 fixture cases whose imports name the split library, and the snapshots that show a library path.
- Specs: twelve, by delta; sixteen scenarios that state package behaviour inside requirements this change modifies are deleted from the main specs with the code, since a MODIFIED block cannot drop a scenario.
- Documents: `AGENTS.md` invariants 1 to 3 and the spec lines of §3, `openspec/config.yaml`, `docs/guide/prism-for-kotlin-developers.md`, `README.md`, `ROADMAP.md`.
- Compile time: resolving an import is one path lookup; nothing is indexed, outlined or looked up by name. A UI program loads more, smaller units; the per-unit cost of a warm start is the figure this change measures and reduces.
