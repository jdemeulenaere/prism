# Build Cache Specification

## Purpose
The build cache is the content-addressed store that lets `prism check` skip Phase 2 and `prism run` skip Phase 2, instantiation and code generation for work whose inputs have not changed: where it lives, what it stores (check entries with file summaries, generic records by their Monomorphization Hash, and relocatable code of file units and instances), what its keys cover, the target identity code keys name, how its entries are written and validated, and how a developer disables or inspects it.

## Requirements

### Requirement: Per-User Cache Location Outside the Workspace
The cache MUST live in the directory named by the `PRISM_CACHE` environment variable when it is set to anything but `off`, and otherwise in a `prism` directory under the platform's per-user cache directory. The compiler MUST NOT create or write any file inside the workspace for caching, and MUST NOT read the cache to discover a workspace root or resolve an import.

#### Scenario: Default cache location
- **WHEN** `PRISM_CACHE` is unset and `prism check` runs on macOS, on Linux, or on Windows
- **THEN** the cache directory is `~/Library/Caches/prism`, `$XDG_CACHE_HOME/prism` (or `~/.cache/prism` when `XDG_CACHE_HOME` is unset), or `%LOCALAPPDATA%\prism` respectively

#### Scenario: Cache directory override
- **WHEN** `PRISM_CACHE=/tmp/c` is set and `prism check` succeeds
- **THEN** the cache's entries are written under `/tmp/c`

#### Scenario: Checking writes nothing in the workspace
- **WHEN** `prism check` runs on a workspace with the cache enabled
- **THEN** the workspace holds the same files and directories afterwards as before

#### Scenario: Running writes nothing in the workspace
- **WHEN** `prism run app/main.prism` runs twice on a workspace with the cache enabled, the second run loading every unit from the cache
- **THEN** the workspace holds the same files and directories afterwards as before

#### Scenario: Cache shared across checkouts
- **WHEN** a workspace is checked and run, then copied to another directory and checked and run there with the same cache
- **THEN** the second check reuses every file and the second run loads every unit and instance from the cache, because no cache key contains an absolute path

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

### Requirement: The Executable's Hash Is Recorded by Its Metadata
The compiler MAY read the hash of its executable's content from an entry under the cache's `executables` directory, keyed by the executable's path, size, modification and status-change times and file identity. It MUST write such an entry only for an executable whose metadata did not change while it was hashed and that is at least two seconds old, and MUST NOT count these entries among the entries a check or run writes.

#### Scenario: A rebuilt compiler is identified by its content
- **WHEN** the hash of a compiler executable has been recorded, and the executable is then replaced by one with other content at the same path
- **THEN** the next `prism check` hashes the new executable and reuses no entry of the first

### Requirement: Versioned Self-Checking Entries
Every entry MUST record the cache format version, its kind, its key and the length of its body, and end with a BLAKE3 checksum of its contents. The cache MUST keep entries of format version `N` under a `vN` directory. An entry that is missing, truncated, corrupt, undecodable, of another version, kind or key, or unreadable MUST be treated as a miss and overwritten by the next successful check or run.

#### Scenario: Corrupt entry is a miss
- **WHEN** every entry of a warm cache is truncated or overwritten with garbage, and `prism check` runs again
- **THEN** the check succeeds as on a cold cache, every file is checked again, and the entries are rewritten

#### Scenario: Corrupt code entry is a miss
- **WHEN** a program has been run with the cache, every entry is then truncated or overwritten with garbage, and `prism run --explain-cache app/main.prism` runs again
- **THEN** it prints what the cold run printed, lists every file as `checked` and every instance as `instantiate`, and the entries are rewritten

### Requirement: The Cache Never Fails a Check
A cache problem MUST NOT change the outcome of a check or a run: when the cache directory cannot be created, read or written, `prism check` and `prism run` MUST behave as with the cache disabled, and report no error for it.

#### Scenario: Unwritable cache directory
- **WHEN** `PRISM_CACHE` names a path that is a regular file, and `prism check` runs on a valid workspace
- **THEN** the check succeeds and prints the same report as without a cache

#### Scenario: Unwritable cache directory for a run
- **WHEN** `PRISM_CACHE` names a path that is a regular file, and `prism run app/main.prism` runs a valid program
- **THEN** the program prints the same output and exits with the same status as with `--no-cache`, and nothing is reported about the cache

### Requirement: Atomic Entry Writes
Each entry MUST be written to a temporary file in its final directory and then renamed into place, so that a reader sees either no entry or a complete one. Concurrent `prism` processes sharing a cache MUST NOT need a lock.

#### Scenario: Concurrent checks share a cache
- **WHEN** several `prism check` processes run at the same time on one workspace with one empty cache
- **THEN** every process succeeds with the same report, and a later check reuses every file

#### Scenario: Concurrent runs share a cache
- **WHEN** several `prism run` processes run the same program at the same time with one empty cache
- **THEN** every process prints the same output and exits with status 0, and a later run loads every unit and instance from the cache

### Requirement: Disabling the Cache
`prism check --no-cache` and `prism run --no-cache` MUST neither read nor write the cache, and `PRISM_CACHE=off` MUST disable the cache for every command.

#### Scenario: Checking without the cache
- **WHEN** a workspace is checked with `--no-cache`, or with `PRISM_CACHE=off`, after a check that filled the cache
- **THEN** every file is checked again, and no entry is written

#### Scenario: Running without the cache
- **WHEN** a program is run with `prism run --no-cache`, or with `PRISM_CACHE=off`, after a run that filled the cache
- **THEN** every file is checked and compiled again, every instance is instantiated again, and no entry is written

### Requirement: Explaining Cache Use
`prism check --explain-cache` MUST print, after a successful check's report, a line `Cache: <directory>` (or `Cache: off`). Then, for each file it reached, library files first, in check order, it MUST print `  checked <path>` or `  reused <path>`; an outlined file gets no line. The path is relative to the workspace root with `/` separators, or a library file's path in the library (`kotlin/io/Console.prism`). Last come the program's instances, as "Instances Explained Once per Program" states.

#### Scenario: Explaining a warm check
- **WHEN** `app/main.prism` imports `/lib/box`, which exports `public fun <T> keep(x: T): T`, `app/main` calls `keep(1)`, and `prism check --explain-cache app/main.prism` runs, then `prism run app/main.prism`, then `prism check --explain-cache app/main.prism` again with no edit
- **THEN** the first check prints no library file, since neither file mentions a library name, then `  checked lib/box.prism`, `  checked app/main.prism` and `  instantiate lib/box::keep<Int>`, and the second prints `  reused lib/box.prism`, `  reused app/main.prism` and `  reused instance lib/box::keep<Int>`

### Requirement: Instances Shown by Their Identity
`--explain-cache` MUST show an instance as the generic's module, `::`, for an extension the name of its receiver type without type arguments and `.`, the generic's name, and its type arguments in angle brackets. What it shows for an instance requested by a reused file MUST be what checking that file again would show.

#### Scenario: Explaining an instance of a generic extension
- **WHEN** `lib/box.prism` exports `public struct Box<T>(val value: T)` and `public fun <T> Box<T>.size(): Int`, `app/main.prism` calls `Box(1).size()`, and the extension's type parameter is renamed to `U` between two runs of `prism check --explain-cache app/main.prism`
- **THEN** the first run prints `  instantiate lib/box::Box.size<Int>`, and the second reuses `app/main.prism`, whose import's ABI hash ignores type parameter names, and shows the instance as `lib/box::Box.size<Int>` again

### Requirement: Code Entries Are Keyed by the Code's Inputs
A file's code entry MUST be keyed by its check key and the target identity. An instance's code entry MUST be keyed by the format version, the compiler's identity, the target identity, the instance's symbol, its generic's Monomorphization Hash and a hash of the definitions of the structs and enums its type arguments reach. The target identity MUST cover the target triple and every code generator setting, detected CPU features included.

#### Scenario: Another target generates code again
- **WHEN** a program run with one target identity is run with the same compiler under a different target identity, such as other CPU features or another optimization level
- **THEN** every check entry is reused and no code entry of the first target is

#### Scenario: An unchanged program compiles nothing
- **WHEN** `prism run --explain-cache app/main.prism` runs twice on an unchanged program that calls imported generics
- **THEN** the second run lists every file as `reused` and every instance as `reused instance`, compiles no function, and writes no entry

### Requirement: Generic Records Are Stored by Their Hash
When a file passes Phase 2, its check entry MUST hold its summary: each generic's Monomorphization Hash and generic calls, the instances its other bodies request, and whether it declares a valid `main`. Each generic's record MUST be stored in an entry keyed by the format version, the compiler's identity and its Monomorphization Hash. An uncached instance MUST be built from its record entry, or, when that is missing or invalid, from its generic's file checked again.

#### Scenario: A missing record is rebuilt from its file
- **WHEN** a program calling `keep(1)` of `lib/box` has been run with the cache, every record entry is then deleted, and `app/main.prism` is edited to also print `keep("a")`
- **THEN** the next `prism run --explain-cache app/main.prism` prints `1` and `a`, lists `lib/box.prism` and `app/main.prism` as `checked`, `lib/box::keep<Int>` as `reused instance` and `lib/box::keep<String>` as `instantiate`

### Requirement: Explaining a Run's Cache Use
`prism run --explain-cache` MUST print the lines of "Explaining Cache Use" to stderr before `main` runs, where `  checked <path>` means that the file's Phase 2 ran, `  compiled <path>` that its verdict was reused and its code generated, and `  reused <path>` that its code was loaded from the cache without checking or compiling it.

#### Scenario: Explaining a warm run
- **WHEN** `prism run --explain-cache app/main.prism` runs twice on the program of "Explaining a warm check", with no edit
- **THEN** the first run prints `  checked lib/box.prism`, `  checked app/main.prism` and `  instantiate lib/box::keep<Int>` to stderr, the second `  reused lib/box.prism`, `  reused app/main.prism` and `  reused instance lib/box::keep<Int>`, and both print `1` to stdout

#### Scenario: A checked program compiles its units
- **WHEN** `prism check app/main.prism` runs on that program with an empty cache, and then `prism run --explain-cache app/main.prism`
- **THEN** the run prints `  compiled lib/box.prism`, `  compiled app/main.prism` and `  instantiate lib/box::keep<Int>`

### Requirement: Instances Explained Once per Program
After the file lines, `--explain-cache` MUST list each instance the program needs once, in symbol order: `  instantiate <instance>` when the cache holds no code for it, which `prism run` then generates, or `  reused instance <instance>` when it does.

#### Scenario: Two callers of one instance
- **WHEN** `app/a.prism` and `app/b.prism` both import `/lib/box` and call `keep(1)`, `app/main.prism` imports both, and `prism check --explain-cache app/main.prism` runs
- **THEN** it prints `  instantiate lib/box::keep<Int>` once, after every file line

### Requirement: Reports List Workspace Files
The report of `prism check` MUST count and list only workspace files. Library modules MUST appear only in the lines of `--explain-cache`.

#### Scenario: A check report without library lines
- **WHEN** `prism check main.prism` runs on a file without imports
- **THEN** the report says `Total units: 1` and lists `main.prism` alone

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

### Requirement: Small Packages Have No Index Entry
A package with fewer than 8 files to outline that hold less than 8 KB of source between them MUST be outlined directly, reading and writing no index entry: an entry then costs more to read than the files to lex.

#### Scenario: A small package has no index entry
- **WHEN** a Rust test of the resolver builds, with an outline cache that counts what it is asked, the graph of a file that star-imports a package of one small file, then one of eight small files, then one of a single file of 8 KB
- **THEN** the cache is asked for no entry and given none for the first package, and is asked for one entry and given one for each of the others

### Requirement: The Library's Index Is Recorded Once per Compiler
The outlines of the bundled library's files MUST be stored in one index entry, keyed by the cache format version and the compiler's identity alone, the library being part of the compiler. A build with a cache MUST build the indexes of the library's packages from that entry, lexing no library file for its outline, and MUST write the entry when its cache lacks it. An entry written for another list of library files MUST be a miss.

#### Scenario: The library's index is recorded once per compiler
- **WHEN** a Rust test of `cache_tests.rs` builds twice, with one new cache, the graph of an entry file whose package has 50 other files
- **THEN** the first build writes two index entries, the package's and the bundled library's, and the second writes none

#### Scenario: The library's indexes are built from the recorded outlines
- **WHEN** a Rust test of the resolver, in a process of its own, builds the graph of `fun main() { printline(1) }` with an outline cache whose library entry gives `kotlin/io/Console` a declaration `printline` that its source does not have, then again with a cache that holds nothing
- **THEN** the file depends on `kotlin/io/Console.prism`, the index of `kotlin.io` having come from the entry with no library file outlined, the first cache is asked for the entry once, and the second is given the outlines the process has

### Requirement: A File's Unit Entry Holds Its Summary
A file's code entry MUST hold the file's summary with its code. A program that starts MUST read each file's unit entry first and, when it is valid, MUST take the summary and the code from it without reading the file's check entry: an unchanged file costs one entry read. A reload, which loads the code of the changed units alone, and `prism check` MUST read summaries from check entries.

#### Scenario: An unchanged program reads one entry per file
- **WHEN** a Rust test of `cache_tests.rs` compiles twice, with one cache, a program of two packages that calls a generic of the library, one file of the second package being only outlined
- **THEN** the second start compiles no function, writes no entry, and reads one entry per file, one per instance, the index entry of the outlined package and the library's index entry
