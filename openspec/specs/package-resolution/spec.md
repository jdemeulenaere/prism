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

### Requirement: Import Resolution and Workspace Anchoring
The resolver MUST resolve a root-anchored or sibling import into a concrete, verified `.prism` file on disk, and a package import into a package ("Package Imports"). A root-anchored import of two or more segments whose first segment is `prism` MUST instead resolve to the library files that took over that module (`standard-library`, "Legacy Module Paths"), whatever the workspace root holds. Import paths MUST consist of identifier segments only.

#### Scenario: Root-anchored import with leading slash
- **WHEN** a source file declares `import /core/fmt`
- **THEN** the target resolves to `<workspace_root>/core/fmt.prism`

#### Scenario: Sibling import without leading slash
- **WHEN** a file in `<workspace_root>/app/ui/` declares `import widgets`
- **THEN** the target resolves to `<workspace_root>/app/ui/widgets.prism`

#### Scenario: Import of a library module
- **WHEN** a source file declares `import /prism/system`
- **THEN** the target is the library file `kotlin/system/Process.prism`, which took over that module, and an import of a module the library never had (`import /prism/nothing`) fails with `FileNotFound` (`E1002`), naming the bundled library

#### Scenario: Target file does not exist
- **WHEN** an import targets a non-existent file on disk
- **THEN** resolution MUST fail with diagnostic `FileNotFound` (`E1002`)

#### Scenario: Import attempting directory traversal
- **WHEN** an import path contains `.` or `..` path segments (`import ../x`, `import ./x`, `import /a/../x`)
- **THEN** parsing MUST fail with a syntax error (`E2001`) whose message says import paths cannot contain `.` or `..` and suggests a root-anchored import

#### Scenario: Invalid import path rejected by resolution
- **WHEN** a file imports itself by a root-anchored or a sibling import
- **THEN** resolution MUST reject the import with `InvalidImportPath` (`E1006`)

#### Scenario: Import target escaping workspace boundary
- **WHEN** an import resolves to a path outside the discovered workspace root (such as through a symlink)
- **THEN** resolution MUST reject the target with `WorkspaceBoundaryViolation` (`E1005`)

### Requirement: Import-Directed Compilation Isolation
The compiler MUST parse, check and compile only the files reached from the entry file: a file is reached when it declares a name that a reached file mentions and that file's scope gives it, or when a reached file names it in a root-anchored or sibling import. Every other file of a referenced package MUST only be outlined.

#### Scenario: Unimported sibling files ignored
- **WHEN** an entry file imports `widgets.prism` in the same directory where `draft.prism` also exists without being imported
- **THEN** `draft.prism` is outlined for its package's index, and is not parsed, checked or compiled: an error in one of its bodies is not reported

#### Scenario: Package visibility across packages rejected
- **WHEN** a file in package `app.ui` imports a file in package `app.models` and accesses a declaration marked with `package` visibility
- **THEN** the compiler MUST emit a visibility access error

#### Scenario: A file is reached through a name
- **WHEN** `app/main.prism` declares `package app` and `fun main(): Int = button()`, `app/widgets.prism` declares `package fun button(): Int = 1`, `app/extra.prism` declares `package fun unused(): Int = 2`, and `prism check --explain-cache app/main.prism` runs
- **THEN** its file lines name `app/widgets.prism` and `app/main.prism`, and not `app/extra.prism`

### Requirement: Dependency Graph and SCC Cycle Decomposition
The resolver MUST build the dependency graph of the reached files, with an edge from a file to each file that declares a name it mentions or that it imports by path, and decompose cycles into Strongly Connected Components (SCCs).

#### Scenario: Mutually recursive sibling imports
- **WHEN** file `a.prism` imports `b` and file `b.prism` imports `a`
- **THEN** both files are grouped into a single SCC cluster of size 2, and declaration extraction succeeds in Phase 1

#### Scenario: Two files of a package that use each other
- **WHEN** `app/a.prism` declares `package app` and `package fun ping(n: Int): Int = if (n == 0) 0 else pong(n - 1)`, and `app/b.prism` declares `package app` and `package fun pong(n: Int): Int = ping(n)`, with no import
- **THEN** both files are grouped into a single SCC cluster of size 2, and `prism check app` succeeds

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
The root packages `kotlin`, `kotlinx`, `androidx` and `prism` MUST name the bundled library (`standard-library`), never the workspace. A workspace file whose `package` declaration's first segment is one of them (`package prism.ui`, `package androidx.compose.ui`) MUST be rejected with `ReservedPackage` (`E1008`), whose help suggests renaming the package. A package import under one of them MUST resolve in the library alone.

#### Scenario: A workspace package named prism rejected
- **WHEN** `/workspace/prism/util.prism` declares `package prism`, or `/workspace/prism/ui/view.prism` declares `package prism.ui`, and either is checked
- **THEN** resolution fails with `ReservedPackage` (`E1008`)

#### Scenario: A workspace directory named prism is not imported
- **WHEN** `/workspace/prism/system.prism` exists and `/workspace/app/main.prism` declares `import /prism/system`
- **THEN** the import resolves to the bundled module `prism/system`, and the workspace file is not read

#### Scenario: A root file named prism is an ordinary module
- **WHEN** `/workspace/prism.prism` declares no package and `/workspace/main.prism` declares `import /prism`
- **THEN** the import resolves to `/workspace/prism.prism`, whose module path is `prism`

#### Scenario: A copy of the library's sources is not the library
- **WHEN** the compiler repository's `library/` directory is copied to `/copy/library/` and `prism check /copy/library/kotlin/io/Console.prism` runs
- **THEN** resolution fails with `ReservedPackage` (`E1008`): the sources are compiled only as the bundled library, embedded in the executable

#### Scenario: A workspace directory under a reserved root is not a package
- **WHEN** `/workspace/androidx/compose/runtime/Mine.prism` exists and `/workspace/app/main.prism` declares `import androidx.compose.runtime.remember`, or declares `package kotlin.text` in a file of `/workspace/kotlin/text/`
- **THEN** the import resolves to the library's `remember` and the workspace file is not read, and the package declaration is rejected with `E1008`

### Requirement: Library Files Resolve Only Library Imports
A library file MUST resolve every name and import in the library alone: its package's other files, library packages and the default imports. A package import naming no library declaration MUST be rejected with `E1010`, and a root-anchored or sibling import of anything but a library file with `FileNotFound` (`E1002`). Library files MUST NOT take part in workspace root discovery, the root consistency check (`E1004`) or boundary checks (`E1005`).

#### Scenario: A library file imports a workspace module
- **WHEN** a library test module declares `import /app/util`
- **THEN** resolution fails with `FileNotFound` (`E1002`), saying that library files import only library modules

#### Scenario: A library file imports a workspace package
- **WHEN** a library test module declares `import app.util.helper`, where the workspace has a package `app.util`
- **THEN** resolution fails with `E1010`, saying that the library has no package `app.util`

### Requirement: Library Files Are Shown by Module Path
Diagnostics, `--explain-cache` and runtime error locations MUST show a library file by its module path followed by `.prism` (`kotlin/collections/Collections.prism`), which no workspace file can be shown by.

#### Scenario: A diagnostic in a library file
- **WHEN** a library test module `prism/test` has a type error on line 3
- **THEN** the diagnostic's location reads `prism/test.prism:3:<column>`

### Requirement: Files of a Package Share a Namespace
The files of the package `a.b` MUST be the `.prism` files directly in `<root>/a/b/`, and those of the root package the files directly in the root. A file MUST see every declaration of its package's other files that is not private, without an import, as it sees its own.

#### Scenario: A declaration of another file of the package
- **WHEN** `app/widgets.prism` declares `package app` and `package fun button(): Int = 1`, and `app/main.prism` declares `package app` and `fun main(): Int = button()`, with no import
- **THEN** `prism check app/main.prism` succeeds, the call resolving to `app/widgets::button`

#### Scenario: A private declaration stays in its file
- **WHEN** `app/widgets.prism` declares `package app` and `fun secret(): Int = 1`, and `app/main.prism` declares `package app` and `fun main(): Int = secret()`
- **THEN** the type checker emits `E4001` for `secret`

#### Scenario: Files of the root package
- **WHEN** `/workspace/util.prism` declares `public fun twice(n: Int): Int = n * 2` and `/workspace/main.prism` declares `fun main(): Int = twice(2)`, neither with a package declaration
- **THEN** `prism check /workspace/main.prism` succeeds

#### Scenario: An entry given under another case
- **WHEN** on a file system that ignores case, `app/main.prism` declares `package app`, `package fun helper(): Int = 1` and `fun main(): Int = helper()`, and a Rust test of the resolver builds the graph of `app/Main.prism`
- **THEN** the graph holds one workspace file, `app/main.prism` as its directory lists it, which depends on no other: the entry is not a second file of its own package

### Requirement: A Directory Holds One Package
Every `.prism` file of a directory whose package a program references MUST declare the package that the directory's path from the workspace root gives. A file that declares another one MUST fail resolution with `PackageHeterogeneity` (`E1003`), naming the file, whether or not a name resolves into it.

#### Scenario: A stray file in a referenced package
- **WHEN** `app/main.prism` declares `package app` and `fun main() {}`, and `app/old.prism` declares `package legacy`
- **THEN** `prism check app/main.prism` fails with `E1003`, naming `app/old.prism`

### Requirement: Package Imports
`import a.b.C` MUST bring the declarations named `C` of the package `a.b` into the file: a path of two or more segments separated by dots, the last being the name and the others the package. A package that neither a directory under the root nor the library gives, or that has no non-private declaration of that name, MUST fail resolution with `UnresolvedImport` (`E1010`), whether or not the name is used.

#### Scenario: Importing one name
- **WHEN** `lib/text.prism` declares `package lib`, `public fun shout(s: &String): String = s.clone()` and `public fun whisper(s: &String): String = s.clone()`, and `app/main.prism` declares `package app`, `import lib.shout` and `fun f(): String = shout("a") + whisper("a")`
- **THEN** `shout` resolves to `lib/text::shout`, and the type checker emits `E4001` for `whisper`

#### Scenario: An import that names nothing
- **WHEN** a file of that workspace declares `import lib.nothing`, or `import nowhere.thing`
- **THEN** resolution fails with `E1010`, saying that the package `lib` declares no `nothing`, or that there is no package `nowhere`

#### Scenario: An import of a private name
- **WHEN** `lib/text.prism` also declares `fun hidden(): Int = 1`, and a file of another package declares `import lib.hidden`
- **THEN** resolution fails with `E1010`, saying that `hidden` is private to `lib/text.prism`

### Requirement: Star Imports
`import a.b.*` MUST bring every non-private declaration of the package `a.b` into the file, below the file's package imports and its own package. A package that neither a directory under the root nor the library gives MUST be `E1010`.

#### Scenario: Importing a package
- **WHEN** `app/main.prism` of that workspace declares `import lib.*` and `fun f(): String = shout("a") + whisper("a")`
- **THEN** `prism check app/main.prism` succeeds

#### Scenario: The package wins over a star import
- **WHEN** `lib/text.prism` declares `public fun label(): Int = 1`, `app/names.prism` declares `package app` and `package fun label(): Int = 2`, and `app/main.prism` declares `package app`, `import lib.*` and `fun main() { println(label()) }`
- **THEN** `prism run app/main.prism` prints `2`

### Requirement: Import Aliases
`import a.b.C as D` MUST bring the declarations named `C` of `a.b` into the file under the name `D`, and MUST NOT bring the name `C`.

#### Scenario: An aliased import
- **WHEN** `app/main.prism` declares `import lib.shout as yell` and `fun f(): String = yell("a") + shout("a")`
- **THEN** `yell` resolves to `lib/text::shout`, and the type checker emits `E4001` for `shout`

### Requirement: Root-Anchored and Sibling Imports Bring Their File's Names
Until `old-surface-removal`, `import /a/b` and `import b` MUST stay accepted. Each MUST bring every non-private declaration of its file into the importing file at the level of star imports, and MUST make that file part of the program whether or not one of its names is mentioned. An import of one segment without a slash MUST be a sibling import.

#### Scenario: A root-anchored import beside a package import
- **WHEN** `app/main.prism` declares `import /lib/text`, `import lib.shout` and `fun f(): String = shout("a")`
- **THEN** the file typechecks, and no `E4012` is reported for the one declaration reached twice

#### Scenario: An unused root-anchored import still checks its file
- **WHEN** `lib/broken.prism` declares `public fun bad(): Int = "s"`, and `app/main.prism` declares `import /lib/broken` and mentions none of its names
- **THEN** `prism check app/main.prism` reports the `E4005` of `lib/broken.prism`

### Requirement: The Package Index Is Built From Outlines
Resolving a name in a package MUST need only the outline of each of the package's files: its package declaration, its imports, and the name, kind, receiver type name and visibility of each top-level declaration, read without parsing a function body, an initializer or a default value. A file MUST be parsed only when it is reached ("Import-Directed Compilation Isolation").

#### Scenario: An outlined file's bodies are not read
- **WHEN** `app/draft.prism` declares `package app` and `package fun draft(): Int = "not an int"`, `app/main.prism` declares `package app` and `fun main(): Int = 1`, and `prism check --explain-cache app/main.prism` runs
- **THEN** the check succeeds, and its file lines name `app/main.prism` alone

#### Scenario: The outline of every source agrees with its parse
- **WHEN** a test of `prism-parser` outlines every `.prism` file of the fixture corpus, of `examples/` and of `library/` that parses
- **THEN** each outline lists exactly the top-level declarations of the parsed file, with their names, kinds, receiver type names and visibilities, and the same package and imports

### Requirement: A File That Cannot Be Outlined Fails Its Package
A file whose top-level declarations cannot be delimited (brackets that do not balance, or text at top level that begins no declaration) MUST be an error of every program that references its package: `E2001` at the file, whether or not a name resolves into it. An error inside a body that leaves the declarations delimited MUST NOT fail the outline.

#### Scenario: A sibling that cannot be outlined
- **WHEN** `app/draft.prism` holds `!!! THIS IS COMPLETELY BROKEN SYNTAX &&& !!!` beside `app/main.prism`, which declares `package app` and `fun main(): Int = 1`
- **THEN** `prism check app/main.prism` reports `E2001` in `app/draft.prism`

#### Scenario: An error inside a body does not fail the outline
- **WHEN** `app/draft.prism` declares `package app` and `package fun draft(): Int { return 1 + }`, and `app/main.prism` declares `package app` and `fun main(): Int = 1`
- **THEN** `prism check app/main.prism` succeeds, and a file that calls `draft()` reports the `E2001` of `app/draft.prism`

### Requirement: Two Files of a Package Do Not Declare One Name
Two files of a package MUST NOT both declare a non-private value or type of one name, nor one a function and the other a value or type of its name: resolution MUST fail with `ConflictingPackageDeclarations` (`E1009`), naming both files. Functions of one name, and extensions of one name and receiver, MAY be declared by several files: they are overloads, and those of equal parameter types are `E4012` at a call both accept. A private declaration MUST clash with nothing outside its file.

#### Scenario: A name declared by two files
- **WHEN** `app/a.prism` and `app/b.prism` both declare `package app` and `package val limit: Int = 1`, and `app/main.prism` declares `package app` and `fun main() {}`
- **THEN** `prism check app/main.prism` fails with `E1009`, naming `limit`, `app/a.prism` and `app/b.prism`

#### Scenario: Private names and extensions of different receivers do not clash
- **WHEN** `app/a.prism` declares `fun helper(): Int = 1` and `package fun Int.label(): String = "i"`, and `app/b.prism` declares `fun helper(): Int = 2` and `package fun String.label(): String = "s"`, both in the package `app`
- **THEN** `prism check app` succeeds

#### Scenario: A struct and a value of one name in two files
- **WHEN** `app/a.prism` declares `package struct Gap : Copy { val size: Int }` and `app/b.prism` declares `package val Gap: Int = 0`, both in the package `app`
- **THEN** `prism check app` fails with `E1009`

#### Scenario: Functions of one name in two files
- **WHEN** `app/a.prism` declares `package app` and `package fun helper(x: Int): Int = 1`, `app/b.prism` declares `package app` and `package fun helper(x: String): Int = 2`, and `app/main.prism`, of the same package, declares `import /prism/core`, `import a`, `import b` and `fun main() { println(helper(1) + helper("s")) }`; and when `app/b.prism` declares `package fun helper(x: Int): Int = 2` instead
- **THEN** the first program prints `3`, and for the second `prism check app/main.prism` reports `E4012` at `helper(1)`, naming `app/a` and `app/b`

### Requirement: Default Imports
Every file MUST see, below its star imports, the non-private declarations of Kotlin's default packages: `kotlin`, `kotlin.annotation`, `kotlin.collections`, `kotlin.comparisons`, `kotlin.io`, `kotlin.ranges`, `kotlin.sequences` and `kotlin.text`. A package among them that the bundled library does not have yet MUST contribute nothing.

#### Scenario: Library names that need no import
- **WHEN** a file without imports declares `fun main() { println(listOf(1, 2).map { x -> x + 1 }.size) }` and runs with `--check-allocations`
- **THEN** it prints `2`, and the exit status is 0

#### Scenario: A library name outside the defaults
- **WHEN** a file without imports declares `fun main() { exitProcess(3) }`, and the same file then declares `import kotlin.system.exitProcess`
- **THEN** the first is rejected with `E4001` for `exitProcess`, and the second exits with status 3

### Requirement: Directories Are Read Once
A check, a run or a reload MUST list each directory at most once and read each file at most once, however many names resolve into them: the directory of each package that a reached file references, through its own package or an import, and no other. It MUST NOT read the directory of a package no reached file references, nor walk the workspace.

#### Scenario: Unreferenced packages are not read
- **WHEN** a workspace holds `app/main.prism`, which declares `import lib.shout`, `lib/text.prism` and a directory `big` of 1,000 files, and a Rust test of the resolver counts the directory listings and file reads of building the graph of `app/main.prism`
- **THEN** it lists `app` and `lib` once each, reads `app/main.prism` and `lib/text.prism` once each, and never lists `big`
