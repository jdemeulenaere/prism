# Proposal: kotlin-format

## Why

Gate 1 of `docs/north-star.md` compares the lines of a Prism port with its Kotlin original, so the layout Kotlin's tools produce must be a fixed point of `prism fmt`. Today it is not: `prism fmt` reflows. It joins every list that fits, moves a getter back onto its header's line, breaks a chain before every call as soon as one of its closures spans lines, and breaks a list one item per line as soon as one of its arguments does. The user-code study measured the joining of lists alone at 36.6% of the lines of a ported counter. [D-007](../../../docs/decision-log.md) decides the fix (`docs/design/surface.md` §6): `prism fmt` follows the Kotlin coding conventions as Android Studio applies them and keeps the author's line breaks. This is packet 2 of the surface design, and it needs nothing from the other packets.

## What Changes

- **The trailing comma decides a list's layout.** A parameter, argument, shorthand field, payload, pattern, destructuring or index list that ends with a trailing comma stays one item per line, comma kept. A list without one is joined when it fits, and otherwise broken one per line with a trailing comma added. **BREAKING** for layout: `foo(\n    a,\n    b,\n)` no longer becomes `foo(a, b)`.
- **A written line break is kept where the conventions allow one**: before a `.` or `?.` of a chain, after a binary operator (before `?:`), after `=` and after a `when` branch's `->`, around the `else` and the bodies of an unbraced `if`, before an unbraced loop body, and before a property's `get`. The formatter reads "the author wrote a break here" from the newline flag the lexer already puts on the token after that place. Each such break is kept on its own: a chain broken before two of its five calls keeps exactly those two breaks.
- **A line that fits is never broken.** Something that spans several lines (a closure written over lines, a list with a trailing comma, a kept break) no longer breaks what surrounds it: `items.filter {` ... `}.map {` ... `}` stays as written, `val x = a + f(` ... `)` stays on the line of its `=`, and `Text(buildAnnotatedString {` ... `})` keeps its argument on the line of the `(`. The formatter breaks at a construct's own places only when the text up to the first line break does not fit in 100 columns.
- **The pieces between two kept breaks are a row**, laid out on its own: a row that fits stays on its line, and one that does not breaks at its own places, without touching the other rows.
- **Imports are one block**: blank lines between imports go, as in ktlint and the Android guide. The order stays the ASCII order of the path text, and unused imports stay, since the formatter resolves nothing.
- **What stays**: four spaces, continuation lines four more, 100 columns; blocks broken over lines with K&R braces; one statement, member and `when` branch per line; a closure of one item written on one line kept on it; blank lines kept, one at most, and one between top-level declarations; a declaration's annotations on their own lines; comments placed as today; the meaning check on every run and idempotency.
- **The acceptance test, in two parts.** Fixed-point files in today's syntax reproduce the layout of every construct of the six Kotlin originals in `docs/design/studies/user-code-samples/`. A harness formats every `.kt` and `.prism` sample of that folder that today's parser accepts, and every file of `examples/` and `library/`, and requires each to format to itself; the samples it cannot parse yet are an explicit list with the reason, which later packets shrink.
- `examples/` and `library/` are reformatted with the new formatter in a commit of their own.

Not in scope: annotations on types, parameters and lambdas, and `@Composable` and `++` themselves, which `kotlin-spellings` adds with their printing; keeping a one-line block (`if (x) { return }`) on one line; any formatting option.

## Capabilities

### New Capabilities
<!-- none -->

### Modified Capabilities
- `formatting`: lists laid out by their trailing comma; written line breaks kept before `.` and `?.`, after operators, `=` and `->`, around `else`, before unbraced bodies and before `get`; constructs that hold several lines staying on their lines; rows between kept breaks; lists holding an item written over lines; imports as one block; the Kotlin layouts as fixed points.

## Impact

- `crates/prism-formatter/src/document.rs`: loose groups (flat up to their first forced line break when that line fits), `indent_if_break`, `broken_group`, and the renderer's third mode.
- `crates/prism-formatter/src/printer.rs` (`comma_list`, `vertical_list`), `printer/expressions.rs` (`chain`, `binary`, `if_expression`, `argument`), `printer/statements.rs` (`right_side`, `loop_body`), `printer/declarations.rs` (imports, getters, defaults).
- `crates/prism-formatter/tests/`: golden files for the new and changed scenarios, `kotlin-layouts/` and `kotlin_layout_tests.rs`.
- `crates/prism-cli/tests/fmt_cli_tests.rs`: the getter scenario's input.
- `examples/**` and `library/**`: reformatted. `openspec/config.yaml` keeps `prism fmt --check examples/` as the gate.
- No compiler stage, error code, ABI or cache key changes: the lexer, parser and syntax tree are read as they are.
