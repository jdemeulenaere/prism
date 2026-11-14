# Tasks

Layout scenarios are golden files in `crates/prism-formatter/tests/golden/`, `<scenario-slug>[--<form>].prism` beside its `.expected.prism`, as the header of `golden_tests.rs` describes; a scenario whose THEN is "identical to its input" has an expected file equal to its input. Each group ends with `cargo test -p prism-formatter` green, the corpus tests included (every fixture and example, with comments everywhere, trailing comments, squeezed whitespace and long names), since they are what checks idempotency and the meaning of each new rule.

## 1. The document algebra (D4)

- [x] 1.1 In `crates/prism-formatter/src/document.rs`, add loose groups (`Group` gains `loose`; `loose_group`, `broken_group`), `Document::IndentIfBreak` with `indent_if_break`, and the renderer's `Mode::Loose` in `render` and `fits`: a loose group is laid out without breaking its own lines when the text up to its first forced break fits, and its nested groups then measure themselves. `forces_break` answers for both. Verify with unit tests in `document.rs`: a loose group around a hard line stays on its first line when it fits and breaks when it does not; `indent_if_break` indents only in a broken group; a group nested in a loose one after its first line still breaks on its own.

## 2. Lists (D3, D6)

- [x] 2.1 In `printer.rs`, make `comma_list` read the trailing comma from the token before the closing delimiter and print such a list as a `broken_group`; build the others with `indent_if_break`; lay out a list holding an item over lines as a loose group when its first item's first token has no newline before it and none of the list's own comments forces a break, and as a broken list otherwise. Add `Printer::breaks_before(offset)` (D1): the newline flag of the token at an offset.
- [x] 2.2 Golden files: "A trailing comma keeps a list one item per line", "A trailing comma breaks a list written on one line", "An argument over lines stays on the line of the parenthesis", "A list written one per line around an item over lines gains its trailing comma", "A list without a trailing comma is joined"; change the input of "Short call stays on one line"; re-bless the golden files whose inputs carry a trailing comma and read each diff against its scenario.

## 3. Kept breaks and rows (D1, D2, D5, D7, D8, D11)

- [x] 3.1 In `printer.rs`, add `rows` (the cells of a row joined by a `line` or `soft_line` in a loose group, rows joined by hard lines, continuation lines one level deeper). In `printer/expressions.rs`, rebuild `chain` on it (a row starts at each `.` or `?.` with a written break; comments on the previous line stay there) and `binary` (a row starts after each operator with a written break on either side, before `?:`).
- [x] 3.2 In `printer/statements.rs`, make `right_side` keep a written break after `=`, `op=` and `->` (a hard line and one level), and otherwise a loose group with `indent_if_break`; add `value_after_equals` for named arguments (`argument`), parameter and field defaults, getters and setters; make `loop_body` keep its break. A template over lines stays on the line of its operator.
- [x] 3.3 In `printer/expressions.rs`, rebuild `if_expression` as one loose group with its three places (D7), comments before `else` staying before it.
- [x] 3.4 In `printer/declarations.rs`, keep a getter on its own line when `get` has a newline before it (D11), block getters included.
- [x] 3.5 Golden files: "Breaks before some calls of a chain are kept", "A break after an operator is kept", "A break after an equals sign or an arrow is kept", "A break before an else is kept", "A break where no rule keeps one is joined", "A comment at a kept break stays beside it", "A row that does not fit breaks alone", "A chain around closures over lines stays joined", "An initializer holding lines stays on the line of its equals sign", "A long unbraced if breaks at each branch", "A getter on its own line stays there"; change the input of "Getters formatted" here and in `crates/prism-cli/tests/fmt_cli_tests.rs` (`getters_formatted`), and add its kept form there.

## 4. Imports (D10)

- [x] 4.1 In `printer.rs`, replace `vertical_list`'s `blank_after` flag by a `BlankLine` (as written, always, never); in `printer/declarations.rs`, print no blank line between two imports unless a comment lies among them. Golden file "Blank lines between imports removed".

## 5. The Kotlin layouts (D12)

- [x] 5.1 Write `crates/prism-formatter/tests/kotlin-layouts/{counter,todo,feed,chat,settings,calc}.prism`: the constructs of each `.kt` sample of `docs/design/studies/user-code-samples/` in today's syntax, with the original's layout, each headed by a comment naming its original and what was respelled.
- [x] 5.2 Add `crates/prism-formatter/tests/kotlin_layout_tests.rs`: "The layouts of the Kotlin samples are fixed points" over that directory, and "Samples, examples and the library are fixed points" over the `.kt` and `.prism` samples, `examples/` and `library/`, with the list of skipped samples and its ratchet. Add `kotlin-layouts` to the corpus of `corpus_tests.rs`.

## 6. Examples and library

- [x] 6.1 Run `prism fmt examples/ library/`, read the diff, and commit it on its own. Verify `prism fmt --check examples/ library/` prints nothing, and that `openspec/config.yaml` and `.github/scripts/check-examples.sh` still run `prism fmt --check examples/`. Done: `prism fmt examples/ library/` rewrites none of the 24 files, so there is no commit. What the reflowing formatter wrote is a fixed point of the new one: its lists are on one line or already carry a trailing comma, and its breaks are kept. Restoring Compose's hand layout is a follow-up in `ROADMAP.md`.

## 7. Documents and checks

- [x] 7.1 Update the crate documentation of `crates/prism-formatter/src/lib.rs`, `document.rs` and `printer.rs` to the kept-break model; add the follow-ups worth doing to `ROADMAP.md` (one line each).
- [x] 7.2 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` (read the `test result:` lines), `openspec validate kotlin-format --strict`, and `bash .github/scripts/check-examples.sh`. Done on the shared tree, with `kotlin-spellings` in progress in it: 96 `test result:` lines, 4,468 passed, 0 failed, 21 ignored; `examples: ok`; the change validates; the formatter crate is clean under rustfmt and clippy, and what both still report is in files of `kotlin-spellings` (an import order in `printer/expressions.rs`, `prism-ast`, `prism-abi`, `prism-typechecker`, one clippy warning in `prism-lexer`).

## 8. Review

- [x] 8.1 Attack the change with layout variants of every file of the corpus rather than a reread of the diff, and keep the variants as tests in `crates/prism-formatter/tests/corpus_tests.rs` with a comparison of tokens and comments that does not use the parser.
- [x] 8.2 Fix what they find, each with golden files named after a new scenario: comments that reach a kept break (D14), breaks before annotated values, trailing commas of parenthesized calls, and closing parentheses written on their own line (D15, D16).
- [x] 8.3 Archive: sync the delta into `openspec/specs/formatting/spec.md`, promote the decisions to `rationale.md`, and keep in `ROADMAP.md` the follow-ups worth doing.
