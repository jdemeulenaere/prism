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
- **WHEN** `app/main.prism` imports `/lib/box`, which exports `public fun <T> keep(x: T): T`, `app/main` calls `keep(1)`, and `prism check --explain-cache app/main.prism` runs, then `prism run app/main.prism`, then `prism check --explain-cache app/main.prism` again with no edit
- **THEN** the first check prints `  checked prism/core/primitives.prism` and `  checked prism/collections/list.prism` (or `reused`, when another workspace already checked them) and no other library file, `  checked lib/box.prism`, `  checked app/main.prism` and `  instantiate lib/box::keep<Int>`, and the second prints `  reused lib/box.prism`, `  reused app/main.prism` and `  reused instance lib/box::keep<Int>`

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
