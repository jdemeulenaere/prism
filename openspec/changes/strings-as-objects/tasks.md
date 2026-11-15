# Tasks

Each group ends with `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets` and `cargo test --workspace` green, read from their `test result:` lines, and is one commit, "Implement strings-as-objects: <group>". Every new scenario gets a case under `crates/prism-cli/tests/fixtures/<spec>/` named after it; executable ones run under `--check-allocations`.

## 1. Reconcile

- [ ] 1.1 Re-read the main specs and the landed code; re-base each MODIFIED block of `specs/` on the current main text, keeping every scenario; turn into MODIFIED any ADDED requirement that now exists; verify with `openspec validate strings-as-objects --strict` clean and no INFO line; record what moved in `design.md` under "Reconciliation"
- [ ] 1.2 Settle D22: whether `numeric-tower`, `error-returns`, and the archives of `classes` and `explicit-file-imports` have landed; write in `design.md` which column of each table applies and what this change re-bases (the width of `crate::Int`, `Char.code`, the library's member file path); verify every file and function these tasks name still exists (`grep`)
- [ ] 1.3 Restate the string scenarios of `classes` (D12): "The same uses of a string are still moves" of its ownership delta and "Taking a string out of an object" of its `classes` spec, as MODIFIED blocks if `classes` is archived and as a note to its archiver otherwise; verify the two fixtures are in the list of 1.4
- [ ] 1.4 Count again (D23): run `prism check` on every case that expects `E5001`, `E4017`, `E5005`, `E5007`, `E4028` or `E4037`, or snapshots `field accessed while borrowed`, and list in `design.md` those whose every such diagnostic is about a `String`; verify the list against the 97 of D23 and explain each difference

## 2. The string object and the runtime's string module, beside the old one

- [ ] 2.1 `crates/prism-object/src/lib.rs`: add `StringContents`, `STRING_SURROGATE_BIT`, `STRING_STRIDE`, the allocation size function, `VARIABLE_SIZE_FLAG`, `VALUE_FLAG` and `variable_kind` (the descriptor's `reserved` word); unit tests for the size of every byte length from 0 to 300 and for the limit of 2^31 - 1 bytes
- [ ] 2.2 Move `crates/prism-runtime/src/string.rs` to `string/legacy.rs` behind `string/mod.rs` with no change of behaviour; verify `cargo test -p prism-runtime` is unchanged
- [ ] 2.3 `string/object.rs`: the view of a string object, the `String` descriptor (`prism_rt_string_descriptor`, no drop and no trace entry), allocation and free through `VARIABLE_SIZE_FLAG` in `object.rs` (`free_object`, `free_slowly`), the static empty string, `true`, `false`, `null` and the 128 ASCII strings; test that a release of the last reference frees a block of the size the lengths give, under the allocation check's quarantine, and that a static string survives 100,000 releases
- [ ] 2.4 `string/create.rs`: the counting pass, the breadcrumb writer, `from_utf8`, `from_utf16` and the builder that joins surrogate halves (D8); a generator of texts mixing one- to four-byte scalars and lone surrogates; differential tests of length, bytes, surrogate bit and breadcrumbs against `encode_utf16` and a scalar-by-scalar reference, with pairs at every offset from 60 to 68 and 124 to 132
- [ ] 2.5 `string/index.rs`: unit to byte and back, the walk that reads no byte past the text, `unit_at`, `substring` with its range error; differential tests of every index, forward, backward and random, and of every `(start, end)` of texts up to 140 units, against `encode_utf16`
- [ ] 2.6 `string/compare.rs`: `equals`, `compare` (unit order, D8), `hash`, `region_matches`, `index_of` and `last_index_of` for a string and a unit, with `ignoreCase`; differential tests against the same operations on `Vec<u16>`, including a scalar above U+FFFF against U+E000 to U+FFFF and a lone surrogate against a pair
- [ ] 2.7 `string/template.rs` and `string/convert.rs`: concatenation and templates with their exact size and one allocation (D15), the texts of scalars, `to_int`, `to_double`, case mappings, `repeat`, `replace`; tests that count allocations for an empty result, a result that is one part, and a join of two halves
- [ ] 2.8 The runtime table: `string_from_utf8`, `string_from_utf16`, `string_utf8`, `string_to_utf8` appended in `prism-object` and `object.rs`, `RUNTIME_TABLE_VERSION` 2; the two scenarios of "Foreign Code Makes and Borrows Strings" as Rust tests; run `prism-runtime`'s tests under Miri and the address sanitizer as `pool-allocator` did, and note the commands in `design.md`

## 3. A string is one word

- [ ] 3.1 `prism-object`: `TextEntry` returns a reference, `OBJECT_LAYOUT_VERSION` 3; `crates/prism-runtime/src/word.rs` (`prism_rt_word_to_string`, `default_text`, the texts of immediates) and `tests/word_tests.rs` follow
- [ ] 3.2 Backend representation: `representation`, `is_pointer` and `machine_type` (`representation.rs`); delete `Shape::String` and `StringField` and lay `String?` out as `Shape::NullPointer` (`layout.rs`); `needs_drop` and `string_function` in `glue.rs` (release, a count in place, `prism_rt_string_equals_at`); `runtime_type` and `machine_signature` in `externals.rs`
- [ ] 3.3 Backend lowering in `lower.rs`: literals as static objects (`write_string_literal` becomes the object's address and a count, with the data object, its relocation to `prism_rt_string_descriptor` in `artifact.rs` and `link.rs`, and breadcrumbs from the runtime's writer); `string_address` becomes the reference; `template` with the new table; concatenation, `StringLength` as a 32-bit load, `StringCharacter`, printing; `equality.rs`; slot type records and `type_descriptor` in `unit.rs`; `dump.rs`
- [ ] 3.4 Runtime: delete `string/legacy.rs`; `functions.rs` lists the entries of D17 and drops `prism_rt_string_clone` and `prism_rt_string_drop`; `output.rs` (`format_char`, printing a string with U+FFFD for a lone surrogate; a `Char` above U+FFFF, which the lexer accepts until group 6, is written as its scalar); `function_value.rs` (`call_with_string`)
- [ ] 3.5 `prism-compose`: `prism_compose_dump` returns a string (`entry.rs`, `functions.rs`), `tests/entry_points.rs`; `prism-ui`: `prism_ui_set_text`, `prism_ui_run_app` (`entry.rs`), `OwnedText` becomes `NodeText` holding a share (`node.rs`, `tree.rs` `set_text`), text handlers and typing (`input.rs`, `runtime.rs`), `test_support.rs`
- [ ] 3.6 Rust tests that built or read a `PrismString` (`lowering_tests.rs`, `run_cli_tests.rs`, the two crates' test supports) use references; the tests with a character outside the Basic Multilingual Plane assert units
- [ ] 3.7 Fixtures: the code-generation scenarios of this delta (layouts, signatures, literals, templates, glue); bless the `layout.snap` files and read each; verify `prism run --check-allocations examples/run/main.prism` and the four headless UI entries exit with status 0 and empty stderr
- [ ] 3.8 Run `PRISM_ASSERT_TIMING=1 PRISM_FRAME_RUNS=1 cargo test --release -p prism-cli --test app_frame_timing -- --ignored --nocapture`; `frame instructions` within 2% of each record and allocations of the median frame at most the record; a lower figure is written in the file with its reason

## 4. Strings are shared

- [ ] 4.1 `Type::is_shared_value()` in `crates/prism-typed-tree/src/types.rs` (a class type, `String`, or the nullable of either), used by `consume`, `copy`, `pass_receiver`, `copy_out` and `check_move_source` (`checker/ownership.rs`), by `decide_owned` (`captures.rs`) and by the two sites of `validate.rs`'s `expression`; the sites of `durability.rs`, `prepare_kept`, `infer_binary_op` and `infer_cast` keep `is_class_value()` until groups 7 and 8; record each site's decision in `design.md`
- [ ] 4.2 `crates/prism-mir/src/validate.rs` accepts a share of a `String` or `String?` place; unit tests in `prism-borrowck` that a shared string place is read, not moved (`uses.rs`, `conflicts.rs`), and that no drop flag is made for a string binding of a function that is not composable (a composable call still moves a local it is given until group 8)
- [ ] 4.3 `.clone()` on a string lowers to a share; owning closures share string paths (`decide_owned`, D10) and `E4028` and `E5007` are not reported for them
- [ ] 4.4 Convert the cases listed in 1.4 that expect `E5001`, `E4017`, `E5005`, `E5007` or `E4028` (D23): `// expect: ok`, `// run: 0`, a `stdout.snap`, no `stderr.snap`; verify with `cargo test -p prism-cli --test fixture_tests` that each runs clean under the allocation check, and that no case directory was removed (`git status` shows no deleted directory)
- [ ] 4.5 The scenarios of the `ownership`, `typed-tree` and `mir` deltas that group 5 does not need, as cases; bless `typed-tree.snap`, `mir.snap` and `elaborated-mir.snap` per spec and read each diff against D23's two kinds of change; a main-spec scenario of `mir` or `typed-tree` whose THEN names a move or a drop flag of a string ("Drops Are Elaborated After Borrow Checking" has four) is restated with a value that still moves, as a MODIFIED block of this delta with every scenario of its requirement
- [ ] 4.6 `compile_timing`: the shapes `string-literals` and `string-shares`; run `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` and verify near-linear growth and that `string_concatenation`, `template_parts`, `many_templates` and `moves_and_drops` did not grow

## 5. String fields without a guard

- [ ] 5.1 `TypeTable::is_guarded_field` answers false for a declared type of `String` or `String?`; verify with unit tests that `place_accesses` (`crates/prism-mir/src/build/access.rs`) takes no access for such a field and still takes one for a `List<String>` field and for a field of a type parameter
- [ ] 5.2 The MIR builder lends a share for a shared borrow whose place ends at a `var` string field (D11): the share into a temporary where `begin_borrow_accesses` began the access, scoped by `access_scope`, dropped where the access ended; a `&mut` borrow and a write take the field as it is
- [ ] 5.3 The scenarios of "A Var String Field Is Not Guarded", "A Shared Borrow of a Var String Field Lends a Share" and "A Borrow of a Var String Field Borrows a Temporary Share" as cases; convert the guard cases of 1.4 whose guarded field is a string, with Kotlin's output
- [ ] 5.4 Class properties (D12): the scenario "A class's var string property" and the two restated cases of 1.3; extend the generator `class_programs` with `String` properties read, lent and assigned during calls, its two forms agreeing under `--check-allocations` for the fixed seed
- [ ] 5.5 `compile_timing`: the shape `string-fields`; verify near-linear growth

## 6. Kotlin's text semantics

- [ ] 6.1 Lexer (`crates/prism-lexer/src/lexer.rs`: `lex_char`, `lex_escape`, `lex_unicode_escape`, `lex_string`): a character literal is one unit, surrogate escapes, pairs in strings, the two `E2001` cases with their help; `TokenKind::Char`, `Literal::Char` and `Constant::Char` carry a `u16`; the formatter prints literals as written; the `syntax` scenarios as cases and lexer tests
- [ ] 6.2 `compareTo`, `hashCode()` and `toString()` of `String` in `library/prism/core/primitives.prism` over private externals; `<`, `<=`, `>`, `>=` on strings through the operator convention; the `strings` scenarios for units, `Char`, lone surrogates, joined halves, order, hash and members as cases; restate the case that declares its own `String.compareTo`
- [ ] 6.3 `for (c in s)`: `ForIteration::String` in the typed tree, the checker's `for` statement (`checker/statements.rs`), `lower_for` in `crates/prism-mir/src/build/control_flow.rs`, the durability walk's match on `ForIteration`; the `loops`, `mir` and `typed-tree` scenarios as cases
- [ ] 6.4 `String + Any?` and `+=`: `arithmetic_result` and `infer_binary_op` (`checker/expressions.rs`), compound assignment, lowered as a template by `lower_template` (`crates/prism-mir/src/build/comparison.rs`); the `type-system` scenarios as cases
- [ ] 6.5 The diagnostics catalog rows of D21, edited in place; verify `fixture_codes_match_the_diagnostics_catalog` passes

## 7. Strings in Any, lists and states

- [ ] 7.1 `Type::has_word_form` and `TypeTable::has_word_form` accept `String`; `infer_type_test` and `infer_cast` (`checker/words.rs`) accept it as a target, the cast of a place sharing; the backend's `word_form` (`crates/prism-codegen/src/word.rs`), the type test by the runtime's descriptor and the checked unbox (`lower_is_type`, `crates/prism-codegen/src/lower/words.rs`)
- [ ] 7.2 `===` and `!==` on strings and on words holding strings are `==` (`infer_binary_op`, the runtime's identity test through `VALUE_FLAG`); the scenario "Equal strings are identical"
- [ ] 7.3 The scenarios of `type-system`, `execution` and `code-generation` about words, and cases for a string taken from a list element, given to `listOf` twice and read from a state without `.clone()`; remove `.clone()` on strings from `examples/` and `library/` where it is now redundant and verify the sessions' snapshots are unchanged

## 8. Composables and the toolkit

- [ ] 8.1 `is_keepable` (`crates/prism-compose-transform/src/stability.rs`) accepts `String` and `String?`; the body gives the composer a share of the parameter (`rewrite.rs`), a restart reads it as a share (`restart.rs`, `Operation::KeptParameter` in `lower.rs`); the scenario "A string parameter is kept and compared with =="
- [ ] 8.2 `Walk::place` and the two sites of `call` in `crates/prism-typechecker/src/durability.rs` use `is_shared_value()`; the `Rvalue::Keep` arm of `rewrite.rs` no longer marks a string `Source::Different`; the scenarios of "Strings Given to Composables Are Never Rejected" and "An equal string temporary skips its callee"; convert the `E4037` cases of 1.4
- [ ] 8.3 Kept closures: `prepare_kept` (`captures.rs`) captures a string by pointer or by share, and environment equality compares string captures with `prism_rt_string_equals` (`glue.rs`); the restated scenario "A handler owning a String kept by its handle" and "A handler that captures a local string"
- [ ] 8.4 Bless and read the cases and app sessions whose output counts recompositions; a count that rises is a finding to fix, not to bless; a main-spec scenario that states the old count is added to this delta as a MODIFIED block, with every scenario of its requirement, and `openspec validate strings-as-objects --strict` stays clean
- [ ] 8.5 Run the frame benchmark as in 3.8, with ten runs this time; write the figures in `design.md` beside D18's prediction, and the records in `app_frame_timing.rs` if they moved, with the reason

## 9. The string library

- [ ] 9.1 The twelve files of D20 under `library/prism/text/`, registered in `crates/prism-library/src/lib.rs`, each under 200 lines, their externals declared with `&String`; verify `library_tests.rs` (every module compiles, the line limit, `E6005` for every external) passes
- [ ] 9.2 A case per scenario of the library requirements of `strings`, each importing only the files it uses; a Rust test that runs every external against Rust's own operations on generated texts (`region_matches`, `index_of`, `replace`, `repeat`, the case mappings)
- [ ] 9.3 The import help (`diagnostics`, "Unresolved Library Names Suggest Their Import") names the text files; the scenario "A function used without its import"
- [ ] 9.4 `compile_timing`: the shape `string-members`; verify near-linear growth

## 10. Measurements and documents

- [ ] 10.1 `crates/prism-cli/tests/string_timing.rs` and its programs under `tests/benchmarks/` (D24); run it on a release build on an idle machine and write the figures against their targets in `design.md`
- [ ] 10.2 Documents: `docs/design/memory-model.md` (stage 3, first half, with the figures), `docs/design/surface.md` §2 (the length counted and the index written at creation) and §5 (what landed, what waits), `docs/design/interop.md` §9 (the string entries built), `docs/guide/prism-for-kotlin-developers.md` (strings), `AGENTS.md` §3 (the `strings` spec and the lines of the specs this change modifies)
- [ ] 10.3 `ROADMAP.md`, one line each: a lone surrogate escape in a string literal; Unicode category tables for `Char.isDigit()` and `isLetter()`; extensions on a nullable receiver for `isNullOrEmpty()`; a `for` loop over a string that carries its byte position; an inline ASCII path for `s[i]`; `var` properties of class type without a guard
- [ ] 10.4 The checks of `openspec/config.yaml`: `prism check` on every file under `examples/`, `prism fmt --check examples/`, `prism run --check-allocations examples/run/main.prism`, the four headless UI entries, and `openspec validate strings-as-objects --strict`

## Workflow follow-up

- A fresh reviewer attacks the eleven points of `design.md`, "What a reviewer should attack", then archives.
- At archive, the orchestrator decides whether D8 and D9 (a `Char` literal of one unit, a lone surrogate escape rejected in string literals), D14 (`===` on strings is `==`) and D20 (string functions imported by file) get entries in `docs/decision-log.md`: each changes what users write.
