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
The outlines of a package's files MUST be stored in one index entry, keyed by the cache format version, the compiler's identity, and the name and content hash of each `.prism` file of the directory in name order. With a valid entry no file of the package MUST be lexed for its outline. A package with fewer than 8 files to outline that hold less than 8 KB of source between them MUST be outlined directly, reading and writing no entry, since an entry then costs more to read than the files to lex. An index entry MUST obey the rules of every entry, and `--explain-cache` MUST NOT list it.

#### Scenario: A warm package index
- **WHEN** a Rust test of `cache_tests.rs` checks, twice, an entry file whose package has 50 other files it mentions no name of
- **THEN** the second check outlines no file, reads one index entry for the package, and prints the report of the first

#### Scenario: An edited file misses its package's index entry
- **WHEN** one of those 50 files is then edited, and the entry file is checked again
- **THEN** the check outlines the package's files again, writes a new index entry, and prints the same report

#### Scenario: A small package has no index entry
- **WHEN** a Rust test of the resolver builds, with an outline cache that counts what it is asked, the graph of a file that star-imports a package of one small file, then one of eight small files, then one of a single file of 8 KB
- **THEN** the cache is asked for no entry and given none for the first package, and is asked for one entry and given one for each of the others

### Requirement: The Library's Index Is Recorded Once per Compiler
The outlines of the bundled library's files MUST be stored in one index entry, keyed by the cache format version and the compiler's identity alone, since the library is part of the compiler. A check, a run or a watch session with a cache MUST build the indexes of the library's packages from that entry, lexing no library file for its outline, and MUST write the entry when its cache lacks it, whatever the process did before with another cache. An entry written for another list of library files MUST be a miss. Without a cache, the files of a library package MUST be outlined when a file first references the package.

#### Scenario: The library's index is recorded once per compiler
- **WHEN** a Rust test of `cache_tests.rs` builds twice, with one new cache, the graph of an entry file whose package has 50 other files
- **THEN** the first build writes two index entries, the package's and the bundled library's, and the second writes none

#### Scenario: The library's indexes are built from the recorded outlines
- **WHEN** a Rust test of the resolver, in a process of its own, builds the graph of `fun main() { printline(1) }` with an outline cache whose library entry gives `kotlin/io/Console` a declaration `printline` that its source does not have, then again with a cache that holds nothing
- **THEN** the file depends on `kotlin/io/Console.prism`, the index of `kotlin.io` having come from the entry with no library file outlined, the first cache is asked for the entry once, and the second is given the outlines the process has

### Requirement: A File's Unit Entry Holds Its Summary
A file's code entry MUST hold the file's summary with its code. A program that starts MUST read each file's unit entry first and, when it is valid, MUST take the file's summary and code from it without reading the file's check entry, so that an unchanged file costs one entry read. A file whose unit entry is missing or invalid MUST be read from its check entry and compiled, as before. A reload, which loads the code of the units that changed alone, and `prism check` MUST read summaries from check entries.

#### Scenario: An unchanged program reads one entry per file
- **WHEN** a Rust test of `cache_tests.rs` compiles twice, with one cache, a program of two packages that calls a generic of the library, one file of the second package being only outlined
- **THEN** the second start compiles no function, writes no entry, and reads one entry per file, one per instance, the index entry of the outlined package and the library's index entry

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
