# Package Resolution & Zero-Marker Root Discovery

## Purpose
The package resolution subsystem discovers the workspace root without configuration or marker files and resolves file-level imports into a deterministic dependency graph.

## Requirements

### Requirement: Pure Path Workspace Root Discovery
The resolver MUST deterministically discover the workspace root by comparing the entry source file's filesystem path against its declared package statement.

#### Scenario: Matching nested package declaration
- **WHEN** a file located at `/workspace/app/ui/views.prism` declares `package app.ui`
- **THEN** the workspace root resolves to `/workspace`

#### Scenario: Root-level file with empty package
- **WHEN** a file located at `/workspace/main.prism` declares an empty package or omits the `package` declaration
- **THEN** the workspace root resolves to `/workspace`

#### Scenario: Package declaration exceeds directory depth
- **WHEN** a file located at `/app/main.prism` declares `package foo.bar.baz`
- **THEN** resolution MUST fail with diagnostic `PackagePathMismatch` (`E1001`)

#### Scenario: Directory path does not match declared package
- **WHEN** a file located at `/workspace/app/ui/views.prism` declares `package app.models`
- **THEN** resolution MUST fail with diagnostic `PackagePathMismatch` (`E1001`)

#### Scenario: Strict case-sensitivity enforcement
- **WHEN** a file is located in directory `/workspace/App/UI` on a case-insensitive filesystem but declares `package app.ui`
- **THEN** resolution MUST reject the path and emit `PackagePathMismatch` (`E1001`)

#### Scenario: Relative entry path resolved before root discovery
- **WHEN** a file at `/workspace/app/ui/main.prism` declares `package app.ui` and is checked by a relative path (`main.prism`, `./main.prism` or `../ui/main.prism`) from a current directory other than the workspace root, or its directory is checked as `.`
- **THEN** the path is first made absolute against the current directory, so the workspace root resolves to `/workspace` exactly as for the absolute path, and diagnostics show file paths relative to the current directory when they lie inside it

#### Scenario: An entry given under another case
- **WHEN** on a file system that ignores case, `app/main.prism` declares `package app` and `import helper`, `app/helper.prism` declares `import main`, and a Rust test of the resolver builds the graph of `app/Main.prism`
- **THEN** the graph holds two workspace files, `app/main.prism` as its directory lists it and `app/helper.prism`: the entry is the file its importer names, not a second copy of it

### Requirement: Import Resolution and Workspace Anchoring
The resolver MUST resolve each import to a verified `.prism` file on disk, a sibling or a root-anchored one, or, when no such file exists, to a directory of that path holding a `Cargo.toml`, a Rust module (`rust-interop`). A root-anchored import of two or more segments whose first segment is `prism` MUST instead resolve to the bundled library file of that path. Import paths MUST consist of identifier segments only.

#### Scenario: Root-anchored import with leading slash
- **WHEN** a source file declares `import /core/fmt`
- **THEN** the target resolves to `<workspace_root>/core/fmt.prism`

#### Scenario: Sibling import without leading slash
- **WHEN** a file in `<workspace_root>/app/ui/` declares `import widgets`
- **THEN** the target resolves to `<workspace_root>/app/ui/widgets.prism`

#### Scenario: Import of a library module
- **WHEN** a source file declares `import /prism/system`
- **THEN** the target is the bundled file `prism/system`, and an import of a file the library does not have (`import /prism/nothing`) fails with `FileNotFound` (`E1002`), naming the bundled library

#### Scenario: Import of a Rust crate
- **WHEN** a source file declares `import /core` or, beside it, `import core`, the workspace holds `core/Cargo.toml` and no `core.prism`
- **THEN** the target is the Rust module of the directory `<workspace_root>/core`, whose module path is `core`, and the directory's other files are read by cargo alone

#### Scenario: Target file does not exist
- **WHEN** an import targets a non-existent file on disk
- **THEN** resolution MUST fail with diagnostic `FileNotFound` (`E1002`)

#### Scenario: Import attempting directory traversal
- **WHEN** an import path contains `.` or `..` path segments (`import ../x`, `import ./x`, `import /a/../x`)
- **THEN** parsing MUST fail with a syntax error (`E2001`) whose message says import paths cannot contain `.` or `..` and suggests a root-anchored import

#### Scenario: Invalid import path rejected by resolution
- **WHEN** a file imports itself by a root-anchored or a sibling import
- **THEN** resolution MUST reject the import with `InvalidImportPath` (`E1006`)

#### Scenario: A dotted import names the import to write
- **WHEN** a file declares `import shop.models.Order`, as a Kotlin file would, or `import shop.models.first`
- **THEN** parsing fails with a syntax error (`E2001`) at the first dot, whose message says that an import names a file, written `import /shop/models` from the root or `import models` beside the importing file, and `/shop/models/first` or `first` for the second

#### Scenario: A directory is not imported
- **WHEN** a file declares `import /prism/compose/material3`, a directory of the bundled library, or `import /shop` where the workspace holds the directory `shop` with no `Cargo.toml` and no `shop.prism`
- **THEN** resolution fails with `FileNotFound` (`E1002`), and for the library directory its help lists the files of that directory, each as the import to write

#### Scenario: Import target escaping workspace boundary
- **WHEN** an import resolves to a path outside the discovered workspace root (such as through a symlink)
- **THEN** resolution MUST reject the target with `WorkspaceBoundaryViolation` (`E1005`)

### Requirement: Import-Directed Compilation Isolation
The compiler MUST load and compile only files that are transitively reachable via `import` statements from the entry file.

#### Scenario: Unimported sibling files ignored
- **WHEN** an entry file imports `widgets.prism` in the same directory where `draft.prism` also exists without being imported
- **THEN** `draft.prism` is not inspected, parsed, or compiled

#### Scenario: Package visibility across packages rejected
- **WHEN** a file in package `app.ui` imports a file in package `app.models` and accesses a declaration marked with `package` visibility
- **THEN** the compiler MUST emit a visibility access error

#### Scenario: A sibling's declaration needs its import
- **WHEN** `app/names.prism` declares `package app` and `package fun label(): Int = 2`, and `app/main.prism`, of the same package and with no import, declares `fun main() { println(label()) }`
- **THEN** the type checker emits `E4001` for `label`, and the program prints `2` once `app/main.prism` declares `import names`

### Requirement: Dependency Graph and SCC Cycle Decomposition
The resolver MUST build an import dependency graph and decompose cycles into Strongly Connected Components (SCCs).

#### Scenario: Mutually recursive sibling imports
- **WHEN** file `a.prism` imports `b` and file `b.prism` imports `a`
- **THEN** both files are grouped into a single SCC cluster of size 2, and declaration extraction succeeds in Phase 1

### Requirement: CLI Directory Scanner Homogeneity
When running batch analysis on a folder (`prism check <dir>`), the scanner MUST verify that all direct `.prism` files declare the identical package.

#### Scenario: Homogeneous folder
- **WHEN** all `.prism` files directly inside `/workspace/app/ui/` declare `package app.ui`
- **THEN** the directory scan succeeds

#### Scenario: Conflicting package declaration in same folder
- **WHEN** a file inside `/workspace/app/ui/` declares `package app.other`
- **THEN** the scanner MUST reject the batch check with `PackageHeterogeneity` (`E1003`)

### Requirement: CLI Workspace Analysis and Dependency-Ordered Validation
The compiler CLI `prism check` command MUST accept either an individual source file or a directory path, executing workspace root discovery, import resolution, SCC cycle grouping, and Phase 1 ABI verification in topological dependency order.

#### Scenario: Single entry file with transitive dependency resolution
- **WHEN** user executes `prism check <file.prism>` on an entry source file that imports sibling or root modules
- **THEN** the CLI discovers the workspace root, parses the entry file, recursively loads all transitively imported modules under import-directed isolation, validates the dependency graph, and verifies ABI extraction for all reachable files in topological order

#### Scenario: Directory check with package homogeneity
- **WHEN** user executes `prism check <dir>` targeting a package directory
- **THEN** the CLI scans the directory, asserts that all `.prism` files in the directory share an identical package declaration, resolves internal and external dependencies, and validates all contained files

#### Scenario: Circular dependency diagnostic error reporting
- **WHEN** user executes `prism check` on source files containing mutually recursive or cyclical imports
- **THEN** the CLI groups the files into an SCC cluster and extracts Phase 1 ABIs for all cluster members in topological order without error

#### Scenario: Workspace root multi-package analysis
- **WHEN** user executes `prism check <workspace_root>` on a workspace directory containing multiple package subdirectories
- **THEN** the CLI recursively scans all packages, builds the global dependency graph without requiring marker files, and validates all source units in topological order

#### Scenario: Symlink escaping workspace boundary rejected
- **WHEN** an entry file or directory entry points to a symlink resolving outside the discovered workspace root
- **THEN** the CLI rejects the target with `WorkspaceBoundaryViolation` (`E1005`)

### Requirement: The Reserved Root Package
The root package `prism` MUST name the bundled library (`standard-library`), never the workspace. A workspace file whose `package` declaration's first segment is `prism` (`package prism`, `package prism.ui`) MUST be rejected with `ReservedPackage` (`E1008`), whose help suggests renaming the package.

#### Scenario: A workspace package named prism rejected
- **WHEN** `/workspace/prism/util.prism` declares `package prism`, or `/workspace/prism/ui/view.prism` declares `package prism.ui`, and either is checked
- **THEN** resolution fails with `ReservedPackage` (`E1008`)

#### Scenario: A workspace directory named prism is not imported
- **WHEN** `/workspace/prism/system.prism` exists and `/workspace/app/main.prism` declares `import /prism/system`
- **THEN** the import resolves to the bundled file `prism/system`, and the workspace file is not read

#### Scenario: A root file named prism is an ordinary module
- **WHEN** `/workspace/prism.prism` declares no package and `/workspace/main.prism` declares `import /prism`
- **THEN** the import resolves to `/workspace/prism.prism`, whose module path is `prism`

#### Scenario: A copy of the library's sources is not the library
- **WHEN** the compiler repository's `library/` directory is copied to `/copy/library/` and `prism check /copy/library/prism/core.prism` runs
- **THEN** resolution fails with `ReservedPackage` (`E1008`): the sources are compiled only as the bundled library, embedded in the executable

#### Scenario: Other roots are the workspace's
- **WHEN** `/workspace/kotlin/text.prism` declares `package kotlin` and `public fun shout(): Int = 1`, and `/workspace/app/main.prism` declares `import /kotlin/text` and calls `shout()`
- **THEN** `prism check /workspace/app/main.prism` succeeds: only the root `prism` is reserved

### Requirement: Library Files Resolve Only Library Imports
A library file MUST resolve its imports only to library files: a sibling import to a file of its own directory, a root-anchored import to a file under `/prism`. Any other import MUST be rejected with `FileNotFound` (`E1002`). Library files MUST NOT take part in workspace root discovery, the root consistency check (`E1004`) or boundary checks (`E1005`).

#### Scenario: A library file imports a workspace module
- **WHEN** a library test module declares `import /app/util`
- **THEN** resolution fails with `FileNotFound` (`E1002`), saying that library files import only library modules

### Requirement: Library Files Are Shown by Module Path
Diagnostics, `--explain-cache` and runtime error locations MUST show a library file by its module path followed by `.prism` (`prism/collections/map.prism`), which no workspace file can be shown by.

#### Scenario: A diagnostic in a library file
- **WHEN** a library test module `prism/test` has a type error on line 3
- **THEN** the diagnostic's location reads `prism/test.prism:3:<column>`

### Requirement: Only Imported Files Are Read
A check, a run or a reload MUST read the entry files and the files their imports reach, each once, and no other file of the workspace. It MUST list a directory only to verify the exact case of a path it resolves, each directory at most once, and MUST NOT walk the workspace. A file's dependencies MUST be exactly the files its import lines name, and the member modules of the bundled library (`standard-library`).

#### Scenario: Files that nothing imports are not read
- **WHEN** a workspace holds `app/main.prism`, which declares `import /lib/text`, `lib/text.prism`, `app/draft.prism` and a directory `big` of 1,000 files, and a Rust test of the resolver counts the directory listings and file reads of building the graph of `app/main.prism`
- **THEN** it reads `app/main.prism` and `lib/text.prism` once each, lists `app`, `lib` and the root at most once each, and neither reads `app/draft.prism` nor lists `big`

#### Scenario: A broken file that nothing imports breaks nothing
- **WHEN** `app/main.prism` declares `package app`, `import widgets` and a `main` that prints `title()` of `app/widgets.prism`, and `app/draft.prism`, which no file imports, holds text that does not parse, or declares `package other`, or declares a public `title` of its own
- **THEN** `prism run app/main.prism` prints the title in each case, and `prism check --explain-cache app/main.prism` lists `app/widgets.prism` and `app/main.prism` and no `app/draft.prism`

### Requirement: A Grouped Import Is One Import per Name
A grouped import line (`syntax`, "Grouped Imports") MUST resolve exactly as its expansion, one import line per name in written order: every rule of "Import Resolution and Workspace Anchoring" and "Only Imported Files Are Read" applies to each name, and the file's direct imports, its graph and what it reads MUST be those of the expansion.

#### Scenario: A group resolves as its lines
- **WHEN** `app/main.prism` declares `import /lib/{text, math}` and `import {model, view}`, and a Rust test of the resolver builds its graph, and the graph of the same file with `import /lib/text`, `import /lib/math`, `import model` and `import view` instead
- **THEN** both graphs hold the same files, and `app/main.prism`'s direct imports are `lib/text.prism`, `lib/math.prism`, `app/model.prism` and `app/view.prism` in that order in both

#### Scenario: A grouped program runs
- **WHEN** `app/main.prism` declares `package app`, `import /prism/{core}`, `import /lib/{text, math}` and a `main` that prints `twice(1)` of `lib/math.prism` and `greet()` of `lib/text.prism`
- **THEN** `prism run --check-allocations app/main.prism` prints `2` and the greeting

#### Scenario: A missing name in a group
- **WHEN** `app/main.prism` declares `import /lib/{text, nothing}` where `lib/text.prism` exists and `lib/nothing.prism` does not, or `import /prism/compose/material3/{text, nothing}`
- **THEN** `prism check app/main.prism` fails with `FileNotFound` (`E1002`) for `/lib/nothing`, or `/prism/compose/material3/nothing`, located at `nothing` in `app/main.prism`

#### Scenario: A directory named in a group
- **WHEN** `app/main.prism` declares `import /prism/compose/{material3}`
- **THEN** resolution fails with `FileNotFound` (`E1002`) for `/prism/compose/material3`, whose help lists the files of that directory, as for `import /prism/compose/material3`

#### Scenario: A file imports itself in a group
- **WHEN** `app/main.prism` declares `import {helper, main}`
- **THEN** resolution fails with `InvalidImportPath` (`E1006`) located at `main`

#### Scenario: A name imported twice
- **WHEN** `app/main.prism` declares `import /lib/{text, text}` and `import /lib/text`, and calls `greet()` of `lib/text.prism`
- **THEN** it checks with no error: the three imports name one file, which the file imports once

### Requirement: Import Errors Name Their Place
A `FileNotFound` (`E1002`), `WorkspaceBoundaryViolation` (`E1005`) or `InvalidImportPath` (`E1006`) of an import MUST be shown at the import's place: the importing file, line and column of the import line, or of the name in a group, since a grouped name's path is not written whole in the file.

#### Scenario: A missing file is shown at its import
- **WHEN** `app/main.prism` declares `package app` and, on line 5, `import /lib/nothing`, and `prism check app/main.prism` runs from the workspace root
- **THEN** the diagnostic `error[E1002]` shows `--> app/main.prism:5:1` and quotes the import line, with a caret under its first column; a name in a group is shown at its own column

### Requirement: A Rust Module Is Built Once per Graph
The graph of a program MUST ask for the binding records of all its Rust modules at once, after every Prism file is reached, so that one build serves them all; a Rust module MUST import nothing and see no member module. A module whose crate does not build or whose records cannot be read MUST be `E1011` at the import that names it.

#### Scenario: Two files import one crate
- **WHEN** `ui/main.prism` and `ui/view.prism` both declare `import /core`
- **THEN** the graph holds one Rust module `core`, and cargo is started at most once
