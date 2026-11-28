# Prism System Invariants

## Purpose
The system invariants define the permanent, non-negotiable architectural rules of the Prism programming language that all compiler components, tooling, and runtime layers must uphold. Unlike the other specs, these are design constraints rather than a description of implemented behavior: several apply to subsystems that do not exist yet (code generation, hot reload, the memory model), or only in part (the build cache, which avoids Phase 2 only), described in `docs/architecture.md`. Every change, including those building planned subsystems, MUST preserve them.

## Requirements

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

### Requirement: Kotlin Syntax Familiarity without Grammatical Ambiguity
Prism syntax MUST provide Kotlin-like ergonomics while maintaining unambiguous, deterministic Pratt parsing.

#### Scenario: Familiar expression and declaration constructs
- **WHEN** writing Prism code using `fun`, `val`, `var`, `struct`, `enum`, `when`, `if`, and `T?`
- **THEN** the syntax parses deterministically without grammatical ambiguities

### Requirement: Memory Safety by Automatic Sharing
The language MUST guarantee memory safety with no memory management in app code but `@Weak`. A value is immutable and copied, or an object that is shared: the compiler counts its references and frees it with the last one. There MUST be no collector of any kind (D-024): a cycle the program never breaks is not freed, and a development run MUST report it. Ownership and borrowing MUST stay inside the compiler. There MUST be no lifetime annotations (`'a`).

#### Scenario: Deterministic release of the last reference
- **WHEN** the last reference to an object goes away, because its scope ends or the property that held it is overwritten
- **THEN** the object is freed there, or right after the destruction it happened in, with no pause of a collector

#### Scenario: A lambda stored in the object it captures
- **WHEN** a class stores in one of its own properties a lambda that captures `this`, and the last other reference to the object goes away
- **THEN** the object and the lambda are freed, with nothing written for it, and someone who still held the lambda would have kept the object

#### Scenario: A cycle is reported, not collected
- **WHEN** a development run drops its last reference to two objects that hold each other through references not marked `@Weak`
- **THEN** no pass frees them, and the run reports the cycle: the types, where each object was created, the path around it and the reference to mark

#### Scenario: No memory syntax in app code
- **WHEN** app code shares one object between a list, a composable and a callback
- **THEN** it writes no ownership, borrowing, cloning or lifetime syntax to do so

#### Scenario: The one marker
- **WHEN** a comment holds its parent and the parent holds its replies
- **THEN** `@Weak val parent: Comment?` is what the program writes for the two to be freed, and it reads `null` once the parent is gone

#### Scenario: While the migration runs
- **WHEN** a stage of the migration to this model (`docs/design/memory-model.md`, decision D-004) is not implemented yet
- **THEN** the `ownership` and `references` specs still describe what the compiler accepts, and a change MUST move the implementation toward this invariant and MUST NOT extend the single-owner rules

### Requirement: First-Class Compose Primitives and Native Hot Reload
The language and runtime MUST provide native support for declarative UI via composable functions, declared `@Composable fun` as in Kotlin (`compose fun`, the earlier spelling, means the same until it is removed), and state objects (`MutableState<T>`), ordinary library objects shared like any object, whose observation the compose runtime keeps through ordinary entry points; the compiler MUST know nothing of state.

#### Scenario: Hot reload function pointer swapping
- **WHEN** a composable function body is edited during development
- **THEN** the Tier 1 JIT swaps the function pointer in memory while preserving the existing slot-table UI state

#### Scenario: State owned by data
- **WHEN** a struct holds a `MutableState<Bool>` field, a list of such structs is kept in a remembered state, and an event handler removes one element
- **THEN** the removed element's state is freed deterministically, without a tracing garbage collector, after the pass that removes the nodes showing it, and no handler of the app reports a stale state
