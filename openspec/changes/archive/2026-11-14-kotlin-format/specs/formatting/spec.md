## ADDED Requirements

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
A list without a trailing comma that holds an item printed over several lines (a closure or block over lines, a list broken by its trailing comma, a kept line break) MUST stay on the line of its opening delimiter when its first item was written on that line and the text up to the first line break fits; "Closing Parentheses on Their Own Line" places its closing delimiter. Otherwise, or when one of its own comments ends a line, it MUST be broken one item per line, with a trailing comma.

#### Scenario: An argument over lines stays on the line of the parenthesis
- **WHEN** formatting `Text(buildString {\n    append("a")\n    append("b")\n})` and `launch(context, block = {\n    work()\n    done()\n})` inside a function
- **THEN** each result is identical to its input

#### Scenario: A list written one per line around an item over lines gains its trailing comma
- **WHEN** formatting `Scaffold(\n    topBar = {\n        TopBar()\n        Divider()\n    },\n    floating = true\n)` inside a function
- **THEN** the result is the input with a comma after `floating = true`: the first item was not written on the line of the `(`, so the list stays one item per line

### Requirement: Closing Parentheses on Their Own Line
The `)` of an `if`, `while` or `when` condition that is a run of operators and does not fit MUST go on a line of its own, at the indentation of its statement, where the Kotlin conventions put the `)` of a condition over lines. Around a condition printed over several lines, and around a list that stays on the line of its opening delimiter, a closing delimiter MUST stay where it was written: after the last line, or on a line of its own. A comment before the `)` of a condition MUST stay before it.

#### Scenario: A condition that does not fit closes on its own line
- **WHEN** formatting, inside a function, an `if` and a `while` followed by a block, whose conditions are runs of `&&` and `||` too long for one line, and an `if` whose condition is one call too long for one line
- **THEN** each run breaks after an operator, its continuation indented one level, and `) {` is on a line of its own at the indentation of the `if` or the `while`; the call breaks its argument list instead and `)) {` closes it

#### Scenario: A closing parenthesis on its own line is kept
- **WHEN** formatting, inside a function, `if (state == State.Loaded &&\n    count > 0\n) {\n    show(label)\n}`, the same `if` written with `count > 0) {` on one line, `Column(modifier = Modifier\n    .weight(1.0)\n    .padding(bottom = extraPadding)\n) {\n    Text(label)\n}`, and `if (\n    state == State.Loaded\n) {\n    show(label)\n}`
- **THEN** the first three results are identical to their inputs, and the fourth is `if (state == State.Loaded) {\n    show(label)\n}`: the break is kept only around a condition or an item over lines

#### Scenario: A comment before the parenthesis of a condition stays before it
- **WHEN** formatting `if (flag // checked first\n) start()` and `while (flag /* still */) step()` inside a function
- **THEN** each result is identical to its input

### Requirement: Written Line Breaks Are Kept
A line break the author wrote MUST be kept at each of these places, and at no other place inside an expression or a declaration's header: before a `.` or `?.` of a chain; after a binary operator, or before `?:`; after `=` and after a `when` branch's `->`; before the body of an unbraced branch or loop; before an `else` that follows an unbraced branch; before a property's `get`. What follows a kept break is indented one level deeper than the line it continues, an `else` excepted.

#### Scenario: Breaks before some calls of a chain are kept
- **WHEN** formatting `val counts = messages.groupingBy { it.author }.eachCount()\n    .toList()\n    .sortedByDescending { it.second }` and `val modifier = Modifier\n    .widthIn(max = 280.dp)\n    .padding(horizontal = 12.dp, vertical = 8.dp)` inside a function
- **THEN** each result is identical to its input: the written breaks are kept, although each chain would fit on one line, and no break is added before `.groupingBy` or `.eachCount`

#### Scenario: A break after an operator is kept
- **WHEN** formatting `val ok = name.isNotBlank() &&\n    email.contains("@") && age > 0`, `val value = text.toDoubleOrNull()\n    ?: fail("Invalid number")` and `val both = first\n    && second` inside a function
- **THEN** the first two results are identical to their inputs, and the third is `val both = first &&\n    second`: the break is kept and the operator ends the line

#### Scenario: A break after an equals sign or an arrow is kept
- **WHEN** formatting `fun findPost(id: Int): Post? =\n    posts.firstOrNull { it.id == id }`, and inside a function `val title =\n    post?.title ?: "Post"`, `Text(\n    text =\n        post.title,\n)` and a `when` with the branch `0 ->\n    "zero"`
- **THEN** each result is identical to its input, although each would fit on one line

#### Scenario: A break before an else is kept
- **WHEN** formatting, inside a function, `val label = if (count == 0) "none"\nelse "some"`, `if (ready)\n    start()\nelse\n    wait()` and `while (index < size)\n    index += 1`
- **THEN** each result is identical to its input, the `else` at the indentation of the line its `if` starts

#### Scenario: A break where no rule keeps one is joined
- **WHEN** formatting `val total\n    = items.\n    size` and `x[\n    0\n] = 1` inside a function
- **THEN** the results are `val total = items.size` and `x[0] = 1`

#### Scenario: A break before an annotated value is kept
- **WHEN** formatting `val content =\n    @Composable { Item() }`, `if (ready)\n    @Suppress("unused") start()` and `val joined = @Composable\n    { Item() }` inside a function
- **THEN** the first two results are identical to their inputs, the break being the one before the value's first annotation, and the third is `val joined = @Composable { Item() }`: the annotation stays on the line of what it annotates

### Requirement: What Counts as a Written Break
The author wrote a break at a place of "Written Line Breaks Are Kept" when a newline lies between the two tokens around it, whether or not comments lie between them too. A break written on the other side of an operator MUST be kept at the operator's place: after a binary operator and before `?:`. The formatter MUST NOT read the columns or the spaces of the input: of its layout, only line breaks and trailing commas matter, where this spec says so.

#### Scenario: A comment at a kept break stays beside it
- **WHEN** formatting `val total = first + // the base\n    second` and `val name = user\n    // the display name\n    .profile\n    .name` inside a function
- **THEN** each result is identical to its input

### Requirement: Comments at Written Breaks
A comment that starts or ends a line and is printed at a place of "Written Line Breaks Are Kept" MUST break the line there as a written break does, wherever it was written, so that formatting the output again changes nothing. Where an operator ends a row, a comment written on the line of its operand or of the operator MUST stay at the end of that line, after the operator. A comment after the `.` of a member MUST be printed before the `.`.

#### Scenario: A comment printed at a kept place breaks the line there
- **WHEN** formatting `fun total(items: List<Item>): Int // the sum\n    = items.sumOf { it.price }` and, inside a function, `val size = items. // after the dot\n    size` and `limit. // the field\n    value = 1`
- **THEN** the results are `fun total(items: List<Item>): Int =\n    // the sum\n    items.sumOf { it.price }`, `val size = items // after the dot\n    .size` and `limit // the field\n    .value = 1`, and formatting each result again changes nothing

#### Scenario: Comments around an operator stay on its row
- **WHEN** formatting `val both = first // one\n    && second // two` and `val sum = width + // base\n    // the margin\n    margin` inside a function
- **THEN** the first becomes `val both = first && // one\n    second // two`, the operator before the comment that ends its row, and the second is identical to its input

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

### Requirement: Rows Between Written Breaks
The kept breaks of a chain, or of a run of operators of one precedence, divide it into rows. Each row MUST be laid out on its own by "Breaking Chains and Operators": a row that fits stays on one line, and a row that does not is broken at each of its own places, the other rows staying as written. Every line after the first is indented one level deeper than the first.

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

### Requirement: Imports Are One Block
The imports of a file MUST be printed as one block: no blank line between two imports, whatever the input has, unless a comment lies between the first and the last import, which keeps the written blank lines with the written order. The order of "Imports Are Sorted" is the ASCII order of the path text. The formatter MUST keep every import: it resolves no name, so it cannot tell an unused one.

#### Scenario: Blank lines between imports removed
- **WHEN** formatting `import widgets\n\nimport /prism/core\n\n\nimport /app/model\nfun main() {}`
- **THEN** the result is `import /app/model\nimport /prism/core\nimport widgets\n\nfun main() {}\n`

### Requirement: Kotlin Layouts Are Fixed Points
Source laid out as Android Studio lays out Kotlin under the official coding conventions, at 100 columns, MUST format to itself. The repository MUST keep this checked on files that write the constructs of the Kotlin samples of `docs/design/studies/user-code-samples/` in the syntax the parser accepts, on those samples once they parse, and on every file of `examples/` and `library/`.

#### Scenario: The layouts of the Kotlin samples are fixed points
- **WHEN** formatting each file of `crates/prism-formatter/tests/kotlin-layouts/`, which write the constructs of `counter.kt`, `todo.kt`, `feed.kt`, `chat.kt`, `settings.kt` and `calc.kt` in today's syntax with the layout of the original
- **THEN** each result is identical to its input

#### Scenario: Samples, examples and the library are fixed points
- **WHEN** formatting every `.kt` and `.prism` file of `docs/design/studies/user-code-samples/`, and every `.prism` file under `examples/` and `library/`
- **THEN** each file that parses formats to itself, and each sample that does not parse is on the test's list of skipped samples with the construct that stops the parser; a listed sample that now parses fails the test, so the list only shrinks

## MODIFIED Requirements

### Requirement: Indentation and Line Width
The formatter MUST indent with four spaces per level, never with tabs, and MUST keep lines within 100 characters (Unicode scalar values, so a wide character counts as one) wherever the layout rules of this spec provide a break; a line they cannot break MAY exceed it, such as a long string literal or name, or a chain of field accesses, which breaks only before a call ("Breaking Chains and Operators"). A continuation line MUST be one level deeper than the line it continues.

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
