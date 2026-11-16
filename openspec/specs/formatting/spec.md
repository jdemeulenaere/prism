# Formatting Specification

## Purpose
Defines `prism fmt`, the formatter that rewrites Prism source into one canonical layout: the command and its check mode, the layout rules, how comments, blank lines and written forms are kept, and the guarantees that formatting never changes meaning and is idempotent.

## Requirements

### Requirement: Format Command
`prism fmt <path>...` MUST rewrite each named file in place with the canonical layout. A file that is already formatted MUST NOT be rewritten. The command MUST print the path of each file it rewrote, one per line, and exit with status 0 when every file was formatted. Formatting MUST depend only on the file's own text: it resolves no imports, reads no configuration file, and has no style options.

#### Scenario: Formatting a file in place
- **WHEN** running `prism fmt main.prism` on a file containing `fun main( ):Int{return 1+2}`
- **THEN** the file then contains `fun main(): Int {\n    return 1 + 2\n}\n`, the command prints `main.prism`, and it exits with status 0

#### Scenario: Formatted file left alone
- **WHEN** running `prism fmt main.prism` on a file that is already formatted
- **THEN** the file is not written, nothing is printed, and the command exits with status 0

### Requirement: Formatting Directories
A directory named on the command line MUST be walked recursively, in sorted order, for files ending in `.prism`, skipping directories whose name starts with `.` and not following symbolic links to directories. A file named explicitly MUST be formatted whatever its extension.

#### Scenario: Formatting a directory
- **WHEN** running `prism fmt src` where `src/a.prism` and `src/b/c.prism` are unformatted, `src/d.prism` is formatted and `src/.hidden/e.prism` is unformatted
- **THEN** `a.prism` and `c.prism` are rewritten and listed, `d.prism` is neither rewritten nor listed, and `.hidden/e.prism` is untouched

### Requirement: Formatting Standard Input
The path `-` MUST read source from standard input and write the formatted source to standard output.

#### Scenario: Formatting standard input
- **WHEN** running `prism fmt -` with `val x=1` on standard input
- **THEN** it writes `val x = 1\n` to standard output and exits with status 0

### Requirement: Check Mode
`prism fmt --check <path>...` MUST write no file. It MUST print the path of each file whose formatting would change it, one per line, and exit with a non-zero status if there is at least one, and with status 0 otherwise. With `-`, it MUST write nothing to standard output and exit non-zero if the input is not formatted.

#### Scenario: Check mode with an unformatted file
- **WHEN** running `prism fmt --check src` where `src/a.prism` is unformatted and `src/b.prism` is formatted
- **THEN** it prints the path of `a.prism` only, both files are unchanged, and it exits with a non-zero status

#### Scenario: Check mode with formatted files
- **WHEN** running `prism fmt --check src` where every file under `src` is formatted
- **THEN** it prints nothing and exits with status 0

### Requirement: Files With Syntax Errors Are Not Formatted
A file that does not parse MUST NOT be formatted or rewritten. `prism fmt` MUST report its syntax error with the same diagnostic as `prism check` (`E2001` or `E2002`), continue with the remaining files, and exit with a non-zero status. In check mode the file is reported the same way and is not listed as a file that would change.

#### Scenario: Syntax error refused
- **WHEN** running `prism fmt src` where `src/bad.prism` contains `fun f( {` and `src/good.prism` is unformatted
- **THEN** it reports `error[E2001]` at `bad.prism`, `bad.prism` is byte-for-byte unchanged, `good.prism` is formatted, and it exits with a non-zero status

#### Scenario: Syntax error on standard input
- **WHEN** running `prism fmt -` with `val = 1` on standard input
- **THEN** it reports `error[E2001]`, writes nothing to standard output, and exits with a non-zero status

### Requirement: Formatting Preserves Meaning
The formatted source MUST parse to the same syntax tree as the input, ignoring source positions and the order of imports ("Imports Are Sorted"), and MUST contain the same comments, with the same text and in the same order. The formatter MUST verify both on every run by parsing its own output; on any difference it MUST leave the file untouched, report an internal error (a formatter bug, which carries no catalog code), and exit with a non-zero status.

#### Scenario: Every fixture and example keeps its meaning
- **WHEN** formatting every `.prism` file that parses under `crates/prism-cli/tests/fixtures/`, `examples/`, `library/` and `docs/design/studies/`, as written and with its layout changed (a line break at every place where a written one is kept and around every list item, a trailing comma on every list, comments at those places, before every token and at the end of every line, long names, and seeded mixes of these)
- **THEN** each output parses to the input's syntax tree, ignoring positions and the order of imports, and holds the input's comments in order and its tokens, apart from the commas, semicolons and parentheses the layout rules add or remove

#### Scenario: Line breaks are only added where they keep the parse
- **WHEN** formatting a statement whose expression is too long for one line, inside a block where a line break ends an expression
- **THEN** the formatter breaks only inside parentheses or brackets, after a binary operator, `=` or `->`, or before `.`, `?.` or `?:`, so the statement parses as before

### Requirement: Formatting Is Idempotent
Formatting the output of the formatter MUST return it unchanged.

#### Scenario: Formatting formatted code
- **WHEN** formatting the formatted form of every file and layout variant of "Every fixture and example keeps its meaning"
- **THEN** the result is identical to its input

### Requirement: Indentation and Line Width
The formatter MUST indent with four spaces per level, never with tabs, and MUST keep lines within 100 characters (Unicode scalar values, so a wide character counts as one) wherever the rules of this spec provide a break; a line they cannot break MAY exceed it, such as a long string literal or name, or a chain of field accesses. A continuation line MUST be one level deeper than the line it continues, except after an operator of a run and in a condition, which their own requirements indent.

#### Scenario: Short call stays on one line
- **WHEN** formatting `foo(\n  a,\n  b\n)` as a statement
- **THEN** the result is `foo(a, b)`

### Requirement: Breaking Lists
A parameter, argument, struct shorthand field, enum payload, pattern, destructuring or index list written without a trailing comma MUST be joined on one line when it fits, whatever line breaks it was written with. One that does not fit MUST be broken with one item per line, indented one level, each followed by a comma, with the closing delimiter on its own line. Type-parameter lists, type-argument lists and types are never broken.

#### Scenario: Long parameter list breaks one per line
- **WHEN** formatting `fun f(alpha: Int, beta: String, gamma: Double, delta: Bool, epsilon: Char, zeta: Int, eta: Int): Int = 0`
- **THEN** each parameter is on its own line indented by four spaces and followed by a comma, and the line `): Int = 0` closes the list

#### Scenario: A list without a trailing comma is joined
- **WHEN** formatting `Row(\n    modifier = modifier,\n    spacing = 8\n) {\n    Text("a")\n}` inside a function
- **THEN** the result is `Row(modifier = modifier, spacing = 8) {\n    Text("a")\n}`

### Requirement: Breaking Chains and Operators
A chain of two or more calls that does not fit MUST break before each `.` or `?.` that starts a call, indented one level, keeping its receiver on the first line. A binary expression that does not fit MUST break after its operator, except `?:`, which starts the continuation line. The continuation lines of a chain are indented one level, and those of a binary expression as "Operator Runs Are Indented From Their First Line" says.

#### Scenario: Long call chain breaks before each call
- **WHEN** formatting `val result = items.filter { x -> x > threshold }.map { x -> x * factor }.fold(0) { a, b -> a + b }` inside a function
- **THEN** `val result = items` is the first line and each of `.filter`, `.map` and `.fold` starts its own continuation line, indented one level deeper than the statement

#### Scenario: Long binary expression breaks after the operator
- **WHEN** formatting a `val` whose initializer is a sum `a + b + c` of names too long for one line, even after moving it below the `=`
- **THEN** each line of the sum but the last ends with `+`, and the continuation lines are indented two levels deeper than the first operand

#### Scenario: Elvis continuation starts the line
- **WHEN** formatting a `?:` expression too long for one line
- **THEN** the continuation line starts with `?:`

### Requirement: Breaking After Equals and Arrows
The right side of `=` (in a declaration, an assignment or an expression body) and the body after a `when` branch's `->` that does not fit MUST move to the next line, indented one level, unless it is a call, a closure, a block, a `when` or an `if` with a braced branch, which stays on the line and breaks inside itself.

#### Scenario: Long initializer moves below the equals sign
- **WHEN** formatting a `val` whose initializer is a field chain that does not fit after `=` but fits on the next line
- **THEN** the line ends with `=` and the initializer is on the next line, indented one level

#### Scenario: Call initializer breaks inside its arguments
- **WHEN** formatting a `val` whose initializer is a call with arguments that do not fit on the line
- **THEN** the call starts after `= ` and its arguments are broken one per line

### Requirement: Trailing Commas Keep Lists Broken
A list of "Breaking Lists" written with a comma after its last item MUST be printed one item per line, indented one level, each item followed by a comma, with the closing delimiter on its own line, whether or not it would fit on one line and however it was written. The formatter MUST NOT remove a trailing comma, and MUST add one only where it breaks a list.

#### Scenario: A trailing comma keeps a list one item per line
- **WHEN** formatting `Counter(\n    count = count,\n    onIncrement = { count += 1 },\n    onReset = { count = 0 },\n)` inside a function and `fun Counter(\n    count: Int,\n    onReset: () -> Unit,\n) {}`
- **THEN** each result is identical to its input, although each list would fit on one line

#### Scenario: A trailing comma breaks a list written on one line
- **WHEN** formatting `fun f(a: Int, b: Int,) {}` and, inside a function, `val p = Point(1, 2,)`
- **THEN** the results are `fun f(\n    a: Int,\n    b: Int,\n) {}` and `val p = Point(\n    1,\n    2,\n)`

#### Scenario: A trailing comma inside parentheses keeps its list broken
- **WHEN** formatting `val x = (point(1, 2,))` and `val i = (grid[1, 2,])` inside a function
- **THEN** the results are `val x = (point(\n    1,\n    2,\n))` and `val i = (grid[\n    1,\n    2,\n])`: the list of a call or an index written in parentheses is read up to its own closing delimiter

### Requirement: Lists Holding an Item Over Lines
A list without a trailing comma that holds an item printed over several lines (a closure or block over lines, a list broken by its trailing comma, a kept line break) MUST stay on the line of its opening delimiter when its first item was written on that line and the text up to the first line break fits; "Subjects and Lists Close Where Written" places its closing delimiter. Otherwise, or when one of its own comments ends a line, it MUST be broken one item per line, with a trailing comma.

#### Scenario: An argument over lines stays on the line of the parenthesis
- **WHEN** formatting `Text(buildString {\n    append("a")\n    append("b")\n})` and `launch(context, block = {\n    work()\n    done()\n})` inside a function
- **THEN** each result is identical to its input

#### Scenario: A list written one per line around an item over lines gains its trailing comma
- **WHEN** formatting `Scaffold(\n    topBar = {\n        TopBar()\n        Divider()\n    },\n    floating = true\n)` inside a function
- **THEN** the result is the input with a comma after `floating = true`: the first item was not written on the line of the `(`, so the list stays one item per line

#### Scenario: A comment moved to the end of the last line of a list breaks the list
- **WHEN** formatting a `when` branch whose pattern is `Event.Pointer(Position(\n    horizontal = val horizontal,\n), Button.Primary, val /* held */ modifiers\n) -> 1`, the comment written inside the last sub-pattern and the `)` on a line of its own
- **THEN** the pattern is printed one sub-pattern per line, the last being `val modifiers, /* held */`, and formatting the result again changes nothing: the comment is printed after the item it was written in, where it ends a line because the `)` is on the next one, so it breaks the list as a comment written there does

### Requirement: Closing Parentheses on Their Own Line
The `)` of the condition of an `if`, a `while` or a `do`/`while` MUST go on a line of its own, at the indentation of its statement, when the condition is printed over several lines that count, whether the author or the width broke it. The lines of such a condition after its first MUST be indented from one level deeper than the keyword: a run of operators that is the condition continues at that level, and a chain, an argument list or a closure in the condition is indented from it.

#### Scenario: A condition that does not fit closes on its own line
- **WHEN** formatting, inside a function, an `if` and a `while` followed by a block, whose conditions are runs of `&&` and `||` too long for one line, and an `if` whose condition is one call too long for one line
- **THEN** each run breaks after an operator, its continuation indented one level, and `) {` is on a line of its own at the indentation of the `if` or the `while`; the call breaks its argument list, its arguments two levels deeper than the `if` and its own `)` one level deeper, and `) {` is on a line of its own too

#### Scenario: A closing parenthesis on its own line is kept
- **WHEN** formatting, inside a function, `if (state == State.Loaded &&\n    count > 0\n) {\n    show(label)\n}`, the same `if` written with `count > 0) {` on one line, `Column(modifier = Modifier\n    .weight(1.0)\n    .padding(bottom = extraPadding)\n) {\n    Text(label)\n}`, and `if (\n    state == State.Loaded\n) {\n    show(label)\n}`
- **THEN** the first and the third results are identical to their inputs, the second is the first, and the fourth is `if (state == State.Loaded) {\n    show(label)\n}`: the `)` of a condition over lines is on its own line wherever it was written, and a break before the `)` is kept only around an item over lines

#### Scenario: A condition over lines closes on its own line
- **WHEN** formatting, inside a function, `if (a &&\nb) {\n    println()\n}`, `while (a &&\nb)\n    println()`, `do {\n    println()\n} while (a &&\nb)`, `if (items\n.isEmpty()) {\n    println()\n}`, `if (compute(\nfirst,\n) > 0) {\n    println()\n}`, `if (name\n?: fallback) {\n    println()\n}` and `val x = if (a &&\nb) first else second`
- **THEN** the results are `if (a &&\n    b\n) {\n    println()\n}`, `while (a &&\n    b\n)\n    println()`, `do {\n    println()\n} while (a &&\n    b\n)`, `if (items\n        .isEmpty()\n) {\n    println()\n}`, `if (compute(\n        first,\n    ) > 0\n) {\n    println()\n}`, `if (name\n        ?: fallback\n) {\n    println()\n}` and `val x = if (a &&\n    b\n) first else second`, as Android Studio's formatter prints each

### Requirement: Lines of Closures Do Not Count in a Condition
The lines of a closure do not count as lines of a condition for "Closing Parentheses on Their Own Line", and neither do the lines after a closure that a space or a line break follows, up to the next closure: Android Studio's formatter, which closes a condition over lines so, counts neither. Where no line counts, the `)` MUST stay after the condition, or on a line of its own when the author wrote it there and the condition holds lines.

#### Scenario: The lines of a closure do not move the parenthesis of a condition
- **WHEN** formatting, inside a function, `if (items.any {\n    it > 0\n}) {\n    println()\n}`, `if (a &&\nitems.any {\n    it > 0\n}) {\n    println()\n}`, `if (items.any { it > 0 } &&\nb) {\n    println()\n}` and `if (items.any { it > 0 }.not() &&\nb) {\n    println()\n}`
- **THEN** the results are `if (items.any {\n        it > 0\n    }) {\n    println()\n}`, `if (a &&\n    items.any {\n        it > 0\n    }\n) {\n    println()\n}`, `if (items.any { it > 0 } &&\n    b) {\n    println()\n}` and `if (items.any { it > 0 }.not() &&\n    b\n) {\n    println()\n}`: the line break after the `&&` of the third follows a closure and a space, so it does not count, and that of the fourth follows `.not()`, so it does

### Requirement: Subjects and Lists Close Where Written
The `)` of a `when` subject that is a run of operators and does not fit MUST go on a line of its own. Around a subject printed over several lines, and around a list that stays on the line of its opening delimiter, a closing delimiter MUST stay where it was written: after the last line, or on a line of its own. A comment before the `)` of a condition or of a subject MUST stay before it.

#### Scenario: The parenthesis of a when subject stays where written
- **WHEN** formatting, inside a function, a `when` whose subject is `first +\n        second` closed by `) {` on the line of `second`, the same closed by `) {` on a line of its own, and a `when` whose subject is `items\n    .size` in both forms
- **THEN** each result is identical to its input

#### Scenario: A comment before the parenthesis of a condition stays before it
- **WHEN** formatting `if (flag // checked first\n) start()` and `while (flag /* still */) step()` inside a function
- **THEN** each result is identical to its input

### Requirement: Written Line Breaks Are Kept
A line break the author wrote MUST be kept at each of these places: before a `.` or `?.` of a chain; after a binary operator, or before `?:`; after `=` and after a `when` branch's `->`; before the body of an unbraced branch or loop; before an `else` after an unbraced branch; before a property's `get`. What follows a kept break is indented one level deeper than the line it continues, except an `else`, and an operand after an operator of a run ("Operator Runs Are Indented From Their First Line").

#### Scenario: Breaks before some calls of a chain are kept
- **WHEN** formatting `val counts = messages.groupingBy { it.author }.eachCount()\n    .toList()\n    .sortedByDescending { it.second }` and `val modifier = Modifier\n    .widthIn(max = 280.dp)\n    .padding(horizontal = 12.dp, vertical = 8.dp)` inside a function
- **THEN** each result is identical to its input: the written breaks are kept, although each chain would fit on one line, and no break is added before `.groupingBy` or `.eachCount`

#### Scenario: A break after an operator is kept
- **WHEN** formatting `val ok = name.isNotBlank() &&\n        email.contains("@") && age > 0`, `val value = text.toDoubleOrNull()\n    ?: fail("Invalid number")` and `val both = first\n    && second` inside a function
- **THEN** the first two results are identical to their inputs, and the third is `val both = first &&\n        second`: the break is kept and the operator ends the line

#### Scenario: A break after an equals sign or an arrow is kept
- **WHEN** formatting `fun findPost(id: Int): Post? =\n    posts.firstOrNull { it.id == id }`, and inside a function `val title =\n    post?.title ?: "Post"`, `Text(\n    text =\n        post.title,\n)` and a `when` with the branch `0 ->\n    "zero"`
- **THEN** each result is identical to its input, although each would fit on one line

#### Scenario: A break before an else is kept
- **WHEN** formatting, inside a function, `val label = if (count == 0) "none"\nelse "some"`, `if (ready)\n    start()\nelse\n    wait()` and `while (index < size)\n    index += 1`
- **THEN** each result is identical to its input, the `else` at the indentation of the line its `if` starts

#### Scenario: A break before an annotated value is kept
- **WHEN** formatting `val content =\n    @Composable { Item() }`, `if (ready)\n    @Suppress("unused") start()` and `val joined = @Composable\n    { Item() }` inside a function
- **THEN** the first two results are identical to their inputs, the break being the one before the value's first annotation, and the third is `val joined = @Composable { Item() }`: the annotation stays on the line of what it annotates

### Requirement: Written Line Breaks Are Kept Nowhere Else
A line break the author wrote MUST be kept at no place inside an expression or a declaration's header other than those of "Written Line Breaks Are Kept".

#### Scenario: A break where no rule keeps one is joined
- **WHEN** formatting `val total\n    = items.\n    size` and `x[\n    0\n] = 1` inside a function
- **THEN** the results are `val total = items.size` and `x[0] = 1`

### Requirement: What Counts as a Written Break
The author wrote a break at a place of "Written Line Breaks Are Kept" when a newline lies between the two tokens around it, whether or not comments lie between them too. A break written on the other side of an operator MUST be kept at the operator's place: after a binary operator and before `?:`. The formatter MUST NOT read the columns or the spaces of the input: of its layout, only line breaks and trailing commas matter, where this spec says so.

#### Scenario: A comment at a kept break stays beside it
- **WHEN** formatting `val total = first + // the base\n        second` and `val name = user\n    // the display name\n    .profile\n    .name` inside a function
- **THEN** each result is identical to its input

### Requirement: Operator Runs Are Indented From Their First Line
Binary operators written with no parentheses between them are one run, whatever their precedences. A line of a run that follows one of its operators MUST be indented two levels deeper than the line the run starts on, as Android Studio's formatter indents it, whichever operand of the run it continues and however the run came to be over lines; a line that starts with a `?:` of the run likewise. Two kinds of run are indented otherwise ("Condition Runs and Elvis Runs Are Indented Otherwise").

#### Scenario: An operator run continues two levels deeper
- **WHEN** formatting, inside a function, `val ok = a &&\nb`, `total += first +\nsecond`, `if (a) return first +\nsecond`, `check(\nvalue = a &&\nb,\n)`, `val text = "one" +\n"two" +\n"three"` and `val below =\nfirst +\nsecond`, each continuation line written without indentation
- **THEN** the results are `val ok = a &&\n        b`, `total += first +\n        second`, `if (a) return first +\n        second`, `check(\n    value = a &&\n            b,\n)`, `val text = "one" +\n        "two" +\n        "three"` and `val below =\n    first +\n            second`: eight columns from the line the run starts on, in an initializer, an assignment, a `return`, an argument and a concatenation

#### Scenario: Operators of several precedences are one run
- **WHEN** formatting `val q = a &&\nb || c &&\na`, `val deeper = first +\nsecond *\nthird +\nfirst`, `val e3 = first == second\n?: third` and `val nested2 = (first +\nsecond) * third` inside a function
- **THEN** the results are `val q = a &&\n        b || c &&\n        a`, `val deeper = first +\n        second *\n        third +\n        first`, `val e3 = first == second\n        ?: third` and `val nested2 = (first +\n        second) * third`: no line is indented further for the operator it follows, a `?:` under another operator is indented as that operator's lines are, and a run in parentheses is a run of its own

### Requirement: Condition Runs and Elvis Runs Are Indented Otherwise
A run that is a condition ("Closing Parentheses on Their Own Line") MUST continue at the indentation of the condition, one level deeper than its keyword, unless the outermost operator of the run is `?:`. In a run whose outermost operator is `?:`, a line that starts with `?:` is one level deeper than the line the run starts on, and a line after another operator of the run is not indented further: it is at the indentation of the `?:` line it follows, or of the line the run starts on.

#### Scenario: An elvis run continues one level deeper
- **WHEN** formatting `val value3 = name\n?: name\n?: "none"`, `val e2 = name\n?: first +\nsecond` and `val e1 = name ?: first +\nsecond` inside a function
- **THEN** the results are `val value3 = name\n    ?: name\n    ?: "none"`, `val e2 = name\n    ?: first +\n    second` and `val e1 = name ?: first +\nsecond`, `second` at the indentation of its `val`: a line after an operator under `?:` is not indented for that operator, which is how Android Studio's formatter prints it

### Requirement: Operands of a Run Open From Its First Line
What an operand of a run of operators opens on a line it does not start (an argument list, a closure) MUST be continued and closed from the indentation of the line the run starts on.

#### Scenario: What an operand opens on its line is laid out from the first line of the run
- **WHEN** formatting `val c3 = first +\nsecond + compute(\nthird,\n)`, `val c2 = first +\ncompute(\nsecond,\n)` and `val h2 = items\n.map { it }\n.size +\nfirst` inside a function
- **THEN** the results are `val c3 = first +\n        second + compute(\n    third,\n)`, `val c2 = first +\n        compute(\n            second,\n        )` and `val h2 = items\n    .map { it }\n    .size +\n        first`: the argument list of an operand that does not start its line is indented from the line of the `val`, and one that starts its line from that line

### Requirement: Rows Between Written Breaks
The kept breaks of a chain, or of a run of operators of one precedence, divide it into rows. Each row MUST be laid out on its own by "Breaking Chains and Operators": a row that fits stays on one line, and a row that does not is broken at each of its own places, the other rows staying as written. Every line of a chain after the first is indented one level deeper than the first, and every line of a run of operators as "Operator Runs Are Indented From Their First Line" says.

#### Scenario: A row that does not fit breaks alone
- **WHEN** formatting, inside a function, a `val` whose initializer is a chain written on two lines, the first holding three calls and not fitting in 100 columns and the second being `.toList()`
- **THEN** the first row is broken before each of its three calls, the receiver staying after `= `, and `.toList()` stays on its own line, all at one indentation

### Requirement: A Line That Fits Is Not Broken
The formatter MUST NOT break a line that fits, except between the items of "One Item Per Line" and of a block. Where a chain, a run of operators, the right side of `=` or `->`, or an unbraced branch or loop body holds something printed over several lines (a closure or block over lines, a list broken by its trailing comma, a kept break), whether it fits MUST be decided by its text up to its first line break.

#### Scenario: A chain around closures over lines stays joined
- **WHEN** formatting `val names = items.filter {\n    it.isActive\n}.map {\n    it.name\n}` and `val messages = flow {\n    emit(next())\n}.flowOn(background)` inside a function
- **THEN** each result is identical to its input

#### Scenario: An initializer holding lines stays on the line of its equals sign
- **WHEN** formatting `val area = width * scale(\n    factor,\n)` and `val label = if (done) strike {\n    title\n} else title` inside a function
- **THEN** each result is identical to its input

### Requirement: Unbraced Branches and Loop Bodies
An `if` with unbraced branches written on one line MUST stay on one line when it fits. One that does not fit MUST have each unbraced body on its own line, indented one level, and its `else` on its own line. An unbraced loop body MUST follow its header on the line when it fits, and otherwise go on the next line, indented one level.

#### Scenario: A long unbraced if breaks at each branch
- **WHEN** formatting, inside a function, `if (condition) first(...) else second(...)` as a statement too long for one line, and `if (count == 0) "No clicks yet" else "You clicked $count times"` as a named argument that fits
- **THEN** the first becomes four lines, `if (condition)`, the first call indented one level, `else`, and the second call indented one level, and the second stays on one line

### Requirement: One Item Per Line
The formatter MUST print one top-level declaration, struct field, enum variant, statement or `when` branch per line, dropping the `;` and `,` separators between them, except in a struct or enum body kept on one line. A `when` MUST have one branch per line.

#### Scenario: Statements and separators
- **WHEN** formatting `fun f() { val a = 1; var b = a ;b += 2; }`
- **THEN** the result is `fun f() {\n    val a = 1\n    var b = a\n    b += 2\n}\n`

#### Scenario: When branches one per line
- **WHEN** formatting `val s = when (n) { 0 -> "zero"; in 1..9 -> "small", else -> { "large" } }` inside a function
- **THEN** each branch is on its own line indented one level, the separators are dropped, and the `else` branch keeps its braced block, broken over lines

### Requirement: Blocks and Closures
Blocks (function bodies, braced branches, loop bodies and statement-position scopes) MUST be broken over lines, an empty block being `{}`. A closure whose body is a single statement or expression, written on one line, MUST stay on one line when it fits (`{ x -> x + 1 }`); any other closure is broken, its parameters staying after the `{`. An empty argument list before a trailing lambda MUST be dropped, unless a comment lies between its `(` and the lambda ("Comments Before Closing Parentheses").

#### Scenario: Closures and trailing lambdas
- **WHEN** formatting `val f = { x -> x+1 }`, `run() { compute() }` and `items.forEach { x -> total += x; count += 1 }` inside a function
- **THEN** the results are `val f = { x -> x + 1 }`, `run { compute() }` and `items.forEach { x ->` followed by the two statements on their own lines and `}`

#### Scenario: Closure written over lines stays broken
- **WHEN** formatting `Column(padding = 16) {\n    Text("Hello")\n}` and `button(onClick = { count += 1 })` inside a function
- **THEN** the first keeps its closure broken over three lines and the second stays on one line

#### Scenario: Loops, references and write-through
- **WHEN** formatting `for(i in 0..<n){*r+=i}`, `do{n-=1}while(n>0)` and `val r=&mut x` inside a function
- **THEN** the results are `for (i in 0..<n) {\n    *r += i\n}`, `do {\n    n -= 1\n} while (n > 0)` and `val r = &mut x`

### Requirement: Struct and Enum Bodies
A struct or enum body written on one line, without comments, MUST stay on one line when it fits, with `, ` between its members (`enum Color { Red, Green, Blue }`); otherwise each member is on its own line.

#### Scenario: One-line enum kept
- **WHEN** formatting `enum Color{Red;Green,Blue}` and `enum Shape {\nCircle(Double), Square(Double)}`
- **THEN** the results are `enum Color { Red, Green, Blue }` and `enum Shape {\n    Circle(Double)\n    Square(Double)\n}`

### Requirement: Field Visibility Modifiers Are Printed
The formatter MUST print a field's visibility modifier as written, an explicit `public` included, before `val` or `var`, in block and shorthand structs, with one space after it.

#### Scenario: Field modifiers formatted
- **WHEN** formatting `struct Account{private  var balance:Int,public val owner:String}` and `struct Session( private val id:Int )`
- **THEN** the results are `struct Account { private var balance: Int, public val owner: String }` and `struct Session(private val id: Int)`

### Requirement: Spacing
Spacing MUST follow the Kotlin conventions: one space around binary operators, `=`, `->` and compound assignment operators; none after a prefix operator except `&mut `; one space after each comma and none before; `name: Type` for parameters, fields, bindings and return types; `<T : Copy>` for bounds and `struct Point : Copy` for markers; one space before a `{` that follows a header or a call. Modifiers MUST be in grammar order: visibility, `compose`, then `mut` or `consuming`.

#### Scenario: Declarations with generics, receivers and markers
- **WHEN** formatting `public mut fun<T:Copy>Box<T>.set(value:T):Unit{this.value=value}` and `struct Box<T>:Copy{var value:T}`
- **THEN** the results are `public mut fun <T : Copy> Box<T>.set(value: T): Unit {\n    this.value = value\n}` and `struct Box<T> : Copy { var value: T }`, the struct body staying on the one line it was written on

#### Scenario: Types keep their meaning
- **WHEN** formatting the parameter types `(() -> Unit)?`, `(&Int)?`, `&Int?`, `compose () -> Unit` and `(Int,String)->Bool`
- **THEN** they are printed `(() -> Unit)?`, `(&Int)?`, `&Int?`, `compose () -> Unit` and `(Int, String) -> Bool`, keeping the parentheses that their meaning needs

### Requirement: Blank Lines Between Items
Where the input has one or more blank lines between two declarations, members, statements or `when` branches, or between a comment and what surrounds it, the formatter MUST keep exactly one. It MUST remove every other blank line: none after an opening brace, before a closing brace, or at the start of the file. Two consecutive top-level declarations MUST be separated by one blank line, unless both are top-level `val`s.

#### Scenario: Blank lines collapsed
- **WHEN** formatting `fun f() {\n\n    val a = 1\n\n\n\n    val b = 2\n\n}`
- **THEN** the result is `fun f() {\n    val a = 1\n\n    val b = 2\n}\n`

#### Scenario: Declarations separated
- **WHEN** formatting `val a = 1\nval b = 2\nfun f() {}\nstruct S {}`
- **THEN** the result is `val a = 1\nval b = 2\n\nfun f() {}\n\nstruct S {}\n`

### Requirement: File Structure
The formatter MUST put exactly one blank line after the package declaration and after the last import when something follows them, and print import paths with `/` between segments. The output MUST end with exactly one newline, and an input without declarations or comments MUST format to the empty file. Every line MUST end with `\n`: `\r\n` line endings, in code and in comments, are normalized. A leading byte order mark is dropped, as `rustfmt` does, so the output never starts with one.

#### Scenario: Package and imports separated
- **WHEN** formatting `package app\nimport /core/fmt\nimport util\nfun main() {}`
- **THEN** the result is `package app\n\nimport /core/fmt\nimport util\n\nfun main() {}\n`

#### Scenario: Line endings normalized
- **WHEN** running `prism fmt main.prism` on a file containing `val x = 1 // one\r\nval y = 2\r\n`, laid out canonically apart from its line endings
- **THEN** the file then contains `val x = 1 // one\nval y = 2\n` and the command prints `main.prism`

#### Scenario: Leading byte order mark dropped
- **WHEN** running `prism fmt main.prism` on a file that starts with a byte order mark (U+FEFF) followed by `val x = 1\n`
- **THEN** the file then contains `val x = 1\n` without the mark and the command prints `main.prism`

### Requirement: Comment Placement
The formatter MUST keep every line and block comment. A comment on its own line MUST stay on its own line, before the item (declaration, member, statement, branch, argument or parameter) that follows it, at that item's indentation. A comment after an item on the item's last line MUST stay at the end of that line, after one space. A comment before a closing brace or parenthesis MUST stay on its own line before it.

#### Scenario: Leading, trailing and dangling comments
- **WHEN** formatting `fun f() {\n// first\nval a = 1   // one\n    /* two */ val b = 2\n  // last\n}`
- **THEN** the result is `fun f() {\n    // first\n    val a = 1 // one\n    /* two */ val b = 2\n    // last\n}\n`

#### Scenario: Comment before an opening brace
- **WHEN** formatting `fun f(): Int // result\n{\n    return 1\n}` and, inside a function, `if (a) {\n    b()\n} // otherwise\nelse {\n    c()\n}`
- **THEN** each `{` stays on its header's line after one space, and the comment moves to its own line at the start of the block: `fun f(): Int {\n    // result\n    return 1\n}` and `} else {\n        // otherwise\n        c()\n    }`

#### Scenario: Line comment inside an expression or type
- **WHEN** formatting `val w: // width\nInt = 3` and `x[// first\n1] = 2` inside a function
- **THEN** each comment stays at the end of its line after one space (`val w: // width`, `x[ // first`), and the code after it continues on the next line, indented one level deeper than the line the comment ends

#### Scenario: Comments inside lists and expressions
- **WHEN** formatting a call whose arguments are on separate lines, each followed by a line comment, and an expression with a block comment between an operator and its operand
- **THEN** each line comment stays at the end of its argument's line, which keeps the argument list broken one per line, and the block comment stays between the operator and the operand

### Requirement: Comment Text
Comment text MUST be kept verbatim, except that trailing whitespace is removed from line comments. A line comment always ends its output line, and a block comment followed by more code on its line stays on that line.

#### Scenario: Comment text kept
- **WHEN** formatting `val a = 1 /* x  y */ // note   ` followed by a newline
- **THEN** the result is `val a = 1 /* x  y */ // note\n`

### Requirement: Comments at Written Breaks
A comment that starts or ends a line and is printed at a place of "Written Line Breaks Are Kept" MUST break the line there as a written break does, wherever it was written, so that formatting the output again changes nothing. Where an operator ends a row, a comment written on the line of its operand or of the operator MUST stay at the end of that line, after the operator. A comment after the `.` of a member MUST be printed before the `.`.

#### Scenario: A comment printed at a kept place breaks the line there
- **WHEN** formatting `fun total(items: List<Item>): Int // the sum\n    = items.sumOf { it.price }` and, inside a function, `val size = items. // after the dot\n    size` and `limit. // the field\n    value = 1`
- **THEN** the results are `fun total(items: List<Item>): Int =\n    // the sum\n    items.sumOf { it.price }`, `val size = items // after the dot\n    .size` and `limit // the field\n    .value = 1`, and formatting each result again changes nothing

#### Scenario: Comments around an operator stay on its row
- **WHEN** formatting `val both = first // one\n    && second // two` and `val sum = width + // base\n        // the margin\n        margin` inside a function
- **THEN** the first becomes `val both = first && // one\n        second // two`, the operator before the comment that ends its row, and the second is identical to its input

### Requirement: Comments Before Closing Parentheses
A comment before the `)` of a parenthesized expression, or between the empty parentheses of a call with a trailing lambda, MUST stay before that `)`, the empty parentheses kept. A comment before the type of an `escaping` parameter MUST stay before `escaping`. A comment that starts a line before the `{` of a block MUST move into the block, as one that ends a line does. Printed elsewhere, each would end a line where the grammar ends the expression, the call or the type.

#### Scenario: A comment before a closing parenthesis stays before it
- **WHEN** formatting `fun f(a: Int, b: Int, c: Int): Int = (a + b // the base\n) * c` and, inside a function, `run( // why\n) { compute() }`
- **THEN** the results are `fun f(a: Int, b: Int, c: Int): Int = (a + b // the base\n    ) * c` and `run(\n    // why\n) { compute() }`, each parsing as its input does

#### Scenario: A comment before an escaping parameter stays before escaping
- **WHEN** formatting `fun g(h: /* kept */ escaping () -> Int): Int = h()`
- **THEN** the result is identical to its input

#### Scenario: A comment on its own line before an opening brace moves into the block
- **WHEN** formatting a `when` branch written `Box.Of(var n)\n    /* counted */ ->\n    /* once */ {\n        n += 1\n        n\n    }`
- **THEN** the result is `Box.Of(var n) -> {\n    /* counted */ /* once */ n += 1\n    n\n}`: the `{` stays on the line of its `->`

### Requirement: Comments the Layout Moves
A comment inside an item of a block, of a struct or enum body or of the top level that the item's own layout does not place MUST be printed after the item on its last line when it was written after code on its line, and otherwise before the next item, as a comment on its own line is. What follows a line that holds only comments MUST start at its own indentation, not one level deeper as after a comment that ends a line of code.

#### Scenario: A leftover comment on its own line goes before the next item
- **WHEN** formatting `struct Account(val identifier: Int, var owner: String)\n// why it is copied\n: Copy\nenum Event { Click, Key }`
- **THEN** the result is `struct Account(val identifier: Int, var owner: String) : Copy\n\n// why it is copied\nenum Event { Click, Key }\n`

#### Scenario: Code after a line of comments keeps its indentation
- **WHEN** formatting, inside a function, `val p = Pair(\n    first, // one\n    /* two */ // three\n    second,\n)`
- **THEN** the result is identical to its input: `second` is not indented deeper than `first`

### Requirement: Written Forms Are Preserved
Where the syntax tree does not record how something was written, the formatter MUST keep the written form: the spelling of every literal (`0xFF`, `0b1010`, `1_000`, `1e3`, `'\n'`, `"\u{1F680}"`), parentheses around an expression (nested pairs collapse to one), an explicit `private`, the shorthand or block form of a struct, whether a shorthand field wrote `val`, and whether each branch or loop body is braced. A block-bodied function's `: Unit` is likewise kept or left out as written.

#### Scenario: Literals and parentheses kept
- **WHEN** formatting `val mask = (0xFF_FF)` and `val n = ((a + b)) * c`
- **THEN** the results are `val mask = (0xFF_FF)` and `val n = (a + b) * c`

#### Scenario: Struct forms and private kept
- **WHEN** formatting `private struct Id(id:Int)` and `struct P{\nval x:Int}`
- **THEN** the results are `private struct Id(id: Int)`, keeping `private`, the shorthand form and the field without `val`, and `struct P {\n    val x: Int\n}`, keeping the block form

#### Scenario: A written Unit return type kept
- **WHEN** formatting `public fun a():Unit{ }` and `public fun b(){ }`
- **THEN** the results are `public fun a(): Unit {}` and `public fun b() {}`: the formatter neither removes a written `: Unit` nor adds one

### Requirement: Patterns and Destructuring Are Printed
The formatter MUST print patterns as written, in the spacing of calls: constructor patterns like calls (`Shape.Rect(val w, _)`, `Point(y = 0)`), bindings as `val name` or `var name`, one space around `if` before a guard and around `as` in a destructuring entry, and destructuring declarations as `val (a, b as c) = value`. Pattern lists break like argument lists.

#### Scenario: Patterns, guards and destructuring
- **WHEN** formatting `fun f(s:Shape,u:User):Int{val(name as n,email)=u;return when(s){Shape.Rect(val w,_)if w>1->1;Point(y=0),_->2}}`
- **THEN** the result is `fun f(s: Shape, u: User): Int {\n    val (name as n, email) = u\n    return when (s) {\n        Shape.Rect(val w, _) if w > 1 -> 1\n        Point(y = 0), _ -> 2\n    }\n}\n`

#### Scenario: A sub-pattern written over two lines is joined
- **WHEN** formatting a `when` whose branches are `Expr.Add(Expr.Lit`, a line break, `(0), _) -> 1` and `Expr.Add(Expr.Lit`, a line break, `(val n), Expr.Lit`, a line break, `(val m)) -> n + m`
- **THEN** the branches are `Expr.Add(Expr.Lit(0), _) -> 1` and `Expr.Add(Expr.Lit(val n), Expr.Lit(val m)) -> n + m`, and formatting the result again changes nothing: a name and its `(` are one sub-pattern on one line or two (`patterns`, "Constructor Patterns Are Told Apart From Values"), so the file is not refused with an internal error

### Requirement: Templates Are Printed as Written
The formatter MUST print the text runs and name parts of a string template exactly as written, escapes and unicode sequences included, and MUST keep each part's written form (`$x` or `${x}`). Each expression part MUST be printed by the usual rules for its expression, on one line: a template MUST NOT be broken across lines, whatever its width.

#### Scenario: Template text and parts kept
- **WHEN** formatting `val s = "Count: $count, sum ${a+b}, \$5 \u{1F680} ${ name }"`
- **THEN** the result is `val s = "Count: $count, sum ${a + b}, \$5 \u{1F680} ${name}"`

#### Scenario: A long template is not broken
- **WHEN** formatting a `val` whose initializer is a template of 120 characters with the part `${format(first, second, third)}`
- **THEN** the template stays on one line with the part unbroken

### Requirement: Templates That Cannot Be Flat Are Kept Verbatim
A template whose expression parts hold a comment, were written over several lines, or hold an expression that the formatter always breaks (a block, a `when`, a closure with several statements) MUST be printed exactly as written, from its opening to its closing quote, with its comments printed once. Such a template written over several lines MUST stay on the line of the `=`, `return` or assignment operator before it.

#### Scenario: A template part over lines kept as written
- **WHEN** formatting `val s = "a ${when (n) {\n    1 -> "one"\n    else -> "many" // plural\n}} b"`
- **THEN** the template is printed exactly as written, after `val s = ` on its first line, with the comment once, and formatting the result again leaves it unchanged

### Requirement: Escaping Modifiers Are Kept
The formatter MUST print `escaping` before each parameter type that has it, in declarations and in function types, followed by one space, and keep `compose` after it.

#### Scenario: Escaping parameters formatted
- **WHEN** formatting `fun b(o:escaping ()->Unit,f:escaping (()->Unit)?=null){}` and `fun c(content:escaping compose ()->Unit,r:(escaping ()->Unit)->Unit){}`
- **THEN** the results are `fun b(o: escaping () -> Unit, f: escaping (() -> Unit)? = null) {}` and `fun c(content: escaping compose () -> Unit, r: (escaping () -> Unit) -> Unit) {}`

### Requirement: Closure Headers Are Kept as Written
The formatter MUST print a closure's header exactly when it was written, including the empty header `{ -> }`, and MUST NOT add, remove or rename a closure parameter, so a closure using the implicit `it` stays without a header.

#### Scenario: Empty headers and implicit it kept
- **WHEN** formatting `val f: (Int) -> Int = {it+1}`, `run {->1}`, `run {  -> }` and `xs.forEach {it -> println(it)}` inside a function
- **THEN** the results are `val f: (Int) -> Int = { it + 1 }`, `run { -> 1 }`, `run { -> }` and `xs.forEach { it -> println(it) }`

### Requirement: Library Declarations Are Printed
`prism fmt` MUST print `external` and `intrinsic` declarations, and intrinsic extension properties, with their modifiers in the canonical order (visibility, `external` or `intrinsic`, `compose`, receiver mode) and no body, each on its own line, and MUST break their parameter lists as any function's.

#### Scenario: Library declarations formatted
- **WHEN** `prism fmt -` reads `public   intrinsic  mut fun <T> List<T>.add( element :T )` and `public intrinsic val <T> List<T>.size :Int`
- **THEN** it writes `public intrinsic mut fun <T> List<T>.add(element: T)` and `public intrinsic val <T> List<T>.size: Int`, each on its own line

### Requirement: Annotations Are Printed
The formatter MUST print each annotation of a declaration on its own line, in the order written, directly above the declaration and at its indentation, keeping any comment above the first annotation.

#### Scenario: Annotations formatted
- **WHEN** formatting a library module holding `@Keeper public struct C(private val handle: Int)` and `@DrivesComposition   @ExplicitGroupsComposable public fun f(): Unit {}`
- **THEN** the results are `@Keeper\npublic struct C(private val handle: Int)` and `@DrivesComposition\n@ExplicitGroupsComposable\npublic fun f(): Unit {}`

### Requirement: Receivers and Context Parameters Are Printed
The formatter MUST print a function type's receiver as written, with no space around its `.` and one space after `compose`, `mut` and `escaping`, and MUST print a context parameter on its own line directly above the rest of its declaration, as `context(name: Type)`. Comments before a declaration MUST stay above its context line.

#### Scenario: Receiver types and contexts printed
- **WHEN** formatting `fun f(a: ColumnScope . ()->Unit, b: escaping  compose  mut Builder.(Int)->Unit) {}` and `// Weight.` followed by `context( scope : RowScope ) public fun Modifier.weight(w: Double): Modifier = this`
- **THEN** the results are `fun f(a: ColumnScope.() -> Unit, b: escaping compose mut Builder.(Int) -> Unit) {}`, and `// Weight.`, `context(scope: RowScope)` and `public fun Modifier.weight(w: Double): Modifier = this` on three lines

#### Scenario: A reference to a function type with a receiver keeps its parentheses
- **WHEN** formatting `fun g(p: & ( MeasureScope.(Int)->Int ), q: &mut(Builder.()->Unit)) {}`
- **THEN** the result is `fun g(p: &(MeasureScope.(Int) -> Int), q: &mut (Builder.() -> Unit)) {}`, which parses to the same types: without its parentheses, the reference would read as the function type's receiver

### Requirement: Imports Are Sorted
The formatter MUST print a file's import lines sorted by their text after `import`, a root-anchored path (`/a/b`) comparing with its leading `/`, so root-anchored imports come before sibling ones, a group comparing as its directory followed by `/{`, and lines of the same text keeping their order, and the names of a group sorted the same way. When a comment lies between the first import and the end of the last import line, the formatter MUST keep the imports and the names in their written order.

#### Scenario: Imports sorted by path
- **WHEN** formatting `package app\nimport widgets\nimport /prism/core\nimport /app/model\nimport /prism/collections/map\nfun main() {}`
- **THEN** the result is `package app\n\nimport /app/model\nimport /prism/collections/map\nimport /prism/core\nimport widgets\n\nfun main() {}\n`

#### Scenario: Imports with comments among them are kept in order
- **WHEN** formatting `import widgets\n// The core.\nimport /prism/core\nfun main() {}`
- **THEN** the result is `import widgets\n// The core.\nimport /prism/core\n\nfun main() {}\n`

#### Scenario: Groups and their names sorted
- **WHEN** formatting `import {view, model}\nimport /prism/compose/ui/{unit, modifier}\nimport /prism/compose/ui/graphics/color\nimport /prism/compose/ui/dp\nimport /app/theme\nfun main() {}`
- **THEN** the result is `import /app/theme\nimport /prism/compose/ui/dp\nimport /prism/compose/ui/graphics/color\nimport /prism/compose/ui/{modifier, unit}\nimport {model, view}\n\nfun main() {}\n`

#### Scenario: A comment in a group keeps the written order
- **WHEN** formatting `import /b/{d, c /* the c */}\nimport /a/x\nfun main() {}`
- **THEN** the result is `import /b/{d, c /* the c */}\nimport /a/x\n\nfun main() {}\n`

### Requirement: Imports Are One Block
The imports of a file MUST be printed as one block: no blank line between two imports, whatever the input has, unless a comment lies between the first and the last import, which keeps the written blank lines with the written order. The order of "Imports Are Sorted" is the ASCII order of the path text. The formatter MUST keep every import: it resolves no name, so it cannot tell an unused one.

#### Scenario: Blank lines between imports removed
- **WHEN** formatting `import widgets\n\nimport /prism/core\n\n\nimport /app/model\nfun main() {}`
- **THEN** the result is `import /app/model\nimport /prism/core\nimport widgets\n\nfun main() {}\n`

### Requirement: Operator Syntax Is Printed
`prism fmt` MUST print `operator` in the canonical modifier order (visibility, `external` or `intrinsic`, `operator`, `compose`, receiver mode), index lists as `a[i, j]` with one space after each comma, and `in` and `!in` with one space on each side, breaking an index list as an argument list.

#### Scenario: Operator syntax formatted
- **WHEN** `prism fmt -` reads `public  operator mut fun Bag.get( index :Int ):&mut Item = &mut items[index]`, `val c = m[ 1,2 ]` and `val b = x  !in xs`
- **THEN** it writes `public operator mut fun Bag.get(index: Int): &mut Item = &mut items[index]`, `val c = m[1, 2]` and `val b = x !in xs`

### Requirement: Vararg Parameters and Spread Arguments Are Printed
The formatter MUST print `vararg` and one space before a vararg parameter's name, and `*` directly before a spread argument's expression, after `name = ` when the argument is named.

#### Scenario: Vararg and spread formatted
- **WHEN** formatting `fun f( vararg   xs:Int,last:Int=0):Int=g(  *  xs)+h(items= * xs)`
- **THEN** the result is `fun f(vararg xs: Int, last: Int = 0): Int = g(*xs) + h(items = *xs)`

### Requirement: Extension Property Getters Are Printed
The formatter MUST print an extension property's header (`val`, type parameters, receiver, `.`, name, `: ` and type) and then its getter. A getter written on the header's line MUST stay there: an expression getter as ` get() = ` and the expression, when the whole declaration fits the line width, and a block getter as ` get() ` and the block, broken as any function's. An expression getter that does not fit, and a getter written on the next line, MUST start the next line, indented one level.

#### Scenario: Getters formatted
- **WHEN** formatting `public  val   Int.dp :Dp  get( )=Dp( this )` and `val <T> List<T>.someVeryLongPropertyName: Range get() = computeTheRangeOfThisListFromItsElements(this, 0)`
- **THEN** the first becomes `public val Int.dp: Dp get() = Dp(this)`, and the second, which does not fit in 100 columns on one line, becomes `val <T> List<T>.someVeryLongPropertyName: Range` followed by a line `    get() = computeTheRangeOfThisListFromItsElements(this, 0)`

#### Scenario: A getter with a block formatted
- **WHEN** formatting `val Box.area:Int get(){ return w*h }`
- **THEN** the result is `val Box.area: Int get() {`, then `    return w * h` and `}`, each on its own line

#### Scenario: A getter on its own line stays there
- **WHEN** formatting `public  val   Int.dp :Dp\n  get( )=Dp( this )` and `val Form.nameError: String?\n    get() = when {\n        name.isBlank() -> "Enter a name"\n        else -> null\n    }`
- **THEN** the first becomes `public val Int.dp: Dp\n    get() = Dp(this)` and the second is identical to its input, although `get() = when {` would fit on the header's line

### Requirement: Field Defaults Are Printed
`prism fmt` MUST print a field's default after its type, as `= ` followed by the formatted expression, and keep a struct body with defaults on one line when it was written on one line, has no comments and fits.

#### Scenario: Field defaults formatted
- **WHEN** formatting `struct P { val x: Int=0,val y:Int = x+1 }`
- **THEN** the result is `struct P { val x: Int = 0, val y: Int = x + 1 }`, and formatting it again changes nothing

### Requirement: Extension Property Setters Are Printed
The formatter MUST print a writable property as `var` with its header and getter as for a getter-only property, then its setter on the next line, indented one level, as `set(` the parameter `)` followed by ` = ` and an expression or ` ` and a block broken as a function's. A block getter beside a setter MUST be printed on the line after the header, indented one level as the setter is, as Kotlin writes both accessors.

#### Scenario: A setter formatted
- **WHEN** formatting `var Counter.count:Int get()=n set( value ){n=value}`
- **THEN** the result is `var Counter.count: Int get() = n`, then `    set(value) {`, `        n = value` and `    }`, each on its own line, and formatting it again changes nothing

#### Scenario: A block getter beside a setter
- **WHEN** formatting `var Counter.count:Int get(){ return n } set( value ){n=value}`
- **THEN** the result is `var Counter.count: Int`, then `    get() {`, `        return n`, `    }`, `    set(value) {`, `        n = value` and `    }`, each on its own line, and formatting it again changes nothing

### Requirement: Kotlin Layouts Are Fixed Points
Source laid out as Android Studio lays out Kotlin under the official coding conventions, at 100 columns, MUST format to itself where it follows the rules of this spec that Android Studio does not apply by itself: a trailing comma on each list it breaks, the operator at the end of the line where a run breaks, a condition that starts on the line of its `(`, an empty block written `{}`, and a blank line between two top-level declarations that are not both `val`s.

#### Scenario: The layouts of the Kotlin samples are fixed points
- **WHEN** formatting each file of `crates/prism-formatter/tests/kotlin-layouts/`, which write the constructs of `counter.kt`, `todo.kt`, `feed.kt`, `chat.kt`, `settings.kt` and `calc.kt` in today's syntax with the layout of the original
- **THEN** each result is identical to its input

### Requirement: Kotlin Layouts Are Kept Checked
The repository MUST keep "Kotlin Layouts Are Fixed Points" checked on files that write the constructs of the Kotlin samples of `docs/design/studies/user-code-samples/` in the syntax the parser accepts, on those samples once they parse, and on every file of `examples/` and `library/`.

#### Scenario: Samples, examples and the library are fixed points
- **WHEN** formatting every `.kt` and `.prism` file of `docs/design/studies/user-code-samples/`, and every `.prism` file under `examples/` and `library/`
- **THEN** each file that parses formats to itself, and each sample that does not parse is on the test's list of skipped samples with the construct that stops the parser; a listed sample that now parses fails the test, so the list only shrinks

### Requirement: Kotlin Spellings Are Printed as Written
The formatter MUST print each of these as the source wrote it: `@Composable` or `compose` (never one for the other), `Boolean` or `Bool`, `const`, `++` and `--` before or after their operand without a space, and an annotation's use-site target and arguments, text unchanged. An annotation of a parameter, a type, an expression, a local declaration or an accessor MUST stay inline, followed by one space; `@file:` annotations MUST come first, one per line, before a blank line.

#### Scenario: Kotlin spellings formatted
- **WHEN** formatting a file that declares `@OptIn(ExperimentalMaterial3Api::class)   @Composable fun Screen(  done:Boolean,content  :  @Composable RowScope.()->Unit ) { }`, `compose fun Old(on: Bool, slot: compose () -> Unit) { }`, `private   const val Me="You"` and `fun count(xs: &mut List<Int>) { var n = 0; n ++; -- n; xs[0] ++ }`
- **THEN** the output holds `@OptIn(ExperimentalMaterial3Api::class)` and `@Composable` on their own lines above `fun Screen(done: Boolean, content: @Composable RowScope.() -> Unit) {}`, `compose fun Old(on: Bool, slot: compose () -> Unit) {}` unchanged, `private const val Me = "You"`, and the statements `n++`, `--n` and `xs[0]++`

#### Scenario: Inline annotations formatted
- **WHEN** formatting `fun f(@Suppress( "UNUSED_PARAMETER" )   x: Int, label:   @Composable (()->Unit)?) { @Suppress("UNUSED_VARIABLE")   val y = @Suppress("x")   x }` and `val Theme.accent: Int\n    @Composable   get() = base`
- **THEN** the output is `fun f(@Suppress( "UNUSED_PARAMETER" ) x: Int, label: @Composable (() -> Unit)?) {`, a body line `@Suppress("UNUSED_VARIABLE") val y = @Suppress("x") x`, and the getter `@Composable get() = base`: argument text is kept exactly, and each annotation is followed by one space

#### Scenario: File annotations formatted
- **WHEN** formatting a file that starts with `@file:Suppress("unused")   @file:JvmName("Utils")\npackage demo\nfun f() {}`
- **THEN** the output starts with the two annotations, one per line, a blank line, `package demo`, a blank line and the function

### Requirement: Type Tests and Casts Are Printed
`prism fmt` MUST print a type test or a cast with one space on each side of its operator, `!is` and `as?` each written without a space inside, and its type as types are printed. It MUST NOT break the line between the operand and the operator, where a break would end the expression, nor between the operator and its type, and MUST keep the parentheses that precedence needs.

#### Scenario: Type tests and casts formatted
- **WHEN** `prism fmt` formats `fun f(x:Any,y:Any?):Boolean=x  is  Double&&y !is Char?||(x as?Char)==null` and `fun g(x:Any):Double=-(x as Double)*(x as Any as Double)`
- **THEN** it prints `fun f(x: Any, y: Any?): Boolean = x is Double && y !is Char? || (x as? Char) == null` and `fun g(x: Any): Double = -(x as Double) * (x as Any as Double)`, and formatting the result again changes nothing

#### Scenario: A long line is never broken before a cast
- **WHEN** `prism fmt` formats a declaration `val total = first as Double + second as Double + ...` of twelve such terms, longer than the line width
- **THEN** every break it adds is after a `+`, and each `as Double` stays on the line of its operand

### Requirement: When Subject Declarations Are Printed
`prism fmt` MUST print a declared `when` subject as `when (val name = expression)` or `when (val name: Type = expression)`, with one space around `=` and after `:`, inside the parentheses of the `when`, and break a long initializer as it breaks a local's.

#### Scenario: A declared subject is formatted
- **WHEN** `prism fmt` formats `fun f(): Int = when(val  s=find()){ null->0; else->s.length }`
- **THEN** it prints `when (val s = find()) {` followed by one branch per line, and formatting its output again changes nothing

### Requirement: The internal Modifier Is Printed as Written
The formatter MUST print `internal` where it is written, before a top-level declaration or a struct field, as it prints `public`, `package` and `private`, with one space after it.

#### Scenario: Internal declarations and fields
- **WHEN** formatting `internal   fun f(): Int = 1` and `struct S { internal  val n: Int }`
- **THEN** the results are `internal fun f(): Int = 1` and `struct S { internal val n: Int }`

### Requirement: Lambda Parameter Types Are Printed
`prism fmt` MUST print a lambda parameter's written type after its name as `name: Type`, with no space before the colon and one after, parameters separated by `, ` and the header ended by ` ->`, and MUST print a parameter without a type as today.

#### Scenario: A typed lambda header is formatted
- **WHEN** `prism fmt` formats `val f = {x:Int,y :Int->x+y}`
- **THEN** it prints `val f = { x: Int, y: Int -> x + y }`, and formatting its output again changes nothing

### Requirement: Class Headers Are Printed
The formatter MUST print a class as its annotations on their own lines, then its visibility, `class`, its name, the primary constructor's visibility and `constructor` when written, and the constructor's parameter list, broken by the rules for parameter lists, each parameter with its visibility and `val` or `var` as written. A class without members MUST print no braces unless empty braces were written.

#### Scenario: A header with a trailing comma stays broken
- **WHEN** formatting a class whose constructor parameters are written one per line with a trailing comma
- **THEN** each parameter stays on its own line, indented one level, with the `)` and the ` {` of the body on the line after the last

#### Scenario: A class without a body
- **WHEN** formatting `class  Point( val x:Int,val y:Int )` and `class Marker {}`
- **THEN** the results are `class Point(val x: Int, val y: Int)` and `class Marker {}`

### Requirement: Class Bodies Are Printed
A class body MUST be ` {`, one member per line indented one level, and `}` on its own line, with the blank lines written between members kept, at most one. A member written on the class's line MUST move to its own line.

#### Scenario: A header and its members formatted
- **WHEN** formatting `class  Todo( val id:Int,var title :String , initialDone:Boolean=false ){ var done:Boolean=initialDone ; fun toggle( ){ done=!done } }`
- **THEN** the result is `class Todo(val id: Int, var title: String, initialDone: Boolean = false) {`, then `    var done: Boolean = initialDone`, `    fun toggle() {`, `        done = !done`, `    }` and `}`, each on its own line

### Requirement: Member Properties Are Printed
The formatter MUST print a member property as its visibility, `val` or `var`, its name, its type when written, and ` = ` and its initializer when written; then its accessors as extension property accessors are printed, except that an accessor after an initializer MUST start the next line, indented one level, and a default setter with a visibility MUST print as that visibility and `set`.

#### Scenario: Accessors formatted
- **WHEN** formatting a class body holding `var filter:Int=0` followed on the next line by `private   set`, and `val left :Int get( )=total-done`, and `var name:String=""` followed on the next lines by `get( )=field` and `set( value ){ field=value }`
- **THEN** the members become `var filter: Int = 0` with `    private set` on the next line, `val left: Int get() = total - done`, and `var name: String = ""` with `    get() = field` and `    set(value) {`, `        field = value`, `    }` on the next lines

### Requirement: Init Blocks, Constructors and Nested Classes Are Printed
The formatter MUST print an initializer block as `init` and its block; a secondary constructor as its visibility, `constructor`, its parameter list, ` : this(` its arguments `)` when it delegates, and its block when it has one; a member function as a top-level function; and a nested class as a class. Formatting a class MUST preserve its meaning and be idempotent.

#### Scenario: Init blocks and constructors formatted
- **WHEN** formatting a class body holding `init{ total=1 }` and `constructor( n:Int ):this( n,n ){ println( n ) }`
- **THEN** the members become `init {`, `    total = 1`, `}` and `constructor(n: Int) : this(n, n) {`, `    println(n)`, `}`, each line indented with its member

#### Scenario: The Kotlin originals of the model classes are fixed points
- **WHEN** formatting the classes `TodoItem` and `TodoViewModel` of `docs/design/studies/user-code-samples/todo.kt`, with what this version does not parse (`: ViewModel()`, `by`, the `enum class`) removed
- **THEN** the formatter changes nothing

### Requirement: Supertype Lists Are Printed
The formatter MUST print a supertype list as ` : ` after the class's header or the interface's name, the supertypes as written, separated by `, `, each with its type arguments and its parenthesized arguments when written. A list that does not fit MUST break after its commas, the continuation lines indented one level, and a break written after a comma MUST be kept.

#### Scenario: A header with supertypes
- **WHEN** formatting `class ChatViewModel( private val repository:ChatRepository ):ViewModel( ),Listener` and `class ParseException(message: String, val position: Int): Exception( message )`
- **THEN** the results are `class ChatViewModel(private val repository: ChatRepository) : ViewModel(), Listener` and `class ParseException(message: String, val position: Int) : Exception(message)`

### Requirement: Interfaces Are Printed
The formatter MUST print an interface as its annotations on their own lines, its visibility, `fun` when written, `interface`, its name, type parameters and supertype list, and its body as a class body: abstract members as their signature alone, members with bodies as functions and properties are printed.

#### Scenario: An interface formatted
- **WHEN** formatting `interface   PostsRepository{fun loadPosts( ):Int;val size:Int get( )=0}` and `fun  interface Transform<T>:Named{ fun apply( value:T ):T }`
- **THEN** the results are `interface PostsRepository {`, `    fun loadPosts(): Int`, `    val size: Int get() = 0` and `}`, and `fun interface Transform<T> : Named {`, `    fun apply(value: T): T` and `}`, each on its own line

### Requirement: Inheritance Modifiers Are Printed as Written
The formatter MUST print the modifiers `open`, `abstract`, `override`, `final` and `protected` of a class, a member and a constructor parameter in the order they were written, each followed by one space, after the declaration's annotations. It MUST NOT add, remove or reorder one.

#### Scenario: Modifiers kept
- **WHEN** formatting `abstract  class Screen( open  val id:Int ){ protected   abstract fun title( ):Int ; final  override fun toString( ):String="s" }`
- **THEN** the result is `abstract class Screen(open val id: Int) {`, `    protected abstract fun title(): Int`, `    final override fun toString(): String = "s"` and `}`, each on its own line

### Requirement: Super and Object Expressions Are Printed
The formatter MUST print `super` and `super<Type>` as written before the `.` of their member, and an object expression as `object`, its supertype list when it has one, and a class body, whose closing brace ends the expression. Formatting a file with these forms MUST preserve its meaning and be idempotent.

#### Scenario: An object expression as an argument
- **WHEN** formatting `button.listener=object:Listener{override fun fire( ):Int=super< Listener >.fire( )+1}`
- **THEN** the result is `button.listener = object : Listener {`, `    override fun fire(): Int = super<Listener>.fire() + 1` and `}`, each on its own line

#### Scenario: The Kotlin originals of the hierarchy lines are fixed points
- **WHEN** formatting, from `docs/design/studies/user-code-samples/`, the declarations of `PostsRepository` and `FakePostsRepository` of `feed.kt` with their `suspend` words and coroutine calls removed, the headers of `TodoViewModel`, `ChatViewModel` and `SettingsViewModel`, and the two exception classes of `calc.kt`
- **THEN** the formatter changes nothing

### Requirement: Type Parameters With Variance and Bounds Are Printed
The formatter MUST print a type parameter list of a class, an interface or a function as `<`, each parameter as its variance (`out ` or `in `) when written, its name and ` : ` with its bound when written, separated by `, `, then `>`, and a star projection as `*`, keeping a trailing comma that keeps the list broken.

#### Scenario: A generic class, interface and function formatted
- **WHEN** formatting `class  Box< out T:Any >(val value:T)`, `fun interface Comparator<in   T>{fun compare(a:T,b:T):Int}`, `fun <T:Comparable<T>>larger(a:T,b:T):T=a` and `fun show(b:Box< * >)=b`
- **THEN** the output is `class Box<out T : Any>(val value: T)`, `fun interface Comparator<in T> {` with `fun compare(a: T, b: T): Int` and `}` on lines of their own, `fun <T : Comparable<T>> larger(a: T, b: T): T = a` and `fun show(b: Box<*>) = b`, and formatting it again changes nothing

### Requirement: Import Groups Are Printed
The formatter MUST print a group as its directory path, `/` and its names in braces, with one space after each comma and none inside the braces: on one line when it fits, filled otherwise ("Long Import Groups Are Filled"), and as a list of "Breaking Lists" when written with a trailing comma or a comment inside the braces. A group of one without a comment MUST be printed as a plain import line. Import lines are never merged into a group nor split.

#### Scenario: A group formatted
- **WHEN** formatting `import  / prism/compose/material3/ {  button ,text }\nimport {model,view}\nfun main() {}`
- **THEN** the result is `import /prism/compose/material3/{button, text}\nimport {model, view}\n\nfun main() {}\n`

#### Scenario: A trailing comma keeps a group one name per line
- **WHEN** formatting `import /prism/compose/material3/{button, text,}\nfun main() {}`
- **THEN** the result is `import /prism/compose/material3/{\n    button,\n    text,\n}\n\nfun main() {}\n`

#### Scenario: A group of one is a plain import
- **WHEN** formatting `import /prism/compose/material3/{text}\nimport {model}\nfun main() {}`
- **THEN** the result is `import /prism/compose/material3/text\nimport model\n\nfun main() {}\n`

#### Scenario: Import lines are neither merged nor split
- **WHEN** formatting `import /a/b\nimport /a/c\nimport /a/{d, e}\nfun main() {}`
- **THEN** the result is `import /a/b\nimport /a/c\nimport /a/{d, e}\n\nfun main() {}\n`: three import lines, the last a group

### Requirement: Long Import Groups Are Filled
A group without a trailing comma or a comment inside its braces that does not fit on one line MUST be filled: its names packed up to the line width, the first line holding `import`, the directory, `{` and the names that fit after it, each later line indented one level, a name that does not fit on a line starting the next, and `}` after the last name, on the last line. A filled group holds no trailing comma, so formatting it again fills it again.

#### Scenario: A group too long for a line is filled
- **WHEN** formatting `import /prism/compose/foundation/{background, basic_text, basic_text_field, border, clickable, toggleable, lazy_column, scroll}\nfun main() {}`
- **THEN** the result is `import /prism/compose/foundation/{background, basic_text, basic_text_field, border, clickable,\n    lazy_column, scroll, toggleable}\n\nfun main() {}\n`: the names sorted, the first line 94 characters long

#### Scenario: A group written one name per line is filled
- **WHEN** formatting a group of the fourteen files `alignment` to `text_unit` of `/prism/compose/ui`, written one name per line without a trailing comma
- **THEN** the result is `import /prism/compose/ui/{alignment, color, constraints, dp, layout, layout_modifier, measurable,\n    measure_scope, modifier, placeable, run_app, shape, text_style, text_unit}`: two lines

#### Scenario: A group whose first name does not fit starts its names on the next line
- **WHEN** formatting a group whose directory is so long that `import`, the directory, `{` and its first name make a line longer than 100 characters
- **THEN** the first line ends with `{`, and the names are filled from the next line, indented one level

### Requirement: Data, Enum, Sealed and Object Declarations Are Printed
`prism fmt` MUST print `data`, `sealed`, `enum`, `object`, `data object`, and `companion object` declarations, `when` conditions and destructuring lambda parameters as Android Studio prints Kotlin: modifiers in Kotlin's order, an enum's entries one per line when the author broke them, kept on one line otherwise, the `;` after the last entry before members, and the author's line breaks kept by the rules of the other declarations.

#### Scenario: The study programs' declarations are fixed points
- **WHEN** `prism fmt --check` runs on files holding `calc.kt`'s `sealed interface Expr`, `feed.kt`'s `FeedUiState`, `todo.kt`'s `TodoFilter` and `settings.kt`'s `SettingsUiState` with their `when`s, copied as written
- **THEN** it reports no change
