## MODIFIED Requirements

### Requirement: Single File as Compilation Unit and Explicit Export Boundaries
Any `.prism` source file MUST compile independently into native machine code, with default private visibility and explicit types on exported boundaries. A file is a module: it MUST see the declarations of another file only through an import of that file, whether or not the two share a directory, and no name of the bundled library without an import, the built-in types and their members aside, and the twelve collection interfaces of the library's member files (`Iterator`, `MutableIterator`, `Iterable`, `MutableIterable`, `Collection`, `MutableCollection`, `List`, `MutableList`, `Set`, `MutableSet`, `Map`, `MutableMap`; user, 2026-11-16, D-021), which a name the file declares or imports hides.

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

#### Scenario: The collection interfaces and nothing else of their files
- **WHEN** a file with no import line declares `fun count(map: MutableMap<String, Int>): Int = map.size`, and another file with no import line calls `mutableMapOf("a" to 1)`
- **THEN** the first file checks, and the second reports `E4001` for `mutableMapOf` with help naming `import /prism/collections/map_of` (user decision 2026-11-16, D-021)

### Requirement: Zero Mandatory Build Files and Zero Marker Files
A Prism workspace MUST require no build configuration files and no marker files (`.prism-root`, `.git`). The build graph MUST be readable from the files themselves: a file's dependencies are the files its import lines name, `import /core/fmt` from the root, `import doo` beside the importing file, one file per name of a group (`import /a/{b, c}`), the library's member files, which declare the members of the built-in types and the twelve collection interfaces (`/prism/core/primitives`, `/prism/core/conversions` and `/prism/core/bits`; `/prism/collections/iterator`, `iterable`, `collection`, `list`, `set` and `maps`; user, 2026-11-16, D-021), and a crate's directory, whose `Cargo.toml` is Rust's own file, with no index of a directory and no analysis of the names a file uses. The members of the built-in types are inputs of every workspace file; the declaration files of the collection interfaces are inputs of a workspace file whose text holds `Iter`, `Collection`, `List`, `Set` or `Map`, one of which each of the twelve names contains, and of no other, so that a program that names no collection reads none of them (the owner, 2026-11-16). No other file is an input of a file whose import lines do not name it.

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

#### Scenario: A program that names no collection reads no interface file
- **WHEN** `fun main() { println(1) }` with `import /prism/core` is checked with `--explain-cache`, and then a file declaring `fun f(s: Set<Int>): Int = s.size`
- **THEN** the first lists no file of `/prism/collections` but `list` (which declares the built-in list's members until the flag day), and the second lists the six declaration files

#### Scenario: The member files are pinned
- **WHEN** `library_tests.rs` reads the library's list of member files
- **THEN** it is exactly the nine files above, and a test fails, citing D-021, if a file is added to it or to the six whose names are in scope
