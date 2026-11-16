## MODIFIED Requirements

### Requirement: Cache Keys Cover Exactly the Compilation Inputs
A file's check key MUST be a BLAKE3 hash of the cache format version, the compiler's identity, the file's module path, its exact source text, and the ABI hashes of its direct imports in import order, then, for a workspace file, the member modules' ABI hashes (`standard-library`, "Member Files"). So is a library file the precompiled library does not serve. The compiler's identity MUST cover the compiler version and the executable's content. No other input MUST affect a check key.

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

#### Scenario: Grouping imports changes only the key
- **WHEN** a file imported by another declares `import /lib/a`, `import /lib/b` and `import /lib/c`, the workspace is checked with a cache, the three lines are rewritten as `import /lib/{a, b, c}`, and the workspace is checked again
- **THEN** that file is checked again, because its source text changed, its importers and the three imported files are reused, and its diagnostics and ABI hash are unchanged
