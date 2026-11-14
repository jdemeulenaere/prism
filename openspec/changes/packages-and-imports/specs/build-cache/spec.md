## ADDED Requirements

### Requirement: Check Keys Name What Each Mentioned Name Resolves To
The resolved names of a file's check key MUST be, for each name the file mentions that resolves at any level, in name order: the name, and for each declaration it resolves to, its level, its declaring file's module path and that file's ABI hash. A name that resolves nowhere MUST contribute nothing. The files of root-anchored and sibling imports MUST follow, in import order, with their ABI hashes.

#### Scenario: A name that starts to resolve changes the key
- **WHEN** `app/main.prism` declares `package app` and `fun main() { val helper = 1; println(helper) }`, the workspace has been checked, and `app/util.prism` is added, declaring `package fun helper(): Int = 2`
- **THEN** the next `prism check --explain-cache app/main.prism` prints `  checked app/util.prism` and `  checked app/main.prism`, and `prism run app/main.prism` still prints `1`

#### Scenario: An edit to an outlined file changes no key
- **WHEN** a body of `app/draft.prism`, a file of the package `app` none of whose names the program mentions, is edited between two checks of `app/main.prism`
- **THEN** the second check reuses every file

### Requirement: Package Indexes Are Cached by Content
The outlines of a package's files MUST be stored in one index entry, keyed by the cache format version, the compiler's identity, and the name and content hash of each `.prism` file of the directory in name order. With a valid entry no file of the package MUST be lexed for its outline. An index entry MUST obey the rules of every entry, and `--explain-cache` MUST NOT list it.

#### Scenario: A warm package index
- **WHEN** a Rust test of `cache_tests.rs` checks, twice, an entry file whose package has 50 other files it mentions no name of
- **THEN** the second check outlines no file, reads one index entry for the package, and prints the report of the first

#### Scenario: An edited file misses its package's index entry
- **WHEN** one of those 50 files is then edited, and the entry file is checked again
- **THEN** the check outlines the package's files again, writes a new index entry, and prints the same report

## MODIFIED Requirements

### Requirement: Cache Keys Cover Exactly the Compilation Inputs
The key of a file's check entry MUST be a BLAKE3 hash of the cache format version, the compiler's identity, the file's module path, its exact source text, and its resolved names ("Check Keys Name What Each Mentioned Name Resolves To"). A library file MUST be keyed by the same inputs. The compiler's identity MUST cover the compiler version and the executable's content. No other input MUST affect a check key.

#### Scenario: Unchanged workspace reuses every file
- **WHEN** `prism check` runs twice on an unchanged workspace with the same compiler
- **THEN** the second run reuses every file

#### Scenario: Comment-only edit re-checks the file alone
- **WHEN** a comment is added to a file imported by others
- **THEN** that file is checked again, because its source text changed, and its importers are reused, because its ABI hash did not change

#### Scenario: A different compiler re-checks everything
- **WHEN** a workspace checked by one compiler executable is checked by a different one, of the same version or not
- **THEN** no entry of the first is reused

#### Scenario: Library entries are shared between workspaces
- **WHEN** two workspaces whose files import `/prism/compose/runtime` are checked one after the other with the same compiler and cache
- **THEN** the second check reuses the entries of `androidx/compose/runtime/Runtime.prism` and of the other library files that the first wrote

#### Scenario: Reordering imports changes only the key
- **WHEN** a file's two imports are swapped and the workspace is checked again
- **THEN** that file is checked again, its importers are reused, and its diagnostics and ABI hash are unchanged

### Requirement: Explaining Cache Use
`prism check --explain-cache` MUST print, after a successful check's report, a line `Cache: <directory>` (or `Cache: off`). Then, for each file it reached, library files first, in check order, it MUST print `  checked <path>` or `  reused <path>`; an outlined file gets no line. The path is relative to the workspace root with `/` separators, or a library file's path in the library (`kotlin/io/Console.prism`). Last come the program's instances, as "Instances Explained Once per Program" states.

#### Scenario: Explaining a warm check
- **WHEN** `app/main.prism` imports `/lib/box`, which exports `public fun <T> keep(x: T): T`, `app/main` calls `keep(1)`, and `prism check --explain-cache app/main.prism` runs, then `prism run app/main.prism`, then `prism check --explain-cache app/main.prism` again with no edit
- **THEN** the first check prints no library file, since neither file mentions a library name, then `  checked lib/box.prism`, `  checked app/main.prism` and `  instantiate lib/box::keep<Int>`, and the second prints `  reused lib/box.prism`, `  reused app/main.prism` and `  reused instance lib/box::keep<Int>`
