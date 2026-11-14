# Design: kotlin-format

## Context

`prism fmt` (`crates/prism-formatter`) parses a file, prints its syntax tree into a Wadler/Prettier document (`document.rs`: text, `line`, `soft_line`, hard line, indentation, `group`, `if_break`, comments) and renders it at 100 columns with Prettier's `fits` rule. A group is flat when it fits, broken otherwise, and broken whenever its contents hold a forced line break. The printer (`printer.rs`, `printer/*.rs`) already reads from the lexed tokens what the tree does not record (literal spellings, parentheses, braces), and places comments from a cursor that only moves forward. `format_source` checks on every run that its output parses to the input's tree with the input's comments.

That design reflows on purpose: the only things it keeps of the author's layout are blank lines, the one-line form of a closure or of a struct or enum body, and the braces. Three of its rules are what make Kotlin's layout unstable under it:

1. A list that fits is joined and loses its trailing comma (D7 of `prism-fmt`).
2. A group holding a forced line break is broken, so one closure over lines breaks its chain before every call, its operator run after every operator, and its argument list one per line.
3. Nothing reads a line break the author wrote inside an expression.

Constraints: the decision of `docs/design/surface.md` §6 (accepted as D-007); the guarantees of the `formatting` spec (meaning checked on every run, idempotency, comments kept in order); the single-file compilation unit invariant (formatting reads the file's own text only); no formatting option, since a configuration file would be a build file. `kotlin-spellings` is being implemented at the same time and edits the lexer, the parser and a few printer lines for `@Composable`, `++` and annotations.

## Goals / Non-Goals

**Goals:**
- Code laid out as Android Studio lays out Kotlin (official conventions, 100 columns) is a fixed point.
- The formatter still normalizes indentation, spacing, brace placement, `;`, trailing whitespace and lines over 100 columns, and still has one output for a given input.
- One pass: the printer builds one document and the renderer lays it out once.

**Non-Goals:**
- Reproducing every layout Android Studio leaves alone. A break is kept only where the conventions put one (D2); a one-line block is still broken (D9).
- New syntax. Annotations on types, parameters and lambdas arrive with `kotlin-spellings`, printed inline by that change.
- A lossless syntax tree (D13 of `prism-fmt` stands).

## Decisions

### D1. "The author wrote a break here" is the lexer's newline flag on the token after a break place

The lexer already gives every token `is_preceded_by_newline`: a newline lies somewhere between the previous token and this one, in whitespace or inside a comment. The parser uses that flag for its newline rules; the formatter kept the tokens but ignored it.

A **break place** is a position between two adjacent tokens where D2 allows a kept break. Each is found from a span the tree records: the `.` or `?.` after a member access's target, the operator after a left operand, the token before a value (`=`, `->`), the token after a condition's `)`, the `else` after a then branch, the `get` of a getter. The author wrote a break there when the flag is set on the token after the place: on the `.` itself, on the first token of the right operand or on the operator (D4), on the first token of a value, a body or an `else`.

So the decision uses nothing the lexer does not already produce, costs one array lookup per place, and cannot disagree with the parser about what a line break is. It ignores columns and every other space of the input.

Rejected:
- **Recording line breaks in the syntax tree.** Every compile would carry layout it never reads, and every stage's exhaustive walks would grow.
- **Comparing source offsets with `source[a..b].contains('\n')`.** Same answer, one scan per place instead of a flag read, and a second definition of "newline" beside the lexer's.
- **A token-stream reindenter**, which is how IntelliJ keeps breaks: it cannot break a line that is too long or add a trailing comma without becoming a second formatter, and `prism-fmt` D1 rejected it for that reason.
- **A lossless syntax tree** (rowan): the right long-term base for the formatter and the language server, but it replaces the parser's output type for every stage. It stays the follow-up `ROADMAP.md` lists.

Cost: none for the compiler. For the formatter, one flag read per break place.

### D2. Where a written break is kept

Exactly where the formatter may itself break a line, plus three places where Kotlin code breaks by hand:

| Place | Printed as |
|---|---|
| before `.` or `?.` of a chain (any member, a field included) | the member starts a line |
| after a binary operator; before `?:` | the operator ends the line, `?:` starts one |
| after `=` of a declaration, an assignment or an expression body; after a `when` branch's `->` | the value starts the next line |
| after `=` of a named argument, a default value, a getter or a setter | same; the formatter never breaks there by itself |
| before the body of an unbraced `if` branch or loop | the body starts the next line |
| before an `else` that follows an unbraced branch | `else` starts a line |
| before a property's `get` | the getter starts the next line |

Everything else is joined: a newline after a `.`, before `=`, inside a type, around the single index of `x[i]`, between the items of a list without a trailing comma (D3).

A line break is never kept between `}` and `else`: `} else {` is brace placement, which the formatter normalizes. A string template written over lines stays verbatim on the line of its `=` (D16 of `string-templates`), since its later lines are printed as written and moving its first line would misalign them.

Rejected:
- **Keeping every written line break** (a reindenter's behaviour). The output would depend on breaks no convention places, such as `foo.⏎bar` or `val x⏎= 1`, and two authors' files would not converge.
- **Only the three places §6 names** (chains, `=` and `->`, `else`). `calc.kt` breaks before `?:` and Kotlin code breaks `&&` runs by hand; leaving operators out would join them whenever they fit.
- **Keeping the side of an operator** the author chose (`a⏎&& b`). The Android guide puts the break after an operator; one form keeps diffs quiet. The break is kept, the operator moves to the end of the line.

### D3. The trailing comma decides a list's layout

A list with a comma after its last item is printed one item per line. A list without one is flat when it fits, whatever breaks it was written with, and otherwise broken one per line with a trailing comma, which makes that layout stable. This is Black's "magic trailing comma", and what ktfmt's Kotlin style does. It applies to every comma list the formatter breaks: parameters, arguments, shorthand fields, payloads, constructor patterns, destructuring entries and index lists. The parser already accepts the trailing comma in each.

The printer reads it from the tokens: the token before the list's closing delimiter is a `,`.

Rejected:
- **Keeping a list broken when the author broke after its `(`** (what Android Studio does). Two lists with the same items would have two stable layouts with no visible mark of which is meant, and §6 decides the comma is the mark.
- **Joining lists that fit even with a trailing comma** (today, D7 of `prism-fmt`). It is the 36.6%.
- **Removing a trailing comma when the author's list was on one line** (`f(a, b,)`). The formatter would have to guess whether the comma or the line is the mistake; the comma wins, as in Black.

### D4. Loose groups: a construct fits when its first line fits

A new kind of group. A **loose** group holds a forced line break and is still laid out without breaking its own `line`s when its text up to that first forced break fits in the rest of the line. Its nested groups then decide for themselves, since the lines after the first were not measured. `loose_group(contents)` builds one when the contents force a break, and an ordinary group otherwise. The renderer gets a third mode beside flat and broken; `fits` already stops at the first forced break, so it needs only to walk a loose group in flat mode.

An `indent_if_break` document goes with it: contents indented one level when their group is broken, and not otherwise. Without it a closure over lines inside a group laid out loose would be indented one level too deep (`Text(buildString {` followed by a body at eight spaces).

Chains, operator runs, the right side of `=` and `->`, unbraced branches and loop bodies become loose groups. This is what makes "a line that fits is never broken" true around closures over lines and kept breaks: `items.filter {` ... `}.map {` ... `}` stays, and so does `val x = a + f(` ... `)`.

Rejected:
- **Prettier's `conditionalGroup`** (try several complete layouts in order). It lays a subtree out more than once, which is where Prettier's worst-case cost comes from, and needs each candidate built as a separate document.
- **Measuring every line of the kept layout**, falling back to the fully broken one when any is too long. A nested group's own layout is not known while its parent is measured, so the measure would have to lay it out: super-linear. The price of the first-line rule is that a line after the first can exceed 100 columns when nothing inside it can break; `Indentation and Line Width` already allows a line the rules cannot break.
- **Keeping today's rule and special-casing closures.** Kept breaks (D2) and trailing commas (D3) force line breaks too; every one would need its exception.

A loose group whose first forced break is a comment on a line of its own is broken as an ordinary group is. Laid out loose, such a comment would start a line at the group's own indentation, and the next run, which sees a written break before it (D1), would indent it with what it precedes: the two runs must agree, so the first one indents too. `loose_group` finds this by walking its contents up to their first break.

Cost: one more `fits` per nested group of a group laid out loose, each bounded by the line width, and the walk to the first break when a loose group or a list holding lines is built, bounded by what precedes that break. Rendering stays linear in the size of the file; nesting such groups to depth `d` on one line walks that line `d` times.

### D5. Rows

The kept breaks of a chain or of a run of operators of one precedence cut it into rows. Each row is its own loose group whose break places are the ones today's rules give (before each `.` or `?.` that starts a call when the chain has two calls or more; after each operator, before `?:`), and rows are joined by hard line breaks, every line after the first one level deeper than the first. So a row that fits stays, a row that does not breaks at each of its own places, and the other rows are untouched.

`chat.kt` needs this: `_messages.groupingBy { it.author }.eachCount()` then `.toList()` then `.sortedByDescending { ... }` is three rows.

Rejected:
- **All or nothing** (ktfmt, Prettier): one written break breaks before every call. It rewrites that sample.
- **One loose group with hard breaks at the kept places.** Only its first row would be measured; a later row that is too long could not break.
- **Never breaking a chain that has a kept break.** A long row would stay over 100 columns with break places available.

### D6. A list that holds an item over lines

Today such a list is always broken one per line, because the item forces its group. Under D3 a list without a trailing comma should be joined "when it fits", and D4 says what that means around several lines. But joining blindly would collapse a list written one per line before trailing commas were allowed:

```
Scaffold(
    topBar = {
        TopBar()
    },
    floating = true
)
```

So the first item's line decides. When the author wrote the first item on the line of the opening delimiter (`Text(buildString {`), the list is a loose group: it stays on that line, and the closing delimiter follows the last item. Otherwise it is broken one per line and gains its trailing comma, as today. A list one of whose own comments ends a line is broken one per line, as today.

Rejected:
- **Always one per line** (today): rewrites `Text(buildAnnotatedString {` ... `})`, `launch(context, block = {` and every call that hugs a closure.
- **Always on the opening line**: collapses the `Scaffold` above into `Scaffold(topBar = {` ... `}, floating = true)`.

This is the one place where a newline outside D2's table changes the output; it is read by D1's flag, on the first token of the first item.

A comment that ends the list's first line also breaks it one per line: `foo(named = // why` followed by its value on the next line reads better as an item on its own line, and it is what the list's own comments do. The printer decides this on the document, by walking the first item that forces a break up to that break (`Document::first_line_ends_with_comment`); the walk stops at the break, so its cost is bounded by one line. A comment that merely precedes the break counts too: a block comment before a break that the width forces ends its line in the output, so the next run sees a line-ending comment, and both runs must agree.

### D7. Unbraced `if` and loop bodies

An unbraced `if` is one loose group with three places: before the then body, before `else`, before the else body. Each is a hard break where the author wrote one (D2) and a `line` otherwise, so `if (c) a⏎else b` stays, the one-line form stays when it fits, and an `if` whose first line does not fit breaks at all three, as today. `else` stays at the indentation of the line its `if` starts. An unbraced loop body is a loose group with one place. The spec gains the requirement that describes this layout, which only `prism-fmt`'s rationale stated.

Rejected: rows for `if` (D5). Its three places are not alike, and the fully broken form is the only one the conventions show for an `if` that does not fit.

### D8. Comments

Placement is unchanged (D3 of `prism-fmt`): comments are taken in source order, and the meaning check compares them in order on every run. What this change adds is what happens at a kept break:

- A comment that ends a line (a line comment, or a block comment alone at the end of its line) already forces a newline in the output. Since a newline then lies between the two tokens around the place, D1 sees a written break there, so the layout and the comment agree.
- A comment after the token before the place, on that token's line, stays at the end of that line when nothing but comments follows it there (`Printer::comments_ending_line`); a comment on its own line stays on its own line after the break, before what follows. Chains and the right side of `=` used to move the first kind to its own line; they no longer do (`val y = 1 + // plus` keeps its line).
- A comment no longer breaks more than its own line: `a + b + // why⏎c + d` keeps `a + b +` and `c + d` as its two rows, where today every operator would break.
- A list one of whose own comments ends a line is still one item per line (D6).
- Joining a line that carried a trailing comment (`items.` with a comment, then `size`) brings two line-ending comments together. The second now starts a line of its own at the indentation of what prints it, which is where the next run reads it; before, it was pushed one level deeper after a space, and the next run moved it (found by the corpus variants on "A break where no rule keeps one is joined"; the same happened before this change to `(a + b // why` followed by `) // total`).
- A comment between a single index and its `]` stays before the `]`. Printed after it, it put a newline before the `=` of an assignment, which no longer parsed; the meaning check refused the file.

### D9. What is still normalized

Blocks stay broken over lines, an empty one `{}`, with one statement per line; `when` keeps one branch per line; a closure keeps its rule (one item written on one line stays when it fits; anything else is broken). Blank lines keep their rule, one blank line between top-level declarations included. Annotations and context parameters stay on their own lines.

Rejected:
- **Keeping a one-line block** (`if (x) { return }`), which Android Studio leaves alone. The conventions' own examples put a block's statements on their own lines, none of the six samples has one, and a formatter that keeps both forms has to keep `{ a; b }` too.
- **No longer adding a blank line between top-level declarations.** Android Studio adds one only before a declaration with a comment or annotation above it. The samples never put two declarations other than `val`s on adjacent lines, the line diff of gate 1 ignores blank lines, and ktlint's `blank-line-before-declarations` asks for this. Revisit if a port shows adjacent one-line functions.

### D10. Imports are one block

Blank lines between imports are removed, as the Android guide and ktlint's import ordering require; the order stays the byte order of the path text, which is ASCII order. When a comment lies among the imports the written order is kept (D9 of `explicit-library`), and so are the written blank lines, so that no comment changes neighbours. Unused imports stay: finding one needs name resolution, which formatting never does.

`vertical_list` takes, per item, whether the blank line after it is kept as written, always printed, or never printed, in place of today's "always" flag.

### D11. A getter keeps its line

A getter written on the line after its header stays there, block getters included; one written on the header's line keeps today's rule. Rejected: today's joining of every expression getter that fits, which rewrites `settings.kt`'s `val displayNameError: String?` followed by `get() = when {`.

### D12. The acceptance test

No sample of `docs/design/studies/user-code-samples/` parses today (classes, `by`, dotted imports), so the test has two parts.

1. `crates/prism-formatter/tests/kotlin-layouts/`: one file per Kotlin original, writing its constructs in today's syntax with the original's layout (`compose fun` for `@Composable fun`, a struct and extension functions for a class, a call for `throw`). Each must format to itself. These files are what "the Kotlin originals are fixed points" means until the originals parse; a file is deleted when its sample does.
2. A harness over every `.kt` and `.prism` file of the samples folder, and every file of `examples/` and `library/`. A file that parses must format to itself. A sample that does not parse must be on a list in the test, with the construct that stops the parser; a listed sample that parses fails the test. The list therefore shrinks as packets land, and never hides a sample that could be checked.

Both run in `crates/prism-formatter/tests/kotlin_layout_tests.rs`. The new scenarios also get golden files named after them, as every layout scenario does.

Rejected:
- **Only idempotency for the samples** (`format(format(x)) == format(x)`): the corpus tests already check that, and it says nothing about Kotlin's layout.
- **Printing the skipped samples without checking the list**: the test would stay green and empty forever.
- **A Kotlin-to-Prism rewrite of the originals inside the test**: a second, lossy parser.

### D13. Compile-time cost

None: no compiler stage, key or artifact changes, and the lexer and parser are read as they are. No shape is added to `compile_timing.rs`. The formatter stays one printing pass and one rendering pass; D4 gives the only new work in the renderer.

Measured on `format_source` alone (release build, best of five, the machine not idle but both versions run back to back), on generated files of closures over lines, chains with kept breaks, lists with trailing commas and operator runs: 8,000 lines take 13.7 ms before this change and 13.5 ms after, 32,000 lines 58.5 and 58.8 ms, 128,000 lines 240.2 and 241.1 ms, so about ×4.2 per ×4 in both. A call nested 200 deep around a closure over lines, the shape where D4's walk and D6's are repeated per level, takes 0.8 ms in both.

## Risks / Trade-offs

- **Idempotency of kept breaks.** A break the formatter adds becomes a written break on the next run. Every place therefore prints the same layout from a `line` that broke as from a hard break: the corpus tests (every fixture and example, and their variants with comments before every token, a trailing comment on every line, squeezed whitespace and long names) run with the new rules. → Fix any difference in the printer, never by relaxing the tests.
- **A line after the first can exceed 100 columns** inside a loose group when nothing in it can break (D4). → Allowed by `Indentation and Line Width`; seen only with a long tail after a closure over lines.
- **Pre-1.4 Kotlin without trailing commas** is joined when its lists fit (D3). → Decided in §6; a port that keeps one item per line writes the comma, as the Compose samples do.
- **`kotlin-spellings` edits the same crate.** → This change does not touch the lines that print `compose`, annotations or compound assignment operators; conflicts are rebased around that agent's edits.
- **`examples/` were formatted by the reflowing formatter**, so their lists are already joined or already carry a trailing comma. → Reformatting them changes little; restoring Compose's hand layout is packet 16 (`toolkit-as-compose`).

## Migration Plan

`prism fmt examples/ library/` in a commit of its own, after the formatter changes, with the diff read. `prism fmt --check examples/` stays the gate of `openspec/config.yaml` and of `.github/scripts/check-examples.sh`. Reverting is reverting the commits: the formatter has no state.

Done while applying: the command rewrites none of the 24 files, so there is no such commit. The reflowing formatter's output is a fixed point of the new one, as the last risk above expected.

## Notes from applying

- **Existing scenarios changed: two.** "Short call stays on one line" took a list with a trailing comma as its input; under D3 that list stays broken, so its input is now the same list without the comma. "Getters formatted" took a getter written on the line after its header and joined it; under D11 that getter stays, so its first input is now written on one line, and the new scenario "A getter on its own line stays there" holds the old input with its new result. `fmt_cli_tests.rs` follows.
- **Golden outputs changed without a scenario changing: three.** `patterns-guards-and-destructuring--breaking-lists` keeps the destructuring it wrote with a trailing comma one entry per line (D3). `comments-inside-lists-and-expressions` and `line-comment-inside-an-expression-or-type` keep `val y = 1 + // plus` and `val y = - // negated` on the line of their `=` (D4, D8); their scenarios' THEN clauses hold as written.
- **Requirements left as they were.** "Breaking Chains and Operators" and "Breaking After Equals and Arrows" still state what a break forced by the width does; "Rows Between Written Breaks", "A Line That Fits Is Not Broken" and "Written Line Breaks Are Kept" say when it applies and what is kept.
- **`kotlin-spellings` was editing the same printer files while this change was applied.** Its hunks (annotations, `const`, increments) were left alone: this change's last commits were staged from patches built on the committed files, and tested against the committed syntax crates while the shared tree did not build.

## Review

A fresh reviewer attacked the change with variants of every file of the corpus (the fixtures, `examples/`, `library/`, the design studies, the golden files and the Kotlin layouts) instead of rereading the diff: a line break at every place of D2, around every list item, a trailing comma on every list, comments of four kinds at those places, and seeded mixes of them all. The corpus as written had no counter-example. The variants had 535 among 24,512 inputs with comments at kept places and in lists, and 550 among 12,256 seeded mixes; the formatter before this change had 1,362 and 307 on the same inputs, so the change fixed more than it broke, but left a class of its own. The decisions below come from fixing them, and the variants are now tests (`corpus_tests.rs`).

### D14. A comment still to print counts as a written break

D8 argued that a comment ending a line "already forces a newline, so D1 sees a written break there". That holds only for a comment written between the two tokens of the place. The printer also moves comments to a place: one written before an `=` is printed after it, one before the `)` of a call's empty parentheses goes to the trailing lambda, one after a `.` waits for the next member. The first run then laid the place out as joined, with the renderer's continuation indentation after the comment, and the second run, reading the newline the comment had forced, laid it out as a kept break: the two differed (243 of the 535).

So `Printer::breaks_before` answers "a written break, or a comment not printed yet that starts or ends a line": both runs build the same document. With it:

- A row's leading comments are printed before the row's group, not inside it (`Row::leading`), so that a row is measured from its own first cell whether its comments were written on its line or on their own.
- Where an operator ends a row, the comments written on the operand's or the operator's line go after the operator (`first && // one`), where the next run finds them; before, `&&` was printed alone on the next line.
- A comment after the `.` of a member goes before the `.`, the only place of the two where a line may break. It used to wait for the next node: before an assignment's `=`, that put the `=` on a new line, which no longer parsed.
- Comments an item's layout did not place and that were written on lines of their own become leading comments of the next item instead of trailing the item (`inline_comments_at_end`), which is where the next run reads them: a blank line between two declarations then lands on the same side of the comment in both runs.
- The renderer indents what follows a comment one level deeper only when the comment ended a line of code, not a line of comments.

Rejected:
- **Formatting twice until the output is stable.** It hides the disagreement instead of removing it, doubles the cost, and "one pass" is a goal of this design.
- **Making the renderer's continuation after a comment match a kept break.** The renderer does not know which place the comment was printed at, and a kept break indents from the construct's own line, not from the comment's.
- **Keeping every comment where it was written.** The place may be one where no line can break (before `=`, after `.`).

Fixed with it, because the same variants found them and the main spec already implied the behaviour ("A comment before a closing brace or parenthesis MUST stay on its own line before it"): a comment before the `)` of a parenthesized expression was printed after it, which ended the expression before the operator that followed (an internal error, the file refused); so was one between the empty parentheses of a call with a trailing lambda, and one before the type of an `escaping` parameter; and block comments on their own lines before a block's `{` put the `{` on another line than its header on one run and moved inside the block on the next.

Cost: one scan of the comments not printed yet before the place, per place; they are the comments the node at that place prints next, so the printer stays linear.

### Review notes: annotated values

`kotlin-spellings` added annotations before expressions (`@Composable { ... }`) after D1 was written, and the tree's span of an annotated expression starts after its annotations. A place of D2 read the newline flag of the expression's own first token, so `val content =⏎    @Composable { Item() }` was joined, and `val content = @Composable⏎    { Item() }` moved its break before the annotation on one run and joined it on the next. `Printer::annotated_start` gives the first of the annotation tokens written directly before an offset, and `breaks_before` reads the flag there: the break before an annotated value is the one before its first annotation.

### Review notes: lists of parenthesized calls

D3 reads a list's trailing comma from the token before its closing delimiter, and the printer took that delimiter to be the last character of the call's or index's span. The span of an expression written in parentheses includes them, so for `(point(1, 2,))` the token before "the closing delimiter" was the call's own `)`: the trailing comma was not seen, the list was joined and the comma removed, against "The formatter MUST NOT remove a trailing comma". `Printer::closing_token_start` skips one closing token for each `(` written before the expression's own first token; a `when` in parentheses reads its `}` the same way.

### D15. The `)` of a condition over lines

The Kotlin coding conventions close a condition over lines on a line of its own, with the brace: `if (a &&⏎    b⏎) {`. Android Studio lays conditions out that way under the official style, and ktfmt does too. The formatter printed `b) {`, and joined the conventions' own form into it: the golden file of "A break after an operator is kept" held `if (name.isBlank() ||⏎    email.isBlank()⏎) {` as its input and `email.isBlank()) {` as its expected output, so a layout of the conventions was not a fixed point, against "Kotlin Layouts Are Fixed Points". No sample of D12 has a condition over lines, which is how the acceptance test missed it.

`Printer::condition` prints the header of an `if`, a `while` and a `when`:

- A condition that is a run of operators and does not fit breaks after its operators, and its `)` goes on a line of its own (a `soft_line` in the header's group).
- Around a condition printed over several lines, the `)` stays where the author wrote it: a seventh place of D2. `b) {` is not rewritten, since half of existing Kotlin is written that way and Android Studio leaves it until asked to reformat.
- A condition that is a call, a chain or a closure keeps `)` after it when the formatter breaks inside it (`if (compute(⏎    a,⏎)) {`), as the right side of `=` does for the same expressions.
- A comment before the `)` stays before it, where the main spec already puts it ("A comment before a closing brace or parenthesis"); it used to move to the body.

Rejected:
- **Always moving the `)` of a condition over lines to its own line** (what Android Studio's reformat does). It rewrites `b) {` everywhere, and the rule of this change is that a written layout the conventions allow stays.
- **ktfmt's block form** (`if (⏎    condition⏎) {`): not what Android Studio produces.
- **The same for every condition the formatter breaks**, calls included: `)` alone above `) {`.

### D16. The closing delimiter of a list that stays on its opening line

D6 put the closing delimiter of such a list after its last item. Compose code closes it on a line of its own when the item over lines is a chain, as the Compose basics codelab does:

```
Column(modifier = Modifier
    .weight(1f)
    .padding(bottom = extraPadding)
) {
```

Both forms are written, so the closing delimiter of a list laid out by D6 stays where the author wrote it: an eighth place of D2, read from the newline flag of the delimiter. A list that is joined or broken one per line is not concerned.

Cost of D15 and D16: one flag read per condition and per list holding lines.

### Review notes: the corpus properties, and what stays

- **The properties are tests.** `corpus_tests.rs` now walks `library/` and `docs/design/studies/` too, and checks the meaning a second way, without the parser: the output holds the input's tokens and comments, apart from the commas, semicolons and parentheses the rules add or remove, and the order of the imports. Beside the four variants `prism-fmt` had, it formats each file with a line break at every place of D2, with every list one item per line, with a trailing comma on every list, with long names on those, with comments of four kinds at the places of D2 and around list items, and with six seeded mixes: about 70,000 inputs in 4 s, each formatted twice. Sixty more seeds (190,000 inputs) found nothing else.
- **A line after the first of a loose group may pass 100 columns (D4): kept, with its line in `ROADMAP.md`.** What breaks inside such a line still breaks (an argument list, a nested chain); what does not is the group's own places after its first line: `} + second + third + ...` after a closure over lines, or the items after a closure in a list that stays on its opening line. With every identifier of the corpus made 24 characters longer, the formatter leaves no more lines over 100 columns than the one before this change did (848 and 846 lines in 2,491 files, the two more being in files only the new parser reads), so the shape does not occur in the code we have. Breaking there needs either a second layout of the group (the super-linear cost D4 rejected) or a fill mode in the renderer whose continuation lines would have to match what D5's rows print on the next run. The author can break such a line by hand, and that break is kept.
- **One internal error stays**, and is the parser's: in a nested pattern, `Expr.Lit⏎(0)` parses as a value pattern holding a call, and `Expr.Lit(0)` as a constructor pattern (`patterns`, D2: a constructor pattern's `(` is on the line of its name). The formatter joins the two lines, the meaning check sees another tree and refuses the file. `ROADMAP.md` has the line.
- **The commit that did not build** (`ec4a8044`, "kept breaks and rows") was committed while another agent's edits of the syntax crates were in the shared tree; its message says the golden test had not run. Nothing of it remains: every later commit of the change, and each commit of this review, passes `cargo test -p prism-formatter`, and the head was built and tested from a clean export when the change was archived.
