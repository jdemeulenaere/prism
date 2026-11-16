# Design

## Context

An import line is parsed into an `ImportDecl` (`is_root`, `path`, `span`) by `parse_import_decl` (`crates/prism-parser/src/parser.rs`). Everything after the parser reads those declarations or the resolved graph, never the text: the resolver's graph (`prism-resolver/src/graph.rs`, which also builds library nodes), the member files' reach (`prism-typechecker/src/members.rs`), the precompiled library's headers (`prism-pipeline/src/image.rs`, resolved paths), the watch session's file set (the graph and the targets of resolve errors), the build cache's keys (source text and resolved direct imports' ABI hashes). The formatter prints imports from the declarations and reads comments and line breaks from the tokens. Resolve errors (`E1002`, `E1005`, `E1006`) carry the import's path but no location. See `proposal.md` for why.

## Goals / Non-Goals

**Goals:** a grouped line that means exactly its expansion everywhere; the same per-name cost as separate lines; errors that point at the name; a formatter that prints groups and never changes which lines exist.

**Non-Goals:** star imports, aliases, default imports, an import of a directory (D-013, D-021 stand); nested groups; the formatter grouping or ungrouping on its own; help texts suggesting an addition to an existing group.

## Decisions

### D1. The form: a directory path, `/`, and braces of names

`import /a/b/{c, d}` (root-anchored), `import /{c, d}` (files of the root) and `import {c, d}` (files beside the importer). Each name is one identifier: one file of the directory written before the braces. There is no `import a/{b}`: there is no sibling path with a `/` today (`import a/b` is `E2001`), and a group does not add one. No nesting (`{a, b/{c}}`): one directory per line is what makes a group readable, and a name with a `/` is `E2001`. The braces may hold a trailing comma and line breaks; the parser reads to `}` whatever the lines. Nothing may follow `}` on its line (`import /a/{b}/c` is `E2001`, "a group ends its import").

Alternatives: Kotlin has no grouped import; Rust's `use a::{b, c}` is the model, without its nesting and `self`. Brackets or a `*`-like spelling were not considered: braces are what D-022 wrote.

Cost: the parser reads a group token by token, as it reads separate lines; the group's directory is copied into each name's path (a few short strings, as each line's path is today).

### D2. A group is expanded by the parser

The parser produces one `ImportDecl` per name, in written order, each with the span of its name and a new field `group: Option<Span>`, the span of the whole line (from `import` to `}`), which only the formatter reads. So the resolver, the type checker, the ABI, the cache, the precompiled library and the watch session see exactly the imports of the expanded lines, and the graph, the direct imports (in order), the keys of the importers and the ABI hash inputs of a grouped line are those of its expansion. The file's own check key covers its source text, so rewriting lines as a group re-checks that file alone, as reordering lines does today (`build-cache`, "Grouping imports changes only the key").

Alternative: a grouped node in the tree, expanded by each consumer. Rejected: six consumers would each learn the form, and a missed one would make a group mean something else than its lines.

Cost: none per name beyond today's; one `Option<Span>` per import.

### D3. An empty group is an error; a group of one is accepted

`import /a/{}` names no file, so it is `E2001` ("a group names at least one file"). `import /a/{b}` is one import; it appears naturally when names are removed from a group, so it is not an error, and `prism fmt` prints it as `import /a/b` (as `rustfmt` prints `use a::{b};` as `use a::b;`), unless a comment inside the braces would have to move.

### D4. Duplicates follow today's rule

A file imported twice, by two lines, by two spellings, or twice in one group, is imported once (the resolver's set of direct imports), with no diagnostic. The formatter keeps every name, as it keeps every line: it resolves nothing, so it cannot tell a duplicate spelled two ways.

### D5. Errors are per name and point at it

Parse errors in a group are at the offending token. The resolver's errors name the expanded path (`/prism/compose/material3/nothing`), which a grouped line does not hold as written, so `E1002`, `E1005` and `E1006` now carry the import's place (the importing file and the import's span: the name's in a group, the line's otherwise) and show `--> file:line:column`. This also locates them for plain lines, where they had no location. The place is attached where the resolver walks a file's imports, so the functions that resolve one path stay as they are. Help texts that tell the user which import to add keep suggesting one plain line (`add 'import /prism/core'`): the formatter does not merge lines, and a plain line is always correct.

Cost: a path and a span on an error, built only when there is an error.

### D6. The formatter prints groups, sorts, and never merges or splits

An import line is printed as written: a plain line as today, a group as its directory, `/`, and its names as a comma list of "Breaking Lists" (joined when it fits and has no trailing comma; one name per line, indented, each with a comma, when written with a trailing comma or too long). Sorting extends "Imports Are Sorted": lines by their text after `import`, a group's text being its directory followed by `/{`, so a group follows the plain lines of its directory and its subdirectories (`{` sorts after every name character in ASCII); names inside a group are sorted the same way. A comment anywhere among the imports, the braces included, keeps every line and name in written order, as a comment among lines does today, since comments only move forward with the code around them.

The formatter never merges lines into a group or splits a group into lines (except the group of one, D3): which lines a file has is the author's choice, like a line break the conventions keep, and doing it on its own would rewrite every file's header on the first `prism fmt` after this change.

Alternatives: sort a group by its first expanded path (it would sit among the plain lines of its directory); rejected because the text order is the one rule already stated and is what a reader sees. Merging three or more lines of one directory automatically; rejected above.

Cost: sorting is over lines and names, as today over lines.

### D7. Tests read groups as their expansion

The formatter's meaning check already compares the expanded imports, sorted, with spans (the group's included) erased; the corpus test compares the tokens of import lines, which it now reads to the closing brace and expands, and its layout variants treat a group's braces as a list (line breaks, trailing commas and comments around its names).

### D8. Which files are converted

A group where a file imports three or more files of one directory, in `examples/` and in `library/`; two lines stay two lines. The conversion is one commit, last, so that it is easy to redo over other changes that edit import blocks (`kotlin-collections` removes the collection interfaces' imports).

### D9. A long group is filled (the owner's answer, 2026-11-17)

A group that does not fit on one line is filled, as a paragraph is: the first line holds `import`, the directory, `{` and the names that fit after it; each later line is indented once (four columns) and holds the names that fit; a name that does not fit starts the next line; `}` follows the last name, on the last line, and the filled group has no trailing comma. When `import`, the directory, `{` and the first name do not fit, the first line ends with `{` and the names start on the next. A group written with a trailing comma, or holding a comment inside its braces, keeps the layout of "Breaking Lists" (one name per line when broken): the trailing comma is the author's request for that layout, and a comment stays beside its name, which filling around line comments would not keep simple. The fill is computed by the printer, not by the document renderer: an import line starts at the first column, so each line's width is known as it is filled, and the names are identifiers that never break.

Why `}` on the last line rather than on its own (as `rustfmt` prints a `use` list): the form exists to make import blocks short, and a line holding only `}` would add one line per long group. Why no trailing comma: a trailing comma inside braces keeps a list broken one item per line ("Trailing Commas Keep Lists Broken"), so a filled group that printed one would not format to itself.

Alternatives: one name per line (the implementer's choice, replaced: the tour's header stayed at 38 lines of text); `rustfmt`'s layout (`{` ending the first line, names filled, `}` on its own line): two more lines per group. A `fill` primitive in the document renderer (Prettier's `fill`): general, but nothing else uses it, and the imports' column is known.

Cost: linear in the group's names, as joining them was; no `fits` measurement by the renderer.

## For the owner

- **Sibling groups (`import {model, screen}`) are accepted.** Options: (a) accept (chosen): the rule is uniform (braces name files of the directory written before them, the importer's own when none is), it costs no more than the root-anchored form, and the library has 16 files importing three or more siblings (up to nine: `hash_map_views`); (b) reject, as the brief leaned: one form fewer to teach, but a library or app directory of many small files keeps long sibling blocks. Reversible either way before release; (a) to (b) would rewrite the files that use it.
- **A group of one is printed as a plain line by `prism fmt`.** Options: keep it as written; print it plain (chosen, as `rustfmt` does); reject it (`E2001`). An error would punish an edit in progress.
- **A group sorts by its text, after the plain imports of its directory.** The alternative, by its first name, is equally simple to implement.
- **A group too long for a line is one name per line** (superseded by the owner's answer below and D9: it is filled), as every list of "Breaking Lists" is, so the tour's header (`examples/demo/ui/ui.prism`) went from 39 import lines to 7 import lines over 38 lines of text. Options: keep Kotlin's list rule (chosen: one rule for every list, and a name added or removed is a one-line diff); fill each line with as many names as fit, as `rustfmt` does for `use` lists (a second list layout for the formatter, shorter headers). Changing it later rewrites only the formatting of long groups.

## Risks / Trade-offs

- [A tool that reads import lines as text, one per line, misreads a broken group] → none in the repository besides the formatter's corpus test, which is updated (D7); the `kotlin-layouts` and golden files keep plain lines where they test other rules.
- [Library files rewritten as groups change the precompiled image's sources] → the image is rebuilt by `cargo build`, and `the_shipped_library_is_the_library` checks it; the library's ABI hashes do not change (D2), only its files' source hashes.
- [Cold start] → the precompiled library serves library files without parsing them, so grouped library imports cost nothing at a start; measured before and after on the todo app.

## Migration Plan

Five task groups, each committed green: the parser and tree; resolution and error places; the formatter; measurements and the cache scenario; then the documents and the conversion of the examples and the library, as one commit after a rebase.

## Measured

On the owner's machine, release builds, `main` before the change against its head (instructions, which load does not move):

- `many-imports` resolve / check / cached check at 4,096 files: 2,627 / 5,860 / 5,230 M before, 2,627 / 5,862 / 5,228 M after; `small-files` at 4,096: 2,422 / 4,596 / 4,908 M before, 2,414 / 4,590 / 4,904 M after. The new shape `grouped-imports` (the same lines as one group): 2,632 / 5,872 / 5,230 M, linear (x4.07, x4.01, x4.11 per x4).
- Cold start of the todo app to `main`: 195.5 M instructions before and after the conversion of the examples and the library (the precompiled library serves library files without parsing them); after the rebase over `kotlin-collections`, 201.8 M on `main` and 201.9 M at this change's head.
- The whole `compile_timing` suite with `PRISM_ASSERT_TIMING=1`: no shape over its bound in instructions. Three are over their bound in time (`word-coercions` mir x4.6, `generic-overrides` type and mir x4.6), at the same figures on `main` before the change, on a machine 12 to 25 % busy: not this change's.

## Owner's answers (2026-11-17)

- Sibling groups (`import {a, b}`), a group of one printed as a plain line, and a group sorting after the plain imports of its directory: accepted.
- **A group that does not fit one line is filled, not broken one name per line**: names are packed up to the line width on continuation lines indented once, with the closing brace on the last line. The form exists to make import blocks short (the tour's 39 import lines became 7 groups but still 38 lines of text when broken one name per line). An author's trailing comma inside the braces keeps one name per line, by the formatter's existing rule. The reviewer implements this before archiving, with golden files and the idempotency case, and reformats the examples and the library with it.

## Review (2026-11-17)

A fresh reviewer, who wrote none of the change, implemented the owner's answer and probed the rest.

- **The owner's answer, D9.** Long groups are filled (`b6ea1ace`): golden files for a group too long for a line, a group written one name per line without a trailing comma, and a group whose first name does not fit after `{`, each formatting to itself; the "Breaking Lists" layout stays for a trailing comma or a comment inside the braces. Ten more shapes with comments inside and around groups (line and block comments, a comment on its own line, after `}`, among the lines) were formatted twice: all idempotent. The reformat of `examples/` and `library/` is its own last commit: the groups the previous formatter had broken one name per line lost the trailing comma it added, and `prism fmt` filled them. Two files changed, the tour (`examples/demo/ui/ui.prism`, whose header went from 38 lines of text to 10) and `library/prism/compose/layout/box.prism` (9 to 2); every other group already fit on one line. The counter's and the todo app's headers did not change.
- **The expansion is exact.** Every fixture with two or more import lines in a file (815 cases) was rewritten with its plain imports grouped by directory, line numbers kept, and run as the harness runs it (`prism run --headless --check-allocations` or `prism check`): the same status, output and, for `prism check`, the same units and ABI hashes, except where an import error points (at the name). Probes: a duplicate across a group and a line, two groups naming one file and a name twice in a group check; a group naming the file itself is `E1006` at the name; a missing name and a directory named in a group, workspace and library, are `E1002` at the name on a continuation line; groups in library files (sibling ones included) are what the shipped library holds; a group naming the member files' interfaces, which need no import (D-021), runs as the plain lines do (fixture `a-grouped-program-runs--with-the-member-files`). A watch session watches the same files for a group as for its lines, a missing name's target included and no other file of the directory (`a_group_is_watched_as_its_lines`).
- **Bug: a name after a line break read as `as`** (`5f7bd655`). `import /a/{b` with `as}` on the next line read `as` as one more name without a comma: the alias check looked only at the name's line. Now `E2001`, "expected ',' or '}'".
- **Is import order observable?** Every fixture's import lines reversed (line numbers kept): no status and no output changed, so no meaning (top-level values initialize on first read; ambiguity is an error whatever the order). Two messages changed: `E4012` named the exporting modules, and `E4034` an extension's contexts (suggesting the first), in import order. Since "Reordering imports changes only the key" promises unchanged diagnostics and `prism fmt` sorts import lines, both lists are now sorted by name (`3a61a01e`, fixtures `build-cache/reordering-imports-changes-only-the-key--*`). Sorting by the formatter therefore changes nothing a program or a diagnostic shows.
- **Errors that name an import to add** (`E4001`, `E4006`, `E4014`, the directory help of `E1002`) suggest plain lines, which work when pasted beside a group. `E1002`, `E1005` and `E1006` show the right line and column for a name on a continuation line.
- **Documents.** The guide and `AGENTS.md` section 2 name the form in a clause; D-013's rule reads true, since each name of a group is a file its import line names.
- **Costs**, release builds, instructions: `many-imports` at 4,096 files 2,698 / 5,986 / 5,329 M (resolve / check / cached check), `grouped-imports` 2,677 / 5,970 / 5,355 M (x4.05, x3.99, x4.11 per x4), `small-files` 2,455 / 4,685 / 4,946 M. The whole suite with `PRISM_ASSERT_TIMING=1`: no shape over its bound in instructions; `sealed-whens` mir x4.70 per x4 in time at 28 % load (x3.99 in instructions) passed when rerun alone (x4.50); eight more were undecided in time on a busy machine. The todo app's cold start: 201.7 M instructions to `main` before the reformat and 201.8 M after it (the precompiled library serves library files without parsing them).
