## MODIFIED Requirements

### Requirement: Single File as Compilation Unit and Explicit Export Boundaries
Any `.prism` source file MUST compile independently into native machine code, with default private visibility and explicit types on exported boundaries.

#### Scenario: Default private visibility
- **WHEN** a declaration omits a visibility modifier
- **THEN** it is visible only within its declaring source file

#### Scenario: Explicit types on exported signatures
- **WHEN** a declaration is marked `public`, `internal` or `package`
- **THEN** it MUST specify explicit parameter types and an explicit return type to permit independent Phase 1 ABI extraction, except that a function with a block body and no return type returns `Unit`, a type Phase 1 reads from the syntax alone (user direction 2026-10-20)

#### Scenario: Block-bodied exports return Unit
- **WHEN** `lib/greet.prism` declares `public fun greet(name: String) { println(name) }` without a return type, and `app/main.prism` imports `/lib/greet` and calls `greet("Ada")`
- **THEN** both files check, Phase 1 records `greet` as returning `Unit` without reading its body, and the program prints `Ada`; `public fun twice(x: Int) = x * 2` is still rejected, since its type would come from its body

### Requirement: Zero Mandatory Build Files and Zero Marker Files
A Prism workspace MUST require no build configuration files (`build.gradle`, `Cargo.toml`, `CMakeLists.txt`) and no marker files (`.prism-root`, `.git`).

#### Scenario: Pure path workspace root discovery
- **WHEN** the compiler discovers a project root
- **THEN** it derives the root path strictly by matching the file path against its declared package statement

#### Scenario: A package's files are found by its name
- **WHEN** the compiler needs the declarations of the package `a.b`
- **THEN** it reads the `.prism` files of the directory `a/b` under the discovered root, and no index, manifest or marker file in the workspace

### Requirement: Deterministic Hermetic Builds and Compilation Avoidance
The compilation artifact of any source file MUST be a pure, deterministic function of the file content, the declaring files and ABI hashes of the names it mentions, compiler version, and target triple.

#### Scenario: Identical inputs produce cache hit
- **WHEN** none of the compilation inputs have changed
- **THEN** compilation MUST be avoided completely
