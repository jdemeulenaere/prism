## MODIFIED Requirements

### Requirement: Zero Mandatory Build Files and Zero Marker Files
A Prism workspace MUST require no build configuration files and no marker files (`.prism-root`, `.git`). The build graph MUST be readable from the files themselves: a file's dependencies are the files its import lines name, a root-anchored or a sibling path, one file per name of a group, the library's member files, and a crate's directory, whose `Cargo.toml` is Rust's own file; no directory index, no analysis of the names a file uses.

#### Scenario: Pure path workspace root discovery
- **WHEN** the compiler discovers a project root
- **THEN** it derives the root path strictly by matching the file path against its declared package statement

#### Scenario: A file that nothing imports is not part of the build
- **WHEN** a directory holds a program's files and a file that none of them imports, whatever that file contains
- **THEN** the compiler never reads it, and it can neither break the program nor cause any of its files to be checked again

#### Scenario: A group names one file per name
- **WHEN** `app/main.prism` declares `import /lib/{text, math}`, and the directory `lib` also holds `draft.prism`, whatever it contains
- **THEN** the program's files are `app/main.prism`, `lib/text.prism` and `lib/math.prism`, and `lib/draft.prism` is never read

#### Scenario: A crate needs no Prism file
- **WHEN** `ui/main.prism` declares `import /core` and `core/` holds a crate's `Cargo.toml` and sources
- **THEN** the program builds with no other file in the workspace, and the compiler creates no file in it

### Requirement: Deterministic Hermetic Builds and Compilation Avoidance
The compilation artifact of any source file MUST be a pure, deterministic function of the file content, its direct imports' ABI hashes (for a Rust module, the hashes of the items the file's text names), the compiler version, and the target triple.

#### Scenario: Identical inputs produce cache hit
- **WHEN** none of the compilation inputs have changed
- **THEN** compilation MUST be avoided completely

#### Scenario: A Rust body edit
- **WHEN** only the body of an exported Rust function changes
- **THEN** no Prism file's artifact changes
