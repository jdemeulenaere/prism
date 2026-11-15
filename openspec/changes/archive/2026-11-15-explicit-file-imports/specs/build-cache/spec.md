## MODIFIED Requirements

### Requirement: Cache Keys Cover Exactly the Compilation Inputs
The key of a file's check entry MUST be a BLAKE3 hash of the cache format version, the compiler's identity, the file's module path, its exact source text, and the ABI hashes of its direct imports in import order, followed, for a workspace file, by the ABI hashes of the member modules (`standard-library`, "Member Files"). A library file MUST be keyed by the same inputs. The compiler's identity MUST cover the compiler version and the executable's content. No other input MUST affect a check key.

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
- **WHEN** two workspaces whose files import `/prism/compose/runtime/remember` are checked one after the other with the same compiler and cache
- **THEN** the second check reuses the entries of `prism/core/primitives.prism` and `prism/compose/runtime/remember.prism` that the first wrote

#### Scenario: Reordering imports changes only the key
- **WHEN** a file's two imports are swapped and the workspace is checked again
- **THEN** that file is checked again, its importers are reused, and its diagnostics and ABI hash are unchanged

### Requirement: Explaining Cache Use
`prism check --explain-cache` MUST print, after a successful check's report, a line `Cache: <directory>` (or `Cache: off`). Then, for each file in check order, library files first, it MUST print `  checked <path>` or `  reused <path>`. The path is relative to the workspace root with `/` separators, or for a library file its module path and `.prism` (`prism/core.prism`). Last come the program's instances, as "Instances Explained Once per Program" states.

#### Scenario: Explaining a warm check
- **WHEN** `app/main.prism` imports `/lib/box`, which exports `public fun <T> keep(x: T): T`, and `/prism/core`, `app/main` prints `keep(1)`, and `prism check --explain-cache app/main.prism` runs, then `prism run app/main.prism`, then `prism check --explain-cache app/main.prism` again with no edit
- **THEN** the first check prints the lines of `prism/collections/list.prism`, `prism/core/primitives.prism` and `prism/core.prism` (`checked`, or `reused` when another workspace already checked them) and of no other library file, then `  checked lib/box.prism`, `  checked app/main.prism` and `  instantiate lib/box::keep<Int>`, and the second prints `  reused lib/box.prism`, `  reused app/main.prism` and `  reused instance lib/box::keep<Int>`

### Requirement: A File's Unit Entry Holds Its Summary
A file's code entry MUST hold the file's summary with its code. A program that starts MUST take a file's summary and code from its unit entry, read by itself or within the program's library entry ("A Program's Library Units Are Read Together"), without reading the file's check entry: an unchanged workspace file costs one entry read. A reload, which loads the code of the changed units alone, and `prism check` MUST read summaries from check entries, a check those of library files within its library entry ("A Check Reads Its Library Files' Check Entries Together").

#### Scenario: An unchanged program reads one entry per file
- **WHEN** a Rust test of `cache_tests.rs` compiles twice, with one cache, a program of two directories that calls a generic of the library, a third file beside them being imported by nothing
- **THEN** the second start compiles no function, writes no entry, never names the file nothing imports, and reads one entry per workspace file, one per instance and one for its library files together

## ADDED Requirements

### Requirement: A Program's Library Units Are Read Together
A program that starts MUST read the unit entries of its library files with one read when the cache holds its valid library entry: one per program, named by its workspace root and entry files, holding those files' unit keys in check order with their bodies, valid when the keys are the program's. A start that finds none MUST read or compile each unit, then write the entry in place of any old one. A reload MUST NOT read it.

#### Scenario: A library entry stands for its unit entries
- **WHEN** a program has started once with a cache, every unit entry is then removed from the cache, and the program starts again
- **THEN** the second start takes the code of every library file from the library entry (`reused`), compiles the workspace files' units again and writes only their two unit entries

#### Scenario: A damaged library entry is ignored
- **WHEN** one byte of a program's library entry is changed and the program starts twice
- **THEN** the first start compiles no function, reads one unit entry per file and writes the library entry again, and the second reads the library's units with one read

#### Scenario: A program keeps one library entry
- **WHEN** a Rust test of `cache_tests.rs` starts a program, then adds an import of a library file it did not reach, then two more, then removes one, starting it twice after each edit, then truncates its library entry and starts it again, and then starts another program of the workspace that reaches the same library files
- **THEN** after each edit the cache holds one library entry and the second start reads it with one read and compiles nothing; the truncated entry is read as none and written again; and the other program writes a library entry of its own

### Requirement: A Check Reads Its Library Files' Check Entries Together
`prism check` MUST read the check entries of its library files with one read when the cache holds a valid library entry of the program for them, as a start reads their units, and MUST otherwise read or write each check entry, then write the library entry.

#### Scenario: A check reads its library files' check entries together
- **WHEN** a Rust test of `cache_tests.rs` checks a program twice with one cache, then changes one byte of its library entry of check entries and checks it again
- **THEN** the second check writes nothing and reads one entry per workspace file and one for its library files, and the third reads one check entry per file and writes the library entry again

## REMOVED Requirements

### Requirement: Check Keys Name What Each Mentioned Name Resolves To
**Reason**: A file's key covers its direct imports' ABI hashes again ("Cache Keys Cover Exactly the Compilation Inputs"): its dependencies are its import lines, not the names it mentions (D-013).
**Migration**: The cache format version changes, so entries of the earlier format are never read.

### Requirement: Package Indexes Are Cached by Content
**Reason**: No package index exists: nothing is resolved through a directory (D-013).
**Migration**: None; index entries of the earlier format are never read.

### Requirement: Small Packages Have No Index Entry
**Reason**: No package index exists.
**Migration**: None.

### Requirement: The Library's Index Is Recorded Once per Compiler
**Reason**: No index of the library's names exists; a library file is reached by the import that names it. The help of an unresolved name builds its table of library declarations on the error path only.
**Migration**: None.
