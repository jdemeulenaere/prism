## MODIFIED Requirements

### Requirement: Single File as Compilation Unit and Explicit Export Boundaries
Any `.prism` source file MUST compile independently into native machine code, with default private visibility and explicit types on exported boundaries. A file is a module: it MUST see the declarations of another file only through an import of that file, whether or not the two share a directory, and no name of the bundled library without an import, the built-in types and their members aside.

#### Scenario: Default private visibility
- **WHEN** a declaration omits a visibility modifier
- **THEN** it is visible only within its declaring source file

#### Scenario: Explicit types on exported signatures
- **WHEN** a declaration is marked `public`, `internal` or `package`
- **THEN** it MUST specify explicit parameter types and an explicit return type to permit independent Phase 1 ABI extraction, except that a function with a block body and no return type returns `Unit`, a type Phase 1 reads from the syntax alone (user direction 2026-10-20)

#### Scenario: Block-bodied exports return Unit
- **WHEN** `lib/greet.prism` declares `public fun greet(name: String) { println(name) }` without a return type, and `app/main.prism` imports `/lib/greet` and calls `greet("Ada")`
- **THEN** both files check, Phase 1 records `greet` as returning `Unit` without reading its body, and the program prints `Ada`; `public fun twice(x: Int) = x * 2` is still rejected, since its type would come from its body

#### Scenario: A file sees only the files it imports
- **WHEN** `app/names.prism` and `app/main.prism` share a directory and a package, and `app/main.prism` uses a `package` function of `app/names.prism`, or `println`, without importing `names`, or `/prism/core`
- **THEN** each use is an unresolved name (`E4001`), and the help of `println` names the import to add (user decision 2026-11-15, D-013)

### Requirement: Zero Mandatory Build Files and Zero Marker Files
A Prism workspace MUST require no build configuration files (`build.gradle`, `Cargo.toml`, `CMakeLists.txt`) and no marker files (`.prism-root`, `.git`). The build graph MUST be readable from the files themselves: a file's dependencies are the files its import lines name, `import /core/fmt` from the root and `import doo` beside the importing file, and the library's two member files, which declare the members of the built-in types, with no index of a directory and no analysis of the names a file uses.

#### Scenario: Pure path workspace root discovery
- **WHEN** the compiler discovers a project root
- **THEN** it derives the root path strictly by matching the file path against its declared package statement

#### Scenario: A file that nothing imports is not part of the build
- **WHEN** a directory holds a program's files and a file that none of them imports, whatever that file contains
- **THEN** the compiler never reads it, and it can neither break the program nor cause any of its files to be checked again

### Requirement: Deterministic Hermetic Builds and Compilation Avoidance
The compilation artifact of any source file MUST be a pure, deterministic function of the file content, direct import ABI hashes, compiler version, and target triple.

#### Scenario: Identical inputs produce cache hit
- **WHEN** none of the compilation inputs have changed
- **THEN** compilation MUST be avoided completely
