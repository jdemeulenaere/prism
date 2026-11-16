# Tasks

## 1. The grouped form in the parser

- [x] 1.1 Add `group: Option<Span>` to `ImportDecl` (`prism-ast`), `None` for a plain line, and set it in every constructor of an import; verify `cargo build --workspace`.
- [x] 1.2 Parse a group after a root-anchored directory, after `/`, and alone, into one import per name with the name's span and the line's span (D1, D2); verify parser tests for "The grouped forms", "A group over several lines" and "A group of one and a repeated name".
- [x] 1.3 Reject the malformed groups with `E2001` at the wrong token (D1, D3); verify a parser test of "Malformed groups rejected" asserting each message and span, and `prism check` fixtures `syntax/malformed-groups-rejected--*` for an empty group, a nested group and a group after a sibling path.

## 2. The formatter

The formatter comes before resolution because every fixture that parses is formatted by the corpus test: a fixture with a group needs the formatter to print groups.

- [x] 2.1 Print a group as its directory and a comma list in braces, a group of one as a plain line, and sort lines by their text and names within a group unless a comment lies among the imports (D3, D6); verify golden files for each scenario of "Import Groups Are Printed" and "Imports Are Sorted", among them a broken group with comments inside it, which also formats to itself (idempotency).
- [x] 2.2 Erase the group span in the meaning check (done with group 1, so that the parser's change formats as before), and make the corpus test read an import to its closing brace, compare imports as their sorted expansion, and treat a group's braces as a list in its layout variants (D7); verify `cargo test -p prism-formatter` and the fixture `syntax/the-grouped-forms`.

## 3. Resolution per name, and the place of an import error

- [x] 3.1 Give `E1002`, `E1005` and `E1006` of an import the importing file and the import's span, attached where the resolver walks a file's imports (workspace and library files), and render it as `--> file:line:column` (D5); verify a fixture "A missing file is shown at its import" with its `stderr.snap`, and that the watch session still watches a missing import's target.
- [x] 3.2 Verify that a group resolves as its lines: a resolver test of "A group resolves as its lines" comparing the two graphs and direct imports; fixtures for "A grouped program runs" (executable, `--check-allocations`), "A missing name in a group" (workspace and library), "A directory named in a group", "A file imports itself in a group", "A name imported twice", and "A group names one file per name" (`system-invariants`).

## 4. Measurements and the cache

- [x] 4.1 Add the shape `grouped-imports` (an entry with one group of `n` names) beside `many-imports` in `compile_timing.rs`; verify its growth with `PRISM_TIMING_SHAPES=imports`, and that `many-imports` and `small-files` are unchanged in instructions.
- [x] 4.2 Add a cache test of "Grouping imports changes only the key": the file re-checked alone, its importers and imports reused, its ABI hash unchanged; verify `cargo test -p prism-cli --test cache_tests`.

## 5. Documents, examples and the library

- [x] 5.1 Add the grouped form, in a clause each, to `docs/guide/prism-for-kotlin-developers.md` and to `AGENTS.md` section 2's summary of the zero-marker invariant; verify the guide's import example still checks.
- [x] 5.2 After rebasing on `main`, rewrite as groups the imports of `examples/` and `library/` where a file imports three or more files of one directory, in one commit, with `prism fmt`; verify `prism fmt --check examples/ library/`, `prism check` on every example, the UI entries headless with `--check-allocations`, `the_shipped_library_is_the_library`, and record the import lines of the counter, the todo screen and the tour before and after.
- [x] 5.3 Measure the todo app's cold start (`cold_start_timing`) and run the whole `compile_timing` suite with `PRISM_ASSERT_TIMING=1`; verify no shape over its bound in instructions, and the cold start not above the measured 197.4 M before the change by more than noise.

## 6. The owner's answer: long groups are filled

- [x] 6.1 Fill a group that does not fit one line, keeping "Breaking Lists" for a group with a trailing comma or a comment inside its braces (D9); verify golden files for "A group too long for a line is filled", "A group written one name per line is filled" and "A group whose first name does not fit starts its names on the next line", each formatting to itself.
- [x] 6.2 After rebasing on `main`, remove the trailing commas the previous formatter added to long groups in `examples/` and `library/` and run `prism fmt` on both, in one commit; verify `prism fmt --check`, the examples' checks and `the_shipped_library_is_the_library`.

## Workflow follow-up

- [x] A fresh reviewer reviews and archives the change: promote D1, D2 and D6 (and D3, D4, D5, D9) to the `syntax`, `package-resolution` and `formatting` rationales.
