## ADDED Requirements

### Requirement: Check Entries Hold Inferred Types
A file's check entry MUST hold, beside its summary, the inferred type of each of its declarations that is not private and has no written type (`compilation-and-abi`, "Inferred Types Are Kept for Diagnostics Only"). The key of a file that mentions such a declaration MUST cover the declaring file's ABI hash and nothing of that entry, and reading the types MUST NOT check the declaring file again.

#### Scenario: A reused file's types come from its entry
- **WHEN** a Rust test of `cache_tests.rs` checks `app/model.prism`, which declares `fun twice(n: Int) = n * 2`, then checks `app/main.prism`, which calls `twice(2)`, counting the files Phase 2 runs on
- **THEN** the second check runs Phase 2 on `app/main.prism` alone, and its `E4042` quotes `fun twice(n: Int): Int = n * 2`

#### Scenario: An entry without the types is a miss
- **WHEN** the check entry of `app/model.prism` is one a compiler of the previous cache format wrote
- **THEN** it is not read, as an entry of any other format version, and the file is checked again
