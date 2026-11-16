## MODIFIED Requirements

### Requirement: Cache Keys Cover Exactly the Compilation Inputs
The key of a file's check entry MUST be a BLAKE3 hash of the cache format version, the compiler's identity, the file's module path, its exact source text, and the ABI hashes of its direct imports in import order, followed, for a workspace file, by the ABI hashes of the member modules (`standard-library`, "Member Files"). A library file the precompiled library does not serve MUST be keyed by the same inputs. The compiler's identity MUST cover the compiler version and the executable's content. No other input MUST affect a check key.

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
- **WHEN** a Rust test checks, one after the other with the same cache, two workspaces whose files import `/prism/compose/runtime/remember`, with the bundled library in which `prism/core/primitives` is replaced by its source with one more comment
- **THEN** the second check reuses the entry of `prism/core/primitives.prism` that the first wrote, and writes and reads no entry of `prism/compose/runtime/remember.prism`, which the precompiled library serves

#### Scenario: Reordering imports changes only the key
- **WHEN** a file's two imports are swapped and the workspace is checked again
- **THEN** that file is checked again, its importers are reused, and its diagnostics and ABI hash are unchanged

### Requirement: Explaining Cache Use
`prism check --explain-cache` MUST print, after a successful check's report, a line `Cache: <directory>` (or `Cache: off`). Then, for each file in check order, library files first, it MUST print `  checked <path>`, `  reused <path>`, or for a library file the precompiled library serves `  precompiled <path>`. The path is relative to the workspace root with `/` separators, or for a library file its module path and `.prism` (`prism/core.prism`). Last come the program's instances.

#### Scenario: Explaining a warm check
- **WHEN** `app/main.prism` imports `/lib/box`, which exports `public fun <T> keep(x: T): T`, and `/prism/core`, `app/main` prints `keep(1)`, and `prism check --explain-cache app/main.prism` runs, then `prism run app/main.prism`, then `prism check --explain-cache app/main.prism` again with no edit
- **THEN** both checks print `  precompiled` lines for `prism/collections/list.prism`, the other member files and `prism/core.prism`, and for no other library file; the first then prints `  checked lib/box.prism`, `  checked app/main.prism` and `  instantiate lib/box::keep<Int>`, and the second `  reused lib/box.prism`, `  reused app/main.prism` and `  reused instance lib/box::keep<Int>`

### Requirement: A File's Unit Entry Holds Its Summary
A file's code entry MUST hold the file's summary with its code. A program that starts MUST take a file's summary and code from its unit entry, alone or within the program's library entry, without reading the file's check entry: an unchanged workspace file costs one entry read. A reload, which loads the code of the changed units alone, and `prism check` MUST read summaries from check entries, a check those of library files within its library entry. A file the precompiled library serves costs no entry read.

#### Scenario: An unchanged program reads one entry per file
- **WHEN** a Rust test of `cache_tests.rs` compiles twice, with one cache, a program of two directories that calls a generic of the library, a third file beside them being imported by nothing
- **THEN** the second start compiles no function, writes no entry, never names the file nothing imports, and reads one entry per workspace file and one per instance, and none for its library files

### Requirement: A Program's Library Units Are Read Together
A program that starts MUST read the unit entries of its library files that the precompiled library does not serve with one read when the cache holds its valid library entry: one per program, named by its workspace root and entry files, holding those files' unit keys in check order with their bodies, valid when the keys are the program's. A start that finds none MUST read or compile each unit, then write the entry in place of any old one. A reload MUST NOT read it.

#### Scenario: A library entry stands for its unit entries
- **WHEN** a program runs with a test library in which every library file it reaches has one more comment, so that the precompiled library serves none of them, starts once with a cache, every unit entry is then removed from the cache, and the program starts again
- **THEN** the second start takes the code of every library file from the library entry (`reused`), compiles the workspace files' units again and writes only their two unit entries

#### Scenario: A damaged library entry is ignored
- **WHEN** with that test library one byte of a program's library entry is changed and the program starts twice
- **THEN** the first start compiles no function, reads one unit entry per file and writes the library entry again, and the second reads the library's units with one read

#### Scenario: A program keeps one library entry
- **WHEN** a Rust test of `cache_tests.rs`, with that test library, starts a program, then adds an import of a library file it did not reach, then two more, then removes one, starting it twice after each edit, then truncates its library entry and starts it again, and then starts another program of the workspace that reaches the same library files
- **THEN** after each edit the cache holds one library entry and the second start reads it with one read and compiles nothing; the truncated entry is read as none and written again; and the other program writes a library entry of its own

#### Scenario: A program the precompiled library serves writes no library entry
- **WHEN** a program that imports only bundled library files starts twice with an empty cache and the shipped library
- **THEN** neither start reads or writes a library entry or an entry of a library file

### Requirement: A Check Reads Its Library Files' Check Entries Together
`prism check` MUST read the check entries of its library files that the precompiled library does not serve with one read when the cache holds a valid library entry of the program for them, as a start reads their units, and MUST otherwise read or write each such check entry, then write the library entry.

#### Scenario: A check reads its library files' check entries together
- **WHEN** a Rust test of `cache_tests.rs` checks a program twice with one cache and the test library of "A library entry stands for its unit entries", then changes one byte of its library entry of check entries and checks it again
- **THEN** the second check writes nothing and reads one entry per workspace file and one for its library files, and the third reads one check entry per file and writes the library entry again

## ADDED Requirements

### Requirement: Precompiled Library Files Bypass the Cache
A check or a run MUST neither read nor write a cache entry of a library file the precompiled library serves, nor its generic records: it takes them from the precompiled library. The instances of its generics at a program's type arguments MUST be keyed, cached and reused as every instance is.

#### Scenario: A cold and a warm run of a program over the library
- **WHEN** `prism run --explain-cache app/main.prism` runs twice with one empty cache on a program whose `main` prints `listOf(1, 2).size` and imports `/prism/core` and `/prism/collections/list_of`
- **THEN** both runs list every library file as `precompiled`, the first lists `  instantiate prism/collections/list_of::listOf<Int>` and the second `  reused instance prism/collections/list_of::listOf<Int>`, and the cache holds no check, record or unit entry of a library file
