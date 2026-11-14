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
- **WHEN** formatting every `.prism` file under `crates/prism-cli/tests/fixtures/` and `examples/` that parses
- **THEN** each output parses to the input's syntax tree, ignoring positions and the order of imports, and holds the input's comments in order

#### Scenario: Line breaks are only added where they keep the parse
- **WHEN** formatting a statement whose expression is too long for one line, inside a block where a line break ends an expression
- **THEN** the formatter breaks only inside parentheses or brackets, after a binary operator, `=` or `->`, or before `.`, `?.` or `?:`, so the statement parses as before

### Requirement: Formatting Is Idempotent
Formatting the output of the formatter MUST return it unchanged.

#### Scenario: Formatting formatted code
- **WHEN** formatting the formatted form of every `.prism` file under `crates/prism-cli/tests/fixtures/` and `examples/` that parses
- **THEN** the result is identical to its input

### Requirement: Indentation and Line Width
The formatter MUST indent with four spaces per level, never with tabs, and MUST keep lines within 100 characters (Unicode scalar values, so a wide character counts as one) wherever the layout rules of this spec provide a break; a line they cannot break MAY exceed it, such as a long string literal or name, or a chain of field accesses, which breaks only before a call ("Breaking Chains and Operators"). Every part of the layout that fits on the current line MUST stay on it.

#### Scenario: Short call stays on one line
- **WHEN** formatting `foo(\n  a,\n  b,\n)` as a statement
- **THEN** the result is `foo(a, b)`, without the trailing comma

### Requirement: Breaking Lists
A parameter, argument, struct shorthand field or enum payload list that does not fit MUST be broken with one item per line, indented one level, each followed by a comma, with the closing parenthesis on its own line. A list that fits MUST have no trailing comma. Type-parameter lists, type-argument lists and types are never broken.

#### Scenario: Long parameter list breaks one per line
- **WHEN** formatting `fun f(alpha: Int, beta: String, gamma: Double, delta: Bool, epsilon: Char, zeta: Int, eta: Int): Int = 0`
- **THEN** each parameter is on its own line indented by four spaces and followed by a comma, and the line `): Int = 0` closes the list

### Requirement: Breaking Chains and Operators
A chain of two or more calls that does not fit MUST break before each `.` or `?.` that starts a call, indented one level, keeping its receiver on the first line. A binary expression that does not fit MUST break after its operator, except `?:`, which starts the continuation line; continuation lines are indented one level.

#### Scenario: Long call chain breaks before each call
- **WHEN** formatting `val result = items.filter { x -> x > threshold }.map { x -> x * factor }.fold(0) { a, b -> a + b }` inside a function
- **THEN** `val result = items` is the first line and each of `.filter`, `.map` and `.fold` starts its own continuation line, indented one level deeper than the statement

#### Scenario: Long binary expression breaks after the operator
- **WHEN** formatting a `val` whose initializer is a sum `a + b + c` of names too long for one line, even after moving it below the `=`
- **THEN** each line of the sum but the last ends with `+`, and the continuation lines are indented one level deeper than the first operand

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

### Requirement: One Item Per Line
The formatter MUST print one top-level declaration, struct field, enum variant, statement or `when` branch per line, dropping the `;` and `,` separators between them, except in a struct or enum body kept on one line. A `when` MUST have one branch per line.

#### Scenario: Statements and separators
- **WHEN** formatting `fun f() { val a = 1; var b = a ;b += 2; }`
- **THEN** the result is `fun f() {\n    val a = 1\n    var b = a\n    b += 2\n}\n`

#### Scenario: When branches one per line
- **WHEN** formatting `val s = when (n) { 0 -> "zero"; in 1..9 -> "small", else -> { "large" } }` inside a function
- **THEN** each branch is on its own line indented one level, the separators are dropped, and the `else` branch keeps its braced block, broken over lines

### Requirement: Blocks and Closures
Blocks (function bodies, braced branches, loop bodies and statement-position scopes) MUST be broken over lines, an empty block being `{}`. A closure whose body is a single statement or expression, written on one line, MUST stay on one line when it fits (`{ x -> x + 1 }`); any other closure is broken, its parameters staying after the `{`. An empty argument list before a trailing lambda MUST be dropped.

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
The formatter MUST print a file's imports sorted by path, a root-anchored path (`/a/b`) comparing as its text with the leading `/`, so root-anchored imports come before sibling ones, and imports of the same path keeping their order. When a comment lies between the first and the last import, the formatter MUST keep the imports in their written order.

#### Scenario: Imports sorted by path
- **WHEN** formatting `package app\nimport widgets\nimport /prism/core\nimport /app/model\nimport /prism/collections\nfun main() {}`
- **THEN** the result is `package app\n\nimport /app/model\nimport /prism/collections\nimport /prism/core\nimport widgets\n\nfun main() {}\n`

#### Scenario: Imports with comments among them are kept in order
- **WHEN** formatting `import widgets\n// The core.\nimport /prism/core\nfun main() {}`
- **THEN** the result is `import widgets\n// The core.\nimport /prism/core\n\nfun main() {}\n`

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
The formatter MUST print an extension property's header (`val`, type parameters, receiver, `.`, name, `: ` and type) and then its getter. An expression getter MUST follow on the header's line, as ` get() = ` and the expression, when the whole declaration fits the line width, and otherwise start the next line, indented one level. A block getter MUST follow on the header's line as ` get() ` and the block, broken as any function's.

#### Scenario: Getters formatted
- **WHEN** formatting `public  val   Int.dp :Dp\n  get( )=Dp( this )` and `val <T> List<T>.someVeryLongPropertyName: Range get() = computeTheRangeOfThisListFromItsElements(this, 0)`
- **THEN** the first becomes `public val Int.dp: Dp get() = Dp(this)`, and the second, which does not fit in 100 columns on one line, becomes `val <T> List<T>.someVeryLongPropertyName: Range` followed by a line `    get() = computeTheRangeOfThisListFromItsElements(this, 0)`

#### Scenario: A getter with a block formatted
- **WHEN** formatting `val Box.area:Int get(){ return w*h }`
- **THEN** the result is `val Box.area: Int get() {`, then `    return w * h` and `}`, each on its own line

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
