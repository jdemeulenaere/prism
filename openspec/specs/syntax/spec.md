# Prism Syntax & Grammar Specification

## Purpose
The syntax specification defines the concrete lexical and grammatical rules of the Prism programming language, ensuring Kotlin-like developer ergonomics combined with unambiguous, fast Pratt parsing.

## Requirements

### Requirement: Default Private Visibility and Export Modifiers
The compiler MUST treat any top-level declaration without an explicit visibility modifier as `private` to its declaring source file.

#### Scenario: Declaration without visibility modifier
- **WHEN** a function, struct, or enum is declared without a visibility modifier (`fun foo(): Int = 42`)
- **THEN** the symbol is accessible only within the declaring source file and is excluded from the exported ABI

#### Scenario: Package visibility modifier
- **WHEN** a declaration is annotated with the `package` modifier (`package fun helper(): Int`)
- **THEN** the symbol is accessible only by files sharing the identical package directory

#### Scenario: Public visibility modifier
- **WHEN** a declaration is annotated with the `public` modifier (`public fun api(): Int`)
- **THEN** the symbol is accessible across all packages via module imports

### Requirement: Mandatory Explicit Types on Exported Declarations
All declarations marked `public` or `package` MUST declare explicit parameter types and explicit return types, except that a function with a block body and no return type returns `Unit` at every visibility, as in Kotlin (user direction 2026-10-20). An expression body's type is never read from the body for an exported function.

#### Scenario: Exported function with explicit types
- **WHEN** a `public` or `package` function declares all parameter types and a return type (`public fun add(a: Int, b: Int): Int = a + b`)
- **THEN** the declaration is valid and its ABI signature can be extracted in Phase 1 without inspecting the body

#### Scenario: Exported function omitting return type
- **WHEN** a `public` or `package` function with an expression body omits its return type (`public fun compute(x: Int) = x * 2`)
- **THEN** the compiler MUST emit a compile error requiring an explicit return type

#### Scenario: Exported block body without a return type returns Unit
- **WHEN** a `public` or `package` function, extension, `operator` function or `compose fun` with a block body omits its return type (`public fun log(x: Int) { println(x) }`, `public fun Counter.reset() { }`, `public compose fun Title() { }`)
- **THEN** the declaration is valid and returns `Unit`, exactly as if it declared `: Unit`

#### Scenario: Private function with inferred return type
- **WHEN** a private function omits its return type (`fun localCompute(x: Int) = x * 2`)
- **THEN** type inference is permitted and the compiler infers the return type during body typechecking

### Requirement: Variable Bindings and Immutability
Variables MUST be immutable by default using `val`, while mutable variables MUST be explicitly declared with `var`. `var` declares a mutable local only: a top-level declaration is always a `val` (see the [`ownership`](../ownership/spec.md) spec, "No Mutable Top-Level State").

#### Scenario: Reassigning immutable val binding
- **WHEN** code attempts to reassign a variable declared with `val` (`val x = 10; x = 20`)
- **THEN** the compiler MUST reject the reassignment with a compile error

#### Scenario: Reassigning mutable var binding
- **WHEN** code reassigns a variable declared with `var` (`var x = 10; x = 20`)
- **THEN** the mutation is valid

### Requirement: Value Structs and Algebraic Enums
The grammar MUST accept value struct declarations with owned fields, and algebraic enum declarations whose variants carry payloads, including recursive payloads wrapped in `Heap<T>`. Inline layout is planned (see `docs/architecture.md`).

#### Scenario: Value struct definition
- **WHEN** a struct is declared with fields (`struct Point { val x: Double, val y: Double }`)
- **THEN** the declaration parses into a struct with by-value fields `x` and `y` of type `Double`

#### Scenario: Recursive enum with Heap indirection
- **WHEN** an enum variant contains recursive instances wrapped in `Heap<T>` (`enum Expr { Literal(Int), Add(Heap<Expr>, Heap<Expr>) }`)
- **THEN** the declaration parses into an enum whose variants carry `Heap<Expr>` payloads, and the compiler accepts it

### Requirement: Expression-Oriented Control Flow
Control flow constructs (`if`, `when`, `try`, and `throw`) MUST function as first-class expressions producing values.

#### Scenario: If expression assignment
- **WHEN** an `if-else` block is assigned to a variable (`val result = if (condition) 10 else 20`)
- **THEN** both branches are typechecked to a common supertype and the value is assigned

#### Scenario: When pattern matching
- **WHEN** a `when` expression matches over values, ranges or constructor patterns (`when (x) { 0 -> "zero", in 1..10 -> "small", else -> "large" }`, `when (s) { Shape.Rect(val w, _) if w > 1.0 -> "wide"; _ -> "other" }`)
- **THEN** each branch parses into its patterns (a value, a constructor pattern, a wildcard `_`, a `val` or `var` binding, an `in` range, several of these separated by commas, or `else`; see the [`patterns`](../patterns/spec.md) spec), an optional guard, and its branch expression, in source order

#### Scenario: When branch without a pattern rejected
- **WHEN** a `when` branch has no pattern before its arrow (`when (x) { -> 1 }`)
- **THEN** the parser reports a syntax error at the arrow

#### Scenario: Try expression assignment
- **WHEN** a `try` expression is assigned to a variable (`val result = try { parse() } catch (e: Exception) { -1 }`)
- **THEN** it parses as a `Try` expression whose value is assigned to `result`

### Requirement: Null Safety and Optional Types
The language MUST enforce compile-time null safety where nullable types are designated with `T?`.

#### Scenario: Assigning null to non-nullable type
- **WHEN** code attempts to assign `null` to a non-nullable variable (`val name: String = null`)
- **THEN** the compiler MUST reject the assignment at compile time

#### Scenario: Safe navigation and Elvis operator
- **WHEN** code accesses a property on a nullable reference using `?.` and provides a fallback with `?:` (`val len = name?.length ?: 0`)
- **THEN** `?.` parses as safe navigation and `?:` as the Elvis fallback

### Requirement: First-Class Compose UI Keyword
The grammar MUST recognize a composable function declaration in two spellings that parse to the same declaration: Kotlin's annotation, `@Composable fun`, written among the declaration's annotations, and the `compose` modifier (`compose fun`). A declaration carrying both, or `@Composable` twice, MUST be rejected with `E2001`.

#### Scenario: Composable function declaration
- **WHEN** a function is declared with `compose fun CounterView()`
- **THEN** the compiler parses it as a composable UI function eligible for slot-table transformation

#### Scenario: Composable function declared by its annotation
- **WHEN** parsing `@Composable\nfun CounterScreen() { }`, `@Composable private fun Row(count: Int) { }` and `@OptIn(ExperimentalMaterial3Api::class)\n@Composable\nfun FeedScreen() { }`
- **THEN** each parses as the composable function that `compose fun` declares, with its visibility as written, and keeps its annotations in the order written

#### Scenario: Both composable spellings on one declaration rejected
- **WHEN** parsing `@Composable compose fun A() { }` or `@Composable @Composable fun B() { }`
- **THEN** the parser reports `E2001`, saying that `@Composable` and `compose` mean the same and that one of them is written once

### Requirement: Lexical Tokenization and Escape Sequences
The compiler MUST tokenize source text into a stream of typed tokens with accurate source spans, processing whitespace, line comments, nested block comments, and escape sequences while rejecting raw unescaped newlines in single-line strings, outside the expression parts of string templates (see "String Templates"). A single byte order mark (U+FEFF) at the very start of a source file MUST be ignored; a U+FEFF anywhere else is an unexpected character.

#### Scenario: Columns count characters
- **WHEN** non-ASCII text precedes a token on its line (`/* café */ fun`)
- **THEN** the token's column counts characters, not UTF-8 bytes (`fun` is at column 12)

#### Scenario: Leading byte order mark ignored
- **WHEN** a source file begins with a byte order mark (`\u{FEFF}package app\nfun main() {}`)
- **THEN** the mark yields no token and takes no column, so `package` is at line 1, column 1 and every later token has the same line and column as without the mark

#### Scenario: Byte order mark elsewhere rejected
- **WHEN** U+FEFF appears anywhere but the first character of the file, including a second mark after the first
- **THEN** the lexer emits an `Error` token for it, as for any other unexpected character

#### Scenario: Declaration and argument spans
- **WHEN** an intrinsic function has no body (`intrinsic fun a(): Int` followed by blank lines), a call has a named argument (`n = 1`) or a trailing lambda, or a closure body holds a single `val`
- **THEN** the function's span ends at its signature, a named argument's span covers `n = 1`, a trailing lambda argument's span covers only the lambda, and a closure body block spans from `->` to `}` so it never shares a span with its statement

#### Scenario: Nested block comments ignored
- **WHEN** source code contains nested block comments (`/* outer /* inner */ still comment */`)
- **THEN** tokenizer ignores the comments and yields adjacent tokens without error

#### Scenario: String escape and unicode sequence
- **WHEN** a string literal contains escape characters and unicode sequences (`"Hello\n\u{1F680}"`)
- **THEN** the token kind is `String` containing the decoded characters and emoji

#### Scenario: Raw newline in single-line string rejected
- **WHEN** a single-line string literal contains an unescaped newline before its closing quote
- **THEN** tokenizer emits an `Error` token with the span of the unterminated string without consuming subsequent lines

#### Scenario: Malformed unicode escape sequence error
- **WHEN** a string literal contains a malformed unicode escape (`"\u12"`)
- **THEN** tokenizer reports an `Error` token without consuming the closing quote

#### Scenario: Unknown escape sequence rejected
- **WHEN** a string or char literal contains a backslash followed by a character other than `n`, `r`, `t`, `\`, `"`, `'`, `0`, `$` or `u` (`"\q"`, `'\é'`)
- **THEN** tokenizer emits an `Error` token naming the unknown escape, without panicking on multi-byte characters

#### Scenario: Dollar sign escape
- **WHEN** a string or char literal contains `\$` (`"\$count costs \$5"`, `'\$'`)
- **THEN** the string token holds the text `$count costs $5` with no template part, and the char token holds `$`

#### Scenario: Empty char literal rejected
- **WHEN** a char literal has no character (`''`)
- **THEN** tokenizer emits an `Error` token

#### Scenario: Unterminated string literal error
- **WHEN** a string literal is unclosed before end-of-file
- **THEN** tokenizer emits an `Error` token with the unterminated literal span without panicking

#### Scenario: Joined operator split where the grammar needs its parts
- **WHEN** a generic argument list is closed directly before `=` (`val y: Heap<Int>= x`), or `&&` appears where a prefix borrow is expected (`&&x`, `&&Int`)
- **THEN** the parser reads `>=` as `>` followed by `=`, and `&&` as two borrows, while `a && b` stays a logical and

### Requirement: Comments Are Available to Tools
The lexer MUST offer a comment-collecting mode for tools such as the formatter. In that mode it MUST yield exactly the token stream of normal lexing, with the same kinds, spans and newline flags, and also every comment in source order, each with its kind (a `//` line comment, which ends before the newline, or a `/* */` block comment, nested comments included) and its span. Normal lexing, which compilation uses, MUST NOT collect comments.

#### Scenario: Comment-collecting lexer yields the same tokens
- **WHEN** tokenizing `a /* b /* c */ d */ + // e\nf` in comment-collecting mode
- **THEN** the tokens are those of normal lexing (`a`, `+`, `f` preceded by a newline, end of file), and the comments are the block comment `/* b /* c */ d */` and the line comment `// e`, in that order, with their spans

#### Scenario: Comment markers inside literals are not comments
- **WHEN** tokenizing `val s = "// not a comment /* either */"` in comment-collecting mode
- **THEN** no comment is collected and the string literal keeps its text

### Requirement: Numeric Literal Formats
The lexer MUST parse decimal integers, hexadecimal, binary, floating-point numbers with fractional decimals, visual digit separators (`_`), and scientific notation. An integer literal MUST be at most the largest `Long`, 9223372036854775807.

#### Scenario: Radix integers with digit separators
- **WHEN** numeric literals are written with prefixes and separators (`0xFF_FF`, `0b1010_0001`)
- **THEN** the tokenizer emits `Int(65535)` and `Int(161)`

#### Scenario: Floating point with scientific notation
- **WHEN** a float literal is written with exponents (`3.14e-2`)
- **THEN** the tokenizer emits `Double(0.0314)`

#### Scenario: Out-of-range numeric literals rejected
- **WHEN** a float literal overflows to infinity (`1e999`) or an integer literal exceeds the `Long` range (`9223372036854775809`)
- **THEN** tokenizer emits an `Error` token instead of an infinite or wrapped value

#### Scenario: Minimum Int literal
- **WHEN** unary minus is applied directly to `9223372036854775808` with no postfix operator after it (`-9223372036854775808`)
- **THEN** the parser produces the literal `-9223372036854775808`, the smallest `Long`, while `9223372036854775808` alone is rejected as out of range; `-2147483648` is the smallest `Int`

#### Scenario: Disambiguation between float and range operator
- **WHEN** integer literal is immediately followed by range operator (`4..10`)
- **THEN** tokenizer emits `Int(4)`, `DotDot`, and `Int(10)` rather than a malformed float

### Requirement: Pratt Expression Precedence and Associativity
The parser MUST parse expressions according to Pratt operator precedence, correctly ordering assignment, Elvis, logical, comparison, range, arithmetic, prefix, postfix, and function call operators. Comparison operators (`<`, `<=`, `>`, `>=`) MUST be non-associative: an operand of a comparison MUST NOT itself be an unparenthesized comparison.

#### Scenario: Arithmetic and comparison precedence
- **WHEN** parsing expression `a + b * c > d`
- **THEN** operator precedence structures AST as `((a + (b * c)) > d)`

#### Scenario: Non-associative assignment
- **WHEN** code attempts chained assignment (`a = b = c`)
- **THEN** the parser rejects the expression with a compile error requiring separate statements

#### Scenario: Non-associative comparison
- **WHEN** parsing `a < b < c` or `a < b > c`
- **THEN** the parser reports `E2001` at the second operator, suggesting `&&` between two comparisons, while `(a < b) == c` and `a < b == c > d` parse

#### Scenario: Invalid assignment target rejected
- **WHEN** the left side of `=` is not a variable, a `.` field access, an index expression or a write through `*` (`a + b = c`, `1 = 2`, `g() = 1`, `a?.b = c`)
- **THEN** the parser rejects the assignment with a syntax error at the target

#### Scenario: Elvis operator binds tighter than comparison
- **WHEN** parsing `val eligible = age ?: 0 >= 18`
- **THEN** the Elvis operator binds tighter than comparison: `((age ?: 0) >= 18)`

#### Scenario: Elvis operator binds looser than arithmetic
- **WHEN** parsing `val total = base ?: offset + 10`
- **THEN** arithmetic addition binds tighter than the Elvis fallback: `(base ?: (offset + 10))`

#### Scenario: Newline suppresses call precedence on leading parenthesis
- **WHEN** an expression starting with `(` is on a new line following a call (`cleanup()\n(1 + 2).toString()`)
- **THEN** the parser treats `(1 + 2)` as a separate statement rather than a call argument to `cleanup()`

### Requirement: Bounded Nesting Depth
The parser MUST reject source whose expressions or types nest deeper than 256 levels with error `E2002`, and MUST NOT overflow the stack or abort on any input. The limit bounds the height of the syntax tree, so an operator chain counts one level per operator even though it is parsed iteratively.

#### Scenario: Deeply nested expression rejected
- **WHEN** a function body nests 100,000 parentheses, blocks, unary operators or `else if` branches
- **THEN** the parser reports `E2002` at the first token past the limit instead of overflowing the stack

#### Scenario: Long operator chain rejected
- **WHEN** a function body is a chain of 100,000 additions (`a + a + ... + a`)
- **THEN** the parser reports `E2002` rather than building a tree too deep to drop or type-check

#### Scenario: Nesting within the limit accepted
- **WHEN** an expression nests 246 parentheses
- **THEN** it parses without error

### Requirement: Trailing Lambda and Multi-Statement Closure Syntax
The parser MUST support trailing lambda syntax for function invocations, and closure blocks MUST support optional parameter lists followed by multi-statement bodies.

#### Scenario: Invocation with argument list and trailing lambda
- **WHEN** parsing `Button(onClick = handler) { Text("Click") }`
- **THEN** the trailing braces `{ Text("Click") }` are parsed as a closure with zero parameters, passed as the final argument to `Button`

#### Scenario: Invocation with trailing lambda only
- **WHEN** parsing `Column { Item() }`
- **THEN** the call parses without parentheses and passes a zero-parameter closure as its only argument

#### Scenario: Closure with parameters and multi-statement body
- **WHEN** parsing a closure with parameters and multiple statements (`items.forEach { item -> val s = item * item; println(s) }`)
- **THEN** the closure body is parsed as a block containing both statements

### Requirement: Newline-Sensitive Return and Statement Termination
The parser MUST recognize newlines as expression and statement delimiters, parsing `return` followed by a newline as returning unit `()`, while `return <expr>` on the same line parses the expression.

#### Scenario: Bare return followed by newline
- **WHEN** a function block contains `return` followed by a newline and subsequent expression `42`
- **THEN** `return` parses as returning unit `()`, and `42` parses as a separate statement

#### Scenario: Return with a label
- **WHEN** code contains `return@forEach\n` or `return@map 0\n`
- **THEN** they parse as a `return` with the label `forEach` and no value, and with the label `map` and the value `0`: a label is the `@name` written against the keyword, without a space. Which lambda a label names is `type-system`'s ("A Return Inside a Lambda Names the Lambda")

#### Scenario: Return with expression on same line
- **WHEN** code contains `return 42\n`
- **THEN** `42` parses as the returned value expression of `return`

#### Scenario: Bare return before a token that cannot start an expression
- **WHEN** `return` is directly followed by a token that cannot start an expression (`if (c) return else g()`, `when (x) { 0 -> return, else -> 1 }`, `g(return)`)
- **THEN** `return` parses as returning unit `()` and the following token continues the enclosing construct

#### Scenario: Semicolon-free statement termination
- **WHEN** statements appear on consecutive lines without semicolons (`val a = 1\nval b = 2`)
- **THEN** each statement is parsed independently into the enclosing block

### Requirement: Mandatory Parentheses on Control Flow Conditions
The grammar MUST mandate parentheses around `if` conditions and `when` subjects to prevent grammatical ambiguity with trailing lambda blocks.

#### Scenario: If condition with required parentheses
- **WHEN** parsing `if (isValid) { doWork() }`
- **THEN** `isValid` is parsed as the condition and `{ doWork() }` is parsed as the then-branch block

#### Scenario: When subject with required parentheses
- **WHEN** parsing `when (status) { 0 -> "ok", else -> "fail" }`
- **THEN** `status` is parsed as the subject and the subsequent block is parsed as pattern branches

### Requirement: Struct Field Borrow Prohibition
Struct fields and enum variant payloads MUST NOT store a borrowed reference (`&T` or `&mut T`), including one nested in `?` or a type argument, enforcing the zero-cost memory-safety invariant at parse time. A borrow inside a function type MUST be accepted, because it exists only for the duration of a call.

#### Scenario: Struct field declaring borrowed reference rejected
- **WHEN** a struct definition declares a field with reference type (`struct View { val data: &String }`)
- **THEN** the parser emits a compile error rejecting borrowed references in structs

#### Scenario: Enum payload declaring borrowed reference rejected
- **WHEN** an enum variant has a payload of reference type (`enum Slot { Some(&String), Empty }`)
- **THEN** the parser reports `E2001`, pointing at the borrow

#### Scenario: Borrow nested in a field type rejected
- **WHEN** a struct field or enum payload has type `(&String)?` or `Heap<&Int>` (`struct A { val x: (&String)? }`, `struct B(val x: Heap<&Int>)`, `enum E { X((&Int)?) }`)
- **THEN** the parser reports `E2001`, pointing at the nested borrow

#### Scenario: Function-typed field with borrowed parameters accepted
- **WHEN** a struct declares `val onClick: (&User) -> Unit` or `val pick: (&Int) -> &Int`
- **THEN** the declaration parses

### Requirement: Field Visibility Modifiers
A struct field MAY start with one visibility modifier, `private`, `package` or `public`, followed by `val` or `var`, in block structs and in shorthand structs (`struct Session(private val id: Int)`). A field without a modifier MUST parse as before, with no recorded visibility.

#### Scenario: Field modifiers in both struct forms
- **WHEN** parsing `struct Account { private var balance: Int, package val bank: String, public val owner: String, val note: String }` and `struct Session(private val id: Int, val name: String)`
- **THEN** both declarations parse, with `balance` private and mutable, `bank` package, `owner` public, `id` private, and `note` and `name` without a modifier

### Requirement: Misplaced Field Modifiers Are Rejected
Two visibility modifiers on one field, a modifier written twice, a modifier not followed by `val` or `var`, and a modifier on an enum variant's payload MUST be rejected with `E2001`.

#### Scenario: Misplaced field modifiers rejected
- **WHEN** parsing `struct A { private private val x: Int }`, `struct B { private public val x: Int }`, `struct C(private x: Int)` and `enum E { X(private Int) }`
- **THEN** the parser reports `E2001` for each, saying that a field takes one visibility modifier, followed by `val` or `var`, and that enum payloads take none

### Requirement: Contextual Keyword Identifier Permissibility
`compose`, `consuming`, `context`, `external`, `inline`, `intrinsic`, `noinline`, `crossinline` and `vararg` MUST be contextual modifiers: `consuming` and `inline` only directly before `fun`; `context`, `external` and `intrinsic` only at a top-level declaration's start; `noinline`, `crossinline` and `vararg` only before a parameter's name. Elsewhere each is a plain name. `attached`, `capture` and `escaping` MUST be plain names everywhere.

#### Scenario: Member access on compose identifier
- **WHEN** code accesses a property or method named compose (`pipeline.compose(step)`)
- **THEN** `compose` is parsed as a valid identifier expression rather than a modifier keyword

#### Scenario: Named argument called compose
- **WHEN** a call passes a named argument called `compose` (`g(compose = 1)`) or a closure declares a parameter called `compose` (`{ compose -> compose }`)
- **THEN** `compose` is parsed as the argument name or parameter name, not as a modifier or an assignment

#### Scenario: consuming as an identifier
- **WHEN** parsing `fun consuming(consuming: Int): Int = consuming`, `fun f() { val consuming = 1; g(consuming = consuming) }` and `x.consuming()`
- **THEN** each `consuming` parses as a function, parameter, variable, argument or member name, not as a modifier

#### Scenario: escaping as an identifier
- **WHEN** parsing `fun escaping(escaping: Int): Int = escaping`, `fun f(x: escaping, y: escaping?) {}`, `fun g() { val escaping = 1; h(escaping = escaping) }` and `x.escaping()`
- **THEN** each `escaping` parses as a function, parameter, variable, argument, member or type name, and `fun f(g: escaping () -> Unit)` is `E2001`, since `escaping` is no longer a modifier

#### Scenario: external and intrinsic as identifiers
- **WHEN** parsing `fun external(intrinsic: Int): Int = intrinsic`, `fun f() { val external = 1; g(intrinsic = external) }` and `x.intrinsic()`
- **THEN** each `external` and `intrinsic` parses as a function, parameter, variable, argument or member name, not as a modifier

#### Scenario: context as an identifier
- **WHEN** parsing `fun context(context: Int): Int = context`, `fun f() { val context = 1; g(context = context); context(context) }`, `struct context { val x: Int }` and `x.context()`
- **THEN** each `context` parses as a function, parameter, variable, argument, callee, type or member name, not as a modifier

#### Scenario: attached and capture as identifiers
- **WHEN** parsing `fun attached(attached: Int): Int = attached`, `fun f(x: attached, capture: Int) {}`, `fun g() { val capture = 1; h(attached = capture) }` and `x.capture()`
- **THEN** each `attached` and `capture` parses as a function, parameter, variable, argument, member or type name, and `fun f(g: attached () -> Unit)` and `capture fun g()` are `E2001`, since neither is a modifier any more

#### Scenario: vararg as an identifier
- **WHEN** parsing `fun vararg(vararg: Int): Int = vararg`, `fun f(vararg vararg: Int) {}`, `fun g(x: vararg) {}`, `fun h() { val vararg = 1; k(vararg = vararg) }` and `x.vararg()`
- **THEN** each `vararg` parses as a function, parameter, variable, argument, member or type name, except the first `vararg` of `f`, which is the modifier of the parameter `vararg`

### Requirement: Braces Are Closures in Expression Position
A `{` in expression position MUST start a closure, with or without a parameter header. A `{` MUST start a block only in block position: a function body, an `if`/`else` or `when` branch, a `try`, `catch`, or `finally` body, or a statement in a block or closure. A closure without a `->` header MUST declare no parameters, and the syntax tree MUST record whether a closure has a header, so that the empty header `{ -> body }` stays distinct from no header. Every closure body MUST be a block.

#### Scenario: Trailing lambda without parameters is a closure
- **WHEN** parsing `Column { Item() }` and `Button(onClick = handler) { Text("Click") }`
- **THEN** each trailing argument is a closure with zero parameters, and its body block contains the call

#### Scenario: Brace argument and initializer are closures
- **WHEN** parsing `g({ 1 })`, `Button(onClick = { count = 1 })` and `val f = { 1 }`
- **THEN** each brace expression is a closure with zero parameters, not an eagerly evaluated block

#### Scenario: Single-expression closure body is a block
- **WHEN** parsing `run { x -> x + 1 }`
- **THEN** the closure has the parameter `x`, and its body is a block whose single statement is `x + 1`

#### Scenario: Braces in block position stay blocks
- **WHEN** parsing `if (c) { a() } else { b() }`, the `when` branch `0 -> { a() }`, and a statement-position `{ val t = 1 }` inside a function body
- **THEN** each brace group is a block, not a closure

#### Scenario: Expression-bodied function returning a closure
- **WHEN** parsing `fun f() = { 1 }`
- **THEN** the function body is a closure with zero parameters, as in Kotlin

#### Scenario: An empty parameter header is recorded
- **WHEN** parsing `run { -> 1 }`, `run { 1 }` and `run { -> }`
- **THEN** the first and third closures have a header declaring zero parameters, and the second has no header

#### Scenario: Try, catch and finally take blocks
- **WHEN** parsing `try { work() } catch (e: Exception) { recover() } finally { cleanup() }`
- **THEN** the braces of `try`, `catch`, and `finally` parse as blocks, not closures

### Requirement: Function Type Syntax
The type grammar MUST accept function types `(A, B) -> R`, including the zero-parameter form `() -> R`, optionally prefixed by `compose` to mark a composable function type. A function type MAY name a receiver before its parameter list, `T.(A, B) -> R`, and `mut` before the receiver marks it mutable, `mut T.(A) -> R`; `compose` comes before `mut`. `()` alone is the unit type, a single parenthesized type without an arrow is that type, and `->` is right-associative.

#### Scenario: Parameterless function type
- **WHEN** parsing `fun f(onClick: () -> Unit) { }`
- **THEN** the parameter type is a non-composable function type with no parameters returning `Unit`

#### Scenario: Composable function type
- **WHEN** parsing `fun Column(content: compose () -> Unit) { }` and `fun Row(item: compose (Int) -> Unit) { }`
- **THEN** each parameter type is a composable function type, and the exported ABI type string starts with `@Composable `, the spelling every type is printed in (`type-system`)

#### Scenario: Higher-order function type
- **WHEN** parsing `fun f(g: (Int) -> (Int) -> Int) { }`
- **THEN** the parameter type is a function from `Int` to a function from `Int` to `Int`

#### Scenario: Nullable function type needs parentheses
- **WHEN** parsing `fun f(a: (() -> Unit)?, b: () -> Unit?) { }`
- **THEN** `a` is a nullable function type, and `b` is a function type returning `Unit?`

#### Scenario: Function types with a receiver
- **WHEN** parsing `fun Column(content: compose ColumnScope.() -> Unit) { }`, `fun build(f: mut Builder.(String) -> Unit) { }`, `fun later(f: escaping compose mut Builder.() -> Unit) { }` and `fun g(h: Scope.() -> Scope.() -> Int) { }`
- **THEN** `content` is a composable function type with the shared receiver `ColumnScope` and no other parameters, `f` of `build` a function type with the mutable receiver `Builder` and one `String` parameter, `f` of `later` an escaping composable function type with the mutable receiver `Builder`, and `h` a function type with the receiver `Scope` returning a function type with the receiver `Scope`

### Requirement: Declarations in Statement Position Only
A local `val` or `var` declaration MUST appear only as a statement directly inside a block or closure body, and the parser MUST reject it anywhere else with `E2001`. That includes call arguments, operands, assigned values, conditions, returned values, expression function bodies, and unbraced `if`/`else`, `when` or loop bodies. A declaration's initializer MUST NOT be an assignment.

#### Scenario: Declaration as a call argument rejected
- **WHEN** parsing `fun f() { g(val z = 1) }`
- **THEN** the parser reports `E2001`, stating that a declaration is only allowed as a statement

#### Scenario: Declaration as an assigned value rejected
- **WHEN** parsing `fun f() { x = val y = 3 }`
- **THEN** the parser reports `E2001`

#### Scenario: Declaration as an unbraced branch body rejected
- **WHEN** parsing `fun f(c: Bool): Int {\nif (c) val x = 1\nreturn x\n}`
- **THEN** the parser reports `E2001` at `val`, so `x` cannot leak out of the conditional

#### Scenario: Declaration as an unbraced loop body rejected
- **WHEN** parsing `fun f(c: Bool) {\nwhile (c) val x = 1\n}`
- **THEN** the parser reports `E2001` at `val`

#### Scenario: Declaration in a braced branch accepted
- **WHEN** parsing `if (c) { val x = 1 }`
- **THEN** the declaration parses as a statement of the branch block

#### Scenario: Chained assignment through a declaration rejected
- **WHEN** parsing `fun f() { val a = b = c }` or the top-level `val a = b = c`
- **THEN** the parser reports `E2001` rejecting the chained assignment, as it does for `a = b = c`

### Requirement: Newline Before a Binary Operator Ends the Expression
Outside parentheses and brackets, a newline before a binary operator MUST end the current expression, unless the operator is `.`, `?.`, `&&`, `||` or `?:`. Inside `( )` and `[ ]`, newlines MUST NOT end an expression. A `{` opened inside them restores newline sensitivity until its matching `}`.

#### Scenario: Leading minus starts a new statement
- **WHEN** parsing `fun f() {\nval a = b\n-1\n}` and `fun f() {\nif (c) { foo() }\n-1\n}`
- **THEN** each body has two statements, and the second is `-1`

#### Scenario: Leading minus starts a new when branch
- **WHEN** parsing `when (x) {\n0 -> a\n-1 -> b\nelse -> c\n}`
- **THEN** the `when` has three branches with patterns `0`, `-1` and `else`

#### Scenario: Continuation operators join lines
- **WHEN** parsing `val ok = a\n&& b` and `val n = user\n?.name\n?: "anon"`
- **THEN** the operators continue the expression from the previous line

#### Scenario: Newlines inside parentheses and brackets are ignored
- **WHEN** parsing `g(a\n- 1)` and `xs[i\n+ 1]`
- **THEN** the argument is `a - 1` and the index is `i + 1`

#### Scenario: Braces inside parentheses restore newline sensitivity
- **WHEN** parsing `g({ a\n-1 })`
- **THEN** the closure body has two statements, `a` and `-1`

#### Scenario: Leading parenthesis keeps its existing rule
- **WHEN** parsing `cleanup()\n(1 + 2).toString()`
- **THEN** `(1 + 2).toString()` is a separate statement, as before

### Requirement: Separators Between Statements and Members
Two statements in a block or closure body MUST be separated by a newline or `;`. Two struct fields, enum variants or `when` branches MUST be separated by a newline, `,` or `;`. The parser MUST reject a missing separator with `E2001`.

#### Scenario: Statements on one line need a separator
- **WHEN** parsing `fun f() { val a = 1 val b = 2 }`
- **THEN** the parser reports `E2001` asking for a newline or `;` between statements

#### Scenario: Semicolon separates statements on one line
- **WHEN** parsing `fun f() { val a = 1; val b = 2 }`
- **THEN** the body has two statements

#### Scenario: Struct fields and enum variants on one line need a separator
- **WHEN** parsing `struct P { val x: Int val y: Int }` or `enum E { A B }`
- **THEN** the parser reports `E2001`, while `struct P { val x: Int, val y: Int }` and `enum E { A, B }` parse

#### Scenario: When branches on one line need a separator
- **WHEN** parsing `when (x) { 0 -> a 1 -> b }`
- **THEN** the parser reports `E2001`, while `when (x) { 0 -> a, 1 -> b }` parses

### Requirement: Blocks Hold Statements and an Optional Tail
A block or closure body MUST parse into a sequence of statements followed by an optional tail expression, which gives the block its value. The tail MUST be the block's last item when that item is an expression; a block ending in a declaration, an assignment or a loop, and an empty block, have no tail. A `;` after the last expression does not change this.

#### Scenario: Block ending in an expression
- **WHEN** parsing `fun f(): Int { val a = 1; a + 1 }`
- **THEN** the body has one statement, `val a = 1`, and the tail `a + 1`

#### Scenario: Block ending in an assignment
- **WHEN** parsing `fun f() { var x = 0; x = 1 }`
- **THEN** the body has two statements and no tail

#### Scenario: Trailing semicolon keeps the tail
- **WHEN** parsing `fun f(): Int { 1; }`
- **THEN** the body has no statements and the tail `1`

### Requirement: Assignment Is a Statement
An assignment, with `=` or a compound operator such as `+=`, MUST be a statement, never an expression. It MAY appear as a statement in a block or closure body, or as the unbraced body of an `if`/`else` branch, a `when` branch, or a `while` or `for` loop, where it forms a block with no tail. Anywhere else the parser MUST report `E2001`.

#### Scenario: Assignments as unbraced branch bodies
- **WHEN** parsing `if (c) x = 1 else x = 2` and `when (n) { 0 -> x = 3, else -> x = 4 }` inside a function body
- **THEN** each branch body is a block holding the assignment, with no tail

#### Scenario: Parenthesized assignment as a value rejected
- **WHEN** parsing `fun f() { var x = 0; val y = (x = 1) }` or `fun f() { var x = 0; g((x = 1)) }`
- **THEN** the parser reports `E2001`, while `g(x = 1)` still parses as a named argument

### Requirement: Compound Assignment
A statement MAY be a compound assignment `target op= value`, where `op=` is one of `+=`, `-=`, `*=`, `/=` and `%=`, each a single token. Its target MUST be one that `=` accepts: a variable, a `.` field access, an index expression or a write through `*`. Any other target, a chained assignment, and a compound operator in expression position MUST be rejected with `E2001`. A newline before the operator MUST end the previous expression.

#### Scenario: Compound assignment statements
- **WHEN** parsing the statements `x += 1`, `x -= 1`, `x *= 2`, `x /= 2`, `x %= 2`, `u.count += 1`, `xs[i] += 1`, `*r += 1` and `count += 1` inside a function body
- **THEN** each parses as a compound assignment of its operator, with the written target and the value as its right-hand side

#### Scenario: Compound value binds looser than every operator
- **WHEN** parsing `x += a ?: b * c` and `*r.n += 1`
- **THEN** the value of the first is the whole expression `a ?: (b * c)`, and the target of the second is `*` applied to `r.n`

#### Scenario: Compound assignment in an unbraced body
- **WHEN** parsing `if (c) x += 1 else x -= 1`, the `when` branch `0 -> x += 1` and `while (c) x *= 2`
- **THEN** each body is a block holding the compound assignment, with no tail

#### Scenario: Invalid compound assignment target rejected
- **WHEN** parsing `a + b += 1`, `1 += 2`, `g() += 1` or `a?.b += 1`
- **THEN** the parser reports `E2001` at the target, as it does for `=`

#### Scenario: Compound assignment as a value rejected
- **WHEN** parsing `fun f() { var x = 0; val y = (x += 1) }`, `fun f() { var x = 0; g(x += 1) }`, `fun f() { var x = 0; val y = x += 1 }` or `fun f() { var a = 0; var b = 0; a += b += 1 }`
- **THEN** the parser reports `E2001` at the `+=` inside the parentheses, in the argument, after `val y = x`, and at the second `+=`, saying that an assignment is a statement or that chained assignments are not allowed

#### Scenario: A newline before a compound operator ends the expression
- **WHEN** parsing `fun f() {\nvar x = 0\nx\n+= 1\n}`
- **THEN** the parser reports `E2001` at `+=`, because the statement `x` ends at the newline and no expression starts with `+=`

#### Scenario: Compound operators are single tokens
- **WHEN** tokenizing `a+=b`, `a-=b`, `a*=b`, `a/=b` and `a%=b`, and `a = -b`, `a->b`, `a == b` and `a /* c */ = b`
- **THEN** each of the first five yields an identifier, one compound operator token and an identifier, and the others keep their existing tokens

### Requirement: Half-Open Range Operator
The lexer MUST read `..<` as one token, and the parser MUST give it the precedence of `..`. `a..<b` denotes the range from `a` up to but excluding `b`. A newline before `..<` ends the expression, as for `..`.

#### Scenario: Half-open range tokens
- **WHEN** tokenizing `4..<10`
- **THEN** the tokenizer emits `Int(4)`, `DotDotLess` and `Int(10)`, while `4..10` still emits `Int(4)`, `DotDot` and `Int(10)`

#### Scenario: Half-open range precedence
- **WHEN** parsing `0..<n - 1`
- **THEN** arithmetic binds tighter than the range: `(0 ..< (n - 1))`

#### Scenario: Half-open range in a when pattern
- **WHEN** parsing `when (x) { in 0..<10 -> "small", else -> "large" }`
- **THEN** the first branch's pattern is an `in` range that excludes its end

### Requirement: Reserved Loop Keywords
`while`, `do`, `for`, `break` and `continue` MUST be reserved keywords. Using one as an identifier (a variable, parameter, function, field or named argument) MUST be rejected with `E2001`.

#### Scenario: Loop keyword as a variable name rejected
- **WHEN** parsing `fun f() { val for = 1 }`
- **THEN** the parser reports `E2001`

### Requirement: Copy and Clone Markers on Struct and Enum Declarations
A struct or enum declaration MUST accept an optional marker, `: Copy` or `: Clone`, in Kotlin supertype position: after the name and type parameters, after a shorthand struct's parameter list, and before the body. Exactly one of the names `Copy` and `Clone` MUST follow the colon; anything else MUST be rejected with `E2001`. Both names stay ordinary identifiers everywhere else.

#### Scenario: Markers on a block struct and an enum
- **WHEN** parsing `struct Point : Copy { val x: Int, val y: Int }`, `struct User : Clone { val name: String }` and `enum Color : Copy { Red, Green }`
- **THEN** the declarations parse, marked `Copy`, `Clone` and `Copy` respectively

#### Scenario: Marker after type parameters and a shorthand parameter list
- **WHEN** parsing `struct Tagged<T> : Copy { val id: Int }` and `struct Name(val v: String) : Clone`
- **THEN** both declarations parse with their markers

#### Scenario: Declaration without a marker
- **WHEN** parsing `struct Point { val x: Int }`
- **THEN** the declaration parses with no marker

#### Scenario: Other names after the colon rejected
- **WHEN** parsing `struct P : Eq { val x: Int }`, `struct P : Copy, Clone { val x: Int }`, `struct P : Copy, Copy { val x: Int }` or `struct P : { val x: Int }`
- **THEN** the parser reports `E2001`, saying that exactly one of `Copy` and `Clone` may follow `:` in a struct or enum declaration, and that `Copy` already implies `Clone`

#### Scenario: Marker in the wrong place rejected
- **WHEN** parsing `struct P : Copy <T> { val x: T }` or `struct Id : Copy (val v: Int)`
- **THEN** the parser reports `E2001`

#### Scenario: Marker names remain identifiers
- **WHEN** parsing `fun f(Copy: Int, Clone: Int): Int = Copy + Clone` and `struct Clone { val x: Int }`
- **THEN** both declarations parse

### Requirement: Writing Through a Reference
An assignment target MAY start with one or more prefix `*` operators followed by an operand parsed at prefix precedence, so postfix operators bind tighter (`*r.x = 1` is `*(r.x) = 1`). A `*` that starts any other expression, except a spread argument ("Spread Arguments"), MUST be rejected with `E2001`, with a message saying that `*` is only allowed on the left of `=` and that reads through references are implicit. A newline before `*` MUST end the previous expression.

#### Scenario: Write-through statement
- **WHEN** parsing the statements `*r = 5`, `**rr = 0` and `*pick(&mut a, &mut b) = 1`
- **THEN** each parses as an assignment whose target is `r`, `rr` or the call, under one `*` per prefix operator written

#### Scenario: Postfix binds tighter than prefix star
- **WHEN** parsing `*r.x = 1`
- **THEN** the assignment target is `*` applied to `r.x`

#### Scenario: Prefix * is not a binary operator after a newline
- **WHEN** a statement `*r = 5` follows a line ending in an expression (`val a = b` then `*r = 5`)
- **THEN** it parses as a new statement, by the existing rule that a newline before a binary operator ends the expression

#### Scenario: Write-through in an unbraced branch or loop body
- **WHEN** parsing `if (c) *r = 1 else *r = 2`, the `when` branch `0 -> *r = 1` and `while (c) *r = 0`
- **THEN** each body is an assignment through `r`

#### Scenario: Prefix star outside an assignment target rejected
- **WHEN** a `*` starts an expression that is neither an assignment target nor an argument (`val x = *r`, `return *r`, `(*r).x = 1`, `g((*r))`, or the statement `*r` with no `=`)
- **THEN** the parser reports `E2001` at the `*`, saying that `*` writes through a reference only on the left of `=` and that reads through references are implicit

#### Scenario: Multiplication unchanged
- **WHEN** parsing `a * b` and `a *b` on one line
- **THEN** both parse as multiplication

### Requirement: Extension Function Declarations
A function declaration MAY name a receiver type before its name, `fun T.name(...)`, which declares an extension function on `T`. The receiver MUST be a single type name, optionally with type arguments (`fun <T> Box<T>.get()`, `fun Box<Int>.sum()`). A receiver that is one of the function's own type parameters, a `Heap<...>` or `Rc<...>` receiver, a `?`, a `&` or `&mut`, or a parenthesized or function type MUST be rejected with `E2001`, with a message saying what receivers may be.

#### Scenario: Extension declarations
- **WHEN** parsing `fun User.greet(): String = "Hi " + name`, `public fun Int.squared(): Int = this * this` and `public compose fun User.Avatar(): Unit { }`
- **THEN** each parses as a function named `greet`, `squared` or `Avatar` with the receiver type `User`, `Int` or `User` and the shared receiver mode

#### Scenario: Receivers with type arguments
- **WHEN** parsing `fun <T> Box<T>.get(): &T = &v` and `fun Box<Int>.sum(): Int = v`
- **THEN** each parses as an extension whose receiver type is `Box<T>` or `Box<Int>`

#### Scenario: Receiver with type arguments rejected
- **WHEN** parsing `fun Heap<User>.size(): Int = 0`
- **THEN** the parser reports `E2001`, saying that calls look through `Heap`, so the extension is declared on its contents (`fun User.size()`)

#### Scenario: Type-parameter receiver rejected
- **WHEN** parsing `fun <T> T.also(): T = this`
- **THEN** the parser reports `E2001`, saying that a bare type parameter cannot be a receiver

#### Scenario: Nullable or borrowed receiver rejected
- **WHEN** parsing `fun User?.greet(): String = "x"`, `fun &User.greet(): String = "x"` or `fun &mut User.rename() { }`
- **THEN** the parser reports `E2001`; for `User?` the message says to declare the extension on `User` and call it with `?.`, and for `&` it says that the receiver mode (`fun`, `mut fun`, `consuming fun`) decides how the receiver is borrowed

#### Scenario: Qualified receiver rejected
- **WHEN** parsing `fun models.User.greet(): String = "x"`
- **THEN** the parser reports `E2001`, since type names are not qualified

#### Scenario: A share is no receiver
- **WHEN** a file declares `struct Todo { val n: Int }` and `fun Rc<Todo>.twice(): Int = n * 2`
- **THEN** the parser emits `E2001`, saying that calls look through `Rc`, so the extension is declared on its contents

### Requirement: Receiver Mode Modifiers
`mut` or `consuming` MAY appear directly before `fun` in a declaration that has a receiver, after any visibility, `external`, `intrinsic` and `compose` modifiers, to declare the receiver mode. On a declaration without a receiver, before a visibility, `external`, `intrinsic` or `compose` modifier, or twice, they MUST be rejected with `E2001`.

#### Scenario: Mutating and consuming extensions
- **WHEN** parsing `mut fun User.rename(n: String) { name = n }`, `public consuming fun User.toAccount(): Account = Account(this)` and `package compose mut fun Counter.Increment(): Unit { }`
- **THEN** the declarations parse with the receiver modes mutable, consuming and mutable

#### Scenario: Receiver modifier without a receiver rejected
- **WHEN** parsing `mut fun f() { }` or `consuming fun g(): Int = 1`
- **THEN** the parser reports `E2001`, saying that `mut` and `consuming` modify the receiver of an extension function (`mut fun T.name()`)

#### Scenario: Modifiers in the wrong order rejected
- **WHEN** parsing `mut public fun User.a() { }`, `consuming compose fun User.b() { }` or `mut consuming fun User.c() { }`
- **THEN** the parser reports `E2001`

### Requirement: The this Expression
`this` MUST parse as an expression atom wherever an expression may start, with postfix operators applying to it (`this.name`, `this.greet()`, `&this`). `this` MUST stay a reserved keyword that cannot name a variable, parameter, function, field or named argument.

#### Scenario: this in expressions
- **WHEN** parsing the function bodies `this * this`, `this.name`, `this.greet()` and `use(&this)`
- **THEN** each parses, with `this` as the operand, the target of the member access or call, or the operand of `&`

#### Scenario: this as a name rejected
- **WHEN** parsing `fun f() { val this = 1 }` or `fun g(this: Int) { }`
- **THEN** the parser reports `E2001`

### Requirement: Type Parameter Lists
A function MUST declare its type parameters between `fun` and its name or receiver (`fun <T> id(x: T)`), and a struct, enum, class or interface after its name. A list MUST hold one or more names, optionally with a trailing comma. A class's or interface's MAY be marked `out` or `in`; a function's, class's or interface's MAY have one bound, a type. Type parameters after a function's name, an empty list, a second bound, variance on a function's, and a bound in a struct or enum MUST be `E2001`.

#### Scenario: Type parameter lists
- **WHEN** parsing `fun <T> id(x: T): T = x`, `public compose fun <T : Copy, U : Clone,> show(a: T, b: U) {}`, `mut fun <T> Box<T>.put(v: T) {}`, `struct Pair<A, B>(val a: A, val b: B)` and `enum Option<T> : Copy { Some(T), None }`
- **THEN** each declaration parses with its type parameters in order, `T` bounded by `Copy` and `U` by `Clone` in `show`

#### Scenario: Variance and bounds on classes, interfaces and functions
- **WHEN** parsing `class Box<out T : Any>(val value: T)`, `fun interface Comparator<in T> { fun compare(a: T, b: T): Int }`, `abstract class ViewModel<S>` and `fun <T : Comparable<T>> larger(a: T, b: T): T = a`
- **THEN** `Box` has the `out` type parameter `T` bounded by `Any`, `Comparator` the `in` type parameter `T`, `ViewModel` the invariant `S`, and `larger` the type parameter `T` bounded by `Comparable<T>`

#### Scenario: Type parameters after the function name rejected
- **WHEN** parsing `fun id<T>(x: T): T = x` or `fun User.f<T>(x: T) {}`
- **THEN** the parser reports `E2001`, saying that type parameters go before the name, as in `fun <T> id(...)`

#### Scenario: Malformed type parameter lists rejected
- **WHEN** parsing `fun <> f() {}`, `fun <T : A : B> f(x: T) {}`, `fun <out T> f(x: T) {}` or `struct Box<T : Copy>(val v: T)`
- **THEN** the parser reports `E2001`: a list needs a type parameter, a type parameter has one bound, variance is declared on a class's or an interface's type parameters, and struct and enum type parameters cannot be bounded yet

### Requirement: Explicit Type Arguments at Call Sites
After an identifier or a member name in an expression, `<` MUST start a type-argument list of the call when the tokens up to the matching `>` parse as types, the list closes with `>`, and the next token is a `(` or `{` on the same line. Otherwise `<` MUST be the comparison operator. In `g(a < b, c > (d))`, the type-argument reading MUST win.

#### Scenario: Type arguments on calls
- **WHEN** parsing `id<Int>(1)`, `Box<String?>(null)`, `remember<Int> { 0 }`, `s.map<Box<Int>> { n -> Box(n) }` and `u?.pick<Int>(1)`
- **THEN** each parses as a call with the written type arguments, and `Box<Box<Int>>` closes with two `>` tokens

#### Scenario: Comparisons stay comparisons
- **WHEN** parsing `a < b`, `if (i<n) f()`, `val m = a < b + 1` and `val k = a < b >= c`
- **THEN** the first three are comparisons, and the last is rejected with `E2001` as a chained comparison, because a list closed by the `>` of `>=` is not a type-argument list

#### Scenario: Comma-separated comparisons read as type arguments
- **WHEN** parsing `g(a < b, c > (d))`
- **THEN** the call `g` has one argument, the call `a<b, c>(d)`, while `g((a < b), c > (d))` has two comparison arguments

### Requirement: String Templates
A string literal MUST be a template when it holds a `$` followed by an ASCII letter or `_`, which begins a name part, or by `{`, which begins an expression part. A name part is the longest run of identifier characters after the `$`, and MUST be an identifier or `this`; another keyword after `$` MUST be rejected (`E2001`). Any other `$` MUST be the character `$`. A literal without parts MUST remain a plain string literal.

#### Scenario: Adjacent parts and this
- **WHEN** tokenizing `"$a$b"` and `"[$this]"`
- **THEN** the first holds the name parts `a` and `b` with no text between them, and the second the text `[`, the name part `this` and the text `]`

#### Scenario: A dollar sign that starts no part
- **WHEN** tokenizing `"$5, $ x, a$, $$y, $é"`
- **THEN** the result is a template whose text is `$5, $ x, a$, $` followed by the name part `y` and the text `, $é`; and tokenizing `"cost: $5"` gives a single plain string token holding `cost: $5`

#### Scenario: A keyword after a dollar sign rejected
- **WHEN** a file contains `val s = "$if"` or `val t = "$null"`
- **THEN** the lexer emits an `Error` token naming the keyword, and `prism check` reports `E2001`

### Requirement: Expression Parts Match Their Braces
An expression part MUST end at the `}` that matches its `${`: braces of the expression itself, such as those of closures, blocks and `when`, MUST be matched first, and braces inside nested string and char literals and comments MUST NOT count. An expression part MAY hold nested literals and templates, comments and newlines. The text between parts follows the rules of string literals: escapes are decoded and a raw newline is rejected.

#### Scenario: Braces and strings inside an expression part
- **WHEN** tokenizing `"${when (n) { 1 -> "}" else -> "$n {" }} done"`
- **THEN** the template has one expression part, holding the whole `when` with its nested literal `"}"` and nested template `"$n {"`, followed by the text ` done`

#### Scenario: Comment-collecting lexer inside templates
- **WHEN** tokenizing `"x ${a /* why */ + b} // not a comment"` in comment-collecting mode
- **THEN** the tokens are those of normal lexing, the block comment `/* why */` is collected, and the text ` // not a comment` is a text run, not a comment

### Requirement: Template Tokens
The lexer MUST emit a template as a flat run of tokens with their source spans: a template start (the opening quote), its text runs (never empty) and parts in source order, and a template end (the closing quote). A name part MUST be one token holding the name, and an expression part an opening token (`${`), the ordinary tokens of the expression and a closing token (its `}`). An unterminated template or expression part MUST yield an `Error` token without panicking.

#### Scenario: Template tokens
- **WHEN** tokenizing `"a $b ${c + d}!"`
- **THEN** the tokens are a template start, the text `a `, the name part `b`, the text ` `, an expression start, `c`, `+`, `d`, an expression end, the text `!` and a template end, followed by the end of the file

#### Scenario: Unterminated templates rejected
- **WHEN** a template's text reaches a newline (`val s = "a $b` followed by a newline), an expression part is still open at the end of the file (`val s = "${a` followed by a newline and the end of the file), or a nested template inside an expression part is unterminated
- **THEN** the lexer emits an `Error` token without panicking, and `prism check` reports `E2001`

### Requirement: Template Expressions
The parser MUST turn a template into a template expression holding its text runs and parts in source order. A name part MUST be the identifier (or `this`) it names, with the span of the name, so `"$x"` and `"${x}"` give the same tree. An expression part MUST hold exactly one expression, parsed with newlines insignificant as inside parentheses; an empty part or a statement MUST be rejected (`E2001`). A template is an atom that postfix operators apply to.

#### Scenario: Template expression tree
- **WHEN** parsing `val s = "Hi $name, ${a + b}!".length`
- **THEN** the initializer reads the member `length` of a template whose parts are the text `Hi `, the identifier `name`, the text `, `, the binary expression `a + b` and the text `!`

#### Scenario: Name and braced parts are the same expression
- **WHEN** parsing `val a = "$x"` and `val b = "${x}"`
- **THEN** both initializers are a template holding only the identifier `x`

#### Scenario: Newlines inside an expression part
- **WHEN** parsing `val s = "${a +\n    b}"`
- **THEN** the template's part is the binary expression `a + b`

#### Scenario: An empty or statement part rejected
- **WHEN** a file contains `val s = "${}"` or `val t = "${val x = 1}"`
- **THEN** `prism check` reports `E2001`

### Requirement: The Name it Is an Identifier
`it` MUST be an ordinary identifier, never a keyword: it MAY name a variable, parameter, closure parameter, function, field or argument, and a closure MAY declare a parameter named `it` in its header. The syntax tree MUST NOT add an implicit parameter to a closure; whether a closure has one is decided by the type checker.

#### Scenario: it as a declared name
- **WHEN** parsing `fun it(it: Int): Int = it`, `fun f() { val it = 1; g(it = it) }`, `x.it()` and `run { it -> it + 1 }`
- **THEN** each `it` parses as a function, parameter, variable, argument, member or closure parameter name, and the closure has the one declared parameter `it`

#### Scenario: A header-less closure has no parameters in the syntax tree
- **WHEN** parsing `xs.forEach { println(it) }`
- **THEN** the closure has no header and no parameters, and `it` in its body is an identifier expression

### Requirement: Library Declaration Modifiers
A top-level `fun` MAY carry `external` or `intrinsic`, and an extension property `intrinsic`. The modifier order MUST be visibility, then `external` or `intrinsic`, then `compose`, then the receiver mode. Such a declaration MUST have no body (`=` or a block), and one with both modifiers, or either twice, MUST be rejected with `E2001`. Which files may use them is the rule of `standard-library`.

#### Scenario: Library declarations parse
- **WHEN** parsing `private external fun prism_rt_exit(status: Int): Nothing`, `public intrinsic fun <T> print(value: &T)`, `public intrinsic mut fun <T> List<T>.add(element: T)` and `public intrinsic compose fun <T : Copy> remember(calculation: () -> T): T`
- **THEN** each parses as a body-less function declaration with its modifier, visibility and receiver mode

#### Scenario: A library declaration with a body rejected
- **WHEN** parsing `external fun f(): Int = 1` or `intrinsic fun g() { }`
- **THEN** the parser reports `E2001`, saying that an external or intrinsic declaration has no body

#### Scenario: Library modifiers in the wrong order rejected
- **WHEN** parsing `compose intrinsic fun A() { }`, `intrinsic public fun b(): Int`, `external intrinsic fun c(): Int` or `mut external fun Int.d()`
- **THEN** the parser reports `E2001`

### Requirement: Annotations
An annotation MUST be one token: `@` directly followed by a name, or by a use-site target, `:` and a name (`@file:JvmName`), then optionally an argument list in parentheses directly after the name, kept as written. Annotations MAY stand before a top-level declaration (before `context(...)`, the visibility and every modifier), a struct field, a parameter, a type, an expression, a local `val` or `var`, and a property's `get` or `set`. Which names exist is the rule of `standard-library`.

#### Scenario: Annotations before declarations
- **WHEN** parsing `@Keeper\npublic struct C { private val handle: Int }`, `@DrivesComposition public fun f(): Unit {}` and `@ExplicitGroupsComposable\npublic compose fun S(): Unit {}`
- **THEN** each parses as its declaration carrying the annotation named `Keeper`, `DrivesComposition` and `ExplicitGroupsComposable`, with its visibility and modifiers as written

#### Scenario: Annotations with arguments
- **WHEN** parsing `@OptIn(ExperimentalMaterial3Api::class)\nfun a() { }`, `@Suppress("UNUSED_PARAMETER", "unused") fun b(x: Int) { }`, `@Deprecated("Use c", ReplaceWith("c()")) fun old() { }` and `@Preview(showBackground = true, widthDp = 320)\nfun p() { }`
- **THEN** each declaration carries its annotation, whose arguments are the text between its parentheses, exactly as written

#### Scenario: An argument list directly follows the name
- **WHEN** parsing `fun f(content: @Composable () -> Unit) { }` and `@Suppress ("x") fun g() { }`
- **THEN** the first is the annotation `@Composable` before the function type `() -> Unit`, and the second is `E2001` at the `(`, which no declaration starts with

#### Scenario: Annotations on parameters, types, expressions and locals
- **WHEN** parsing `fun f(@Suppress("UNUSED_PARAMETER") x: Int, y: @Suppress("x") Int) { @Suppress("UNUSED_VARIABLE") val z = @Suppress("x") y + 1; g(@Suppress("x") z) }`
- **THEN** the parameter `x`, the type of `y`, the local `z`, the operand `y` (not the sum) and the argument `z` each carry their annotation

#### Scenario: Annotations on accessors
- **WHEN** parsing `val Int.twice: Int @Suppress("x") get() = this * 2` and `var Counter.count: Int\n    @Deprecated("old") get() = n\n    @Suppress("x") set(value) { n = value }`
- **THEN** each getter and setter carries its annotation

#### Scenario: Use-site targets
- **WHEN** parsing `@get:JvmName("twice") val Int.twice: Int get() = this * 2` and `struct S(@field:JvmField val n: Int)`
- **THEN** the annotations are named `JvmName` and `JvmField`, with the targets `get` and `field`

#### Scenario: File annotations
- **WHEN** parsing a file that starts with `@file:Suppress("unused")\n@file:JvmName("Utils")\npackage demo` and then declares `fun f() { }`
- **THEN** the file carries the two annotations, in order, and the function none

#### Scenario: Annotations nested in arguments to any depth
- **WHEN** lexing `@A(@B(1), 2) x`, and checking a file whose first declaration carries `@Suppress(@Suppress(... "x" ...))`, 100,000 annotations nested in one another's arguments
- **THEN** the first is the annotation `@A` with the arguments `@B(1), 2` and then `x`, and the second is one annotation that the file checks with: an annotation inside an argument list is part of the list's text, read without a level of the stack per annotation

### Requirement: Malformed Annotations Are Rejected
These MUST be rejected with `E2001`: an `@` not directly followed by a name; an argument list left open; a `@file:` annotation anywhere but at the start of the file; an annotation where none may stand. For one of the library's annotations (`standard-library`), so MUST arguments, a use-site target, and any place but before a top-level declaration or a struct field. For `@Composable`, so MUST arguments, a use-site target, and any place where it marks nothing ("Composable Annotation Placement").

#### Scenario: Malformed annotations rejected
- **WHEN** parsing `@ Keeper struct A(val n: Int)`, `@1 fun f() {}`, `@Keeper(1) struct B(val n: Int)` and `fun g() { @Keeper val x = 1 }`
- **THEN** the parser reports `E2001` for each: an annotation is `@` followed by a name, and `@Keeper` takes no arguments and stands before a top-level declaration

#### Scenario: Malformed arguments and file annotations rejected
- **WHEN** parsing `@Suppress("x" fun f() { }`, a file `package demo\n@file:Suppress("x")\nfun g() { }`, and `fun h() { val x = 1 @Suppress("x") }`
- **THEN** the parser reports `E2001` for each: the argument list is not closed, a `@file:` annotation comes first in its file, and an annotation annotates what follows it, here nothing

#### Scenario: An error inside an argument list is reported where it is
- **WHEN** parsing `@Suppress(\n    "unused",\n    "open\n)\nfun f() { }`, whose second string is not closed
- **THEN** the parser reports `E2001` at the opening quote of that string, with the message of an unterminated string, and not at the annotation two lines above

### Requirement: Function Bodies Are Required
A `fun` declaration without `external` or `intrinsic` MUST have a body, an `=` expression or a block. Without one the parser MUST report `E2001`, saying that a function needs a body.

#### Scenario: A function without a body rejected
- **WHEN** parsing `fun a(): Int` followed by a newline and `fun b() {}`
- **THEN** the parser reports `E2001` at the end of `a`'s signature

### Requirement: Intrinsic Extension Properties
`intrinsic val`, optionally after a visibility modifier, MUST declare an extension property: an optional type parameter list, a receiver type, `.`, the property name, `:` and its type (`public intrinsic val <T> List<T>.size: Int`), with no initializer and no getter. An intrinsic property with an initializer or a getter MUST be rejected with `E2001`. A `val` declaration with a receiver and without `intrinsic` is an extension property with a getter ("Extension Property Getters").

#### Scenario: Intrinsic properties parse
- **WHEN** parsing `public intrinsic val String.length: Int` and `public intrinsic val <T> List<T>.size: Int`
- **THEN** each parses as an extension property with its receiver type, name and type

#### Scenario: Extension properties outside the library form rejected
- **WHEN** parsing `val String.twice: Int = 2`, `intrinsic val String.a: Int = 1` or `intrinsic val String.b: Int get() = 1`
- **THEN** the parser reports `E2001`

### Requirement: Receivers of Function Types
The receiver of a function type MUST be a single type name, optionally with type arguments, and MAY be a type parameter in scope. A nullable, `&` or `&mut`, parenthesized, function, `Heap<...>` or `Rc<...>` receiver MUST be rejected with `E2001`, with the message an extension receiver of that form gets, and `consuming` before a receiver MUST be rejected with `E2001`, saying that a function type's receiver is shared or `mut`.

#### Scenario: Receiver forms
- **WHEN** parsing `fun <T> with(receiver: &T, block: T.() -> Unit) { }`, `fun f(a: List<Int>.(Int) -> Bool) { }` and `fun g(h: (ColumnScope.() -> Unit)?) { }`
- **THEN** the receivers are the type parameter `T` and `List<Int>`, and `h` is a nullable function type whose receiver is `ColumnScope`

#### Scenario: Unsupported receivers rejected
- **WHEN** parsing `fun f(a: User?.() -> Unit) { }`, `fun g(a: &User.() -> Unit) { }`, `fun h(a: Heap<User>.() -> Unit) { }` or `fun k(a: consuming User.() -> Unit) { }`
- **THEN** the parser reports `E2001` for each

### Requirement: Context Parameter Declarations
A top-level function declaration MAY start with one context parameter, `context(name: Type)`, before its visibility and every other modifier. The type MUST follow the rules of an extension receiver and MUST NOT mention the declaration's own type parameters. A second context parameter, an empty `context()`, a context parameter without a name or type, and `context(...)` before a struct, enum or `val` declaration or before an `external` or `intrinsic` function MUST be rejected with `E2001`.

#### Scenario: Context parameter declarations
- **WHEN** parsing `context(scope: RowScope) public fun Modifier.weight(weight: Double, fill: Bool = true): Modifier = this`, `context(scope: ColumnScope) compose fun Divider() { }` and `context(s: RowScope) fun <T> Box<T>.cell(): Int = 1`
- **THEN** each parses as a function with the context parameter `scope` of type `RowScope`, `scope` of type `ColumnScope` or `s` of type `RowScope`, with its visibility, `compose` flag and receiver as written

#### Scenario: Invalid context parameters rejected
- **WHEN** parsing `context(a: RowScope, b: ColumnScope) fun f() { }`, `context() fun g() { }`, `context(RowScope) fun h() { }`, `context(s: RowScope) struct S { }`, `context(s: RowScope) val v = 1`, `context(s: RowScope) private external fun e(): Int`, `public context(s: RowScope) fun m() { }` or `context(s: Box<T>) fun <T> k() { }`
- **THEN** the parser reports `E2001` for each

### Requirement: The operator Modifier
A function declaration MAY carry `operator` after its visibility and any `external` or `intrinsic` modifier, and before `compose` and the receiver mode (`public operator mut fun Bag.get(...)`). `operator` twice or in another position MUST be rejected with `E2001`. `operator` MUST be a contextual modifier only there, directly before `compose`, `mut`, `consuming` or `fun`, and a name elsewhere.

#### Scenario: Operator declarations parse
- **WHEN** parsing `operator fun Vector2.plus(other: Vector2): Vector2 = other`, `public operator mut fun Bag.get(index: Int): &mut Item = &mut items[index]`, `operator consuming fun Text.plus(other: &Text): Text = this` and `public intrinsic operator fun <T> List<T>.contains(element: &T): Bool`
- **THEN** each parses as a function marked `operator`, with its visibility, library modifier and receiver mode as written

#### Scenario: Operator modifiers in the wrong order rejected
- **WHEN** parsing `operator public fun P.plus(o: P): P = o`, `mut operator fun P.minus(o: P): P = o`, `operator operator fun P.times(o: P): P = o` and `operator intrinsic fun P.div(o: P): P`
- **THEN** the parser reports `E2001` for each

#### Scenario: operator as an identifier
- **WHEN** parsing `fun operator(operator: Int): Int = operator`, `fun f() { val operator = 1; g(operator = operator) }` and `x.operator()`
- **THEN** each `operator` parses as a function, parameter, variable, argument or member name, not as a modifier

### Requirement: Membership Operators
`a in b` and `a !in b` MUST parse as binary expressions, binding looser than `?:` and tighter than the comparison operators, and MUST be non-associative: an operand of a membership operator MUST NOT itself be an unparenthesized membership test (`E2001`). The lexer MUST read `!in` as one token when the character after `in` cannot continue an identifier. A newline before `in` or `!in` MUST end the expression.

#### Scenario: Membership precedence
- **WHEN** parsing `x in xs == true`, `a ?: b in xs`, `n in 0..<k + 1` and `!(x in xs)`
- **THEN** they parse as `((x in xs) == true)`, `((a ?: b) in xs)`, `(n in (0 ..< (k + 1)))` and the negation of `(x in xs)`

#### Scenario: Not-in tokens
- **WHEN** tokenizing `x !in xs`, `x!in xs` and `!inside`
- **THEN** the first two yield an identifier, one `!in` token and an identifier, and the third yields `!` and the identifier `inside`

#### Scenario: Chained membership rejected
- **WHEN** parsing `a in b in c` and `a !in b in c`
- **THEN** the parser reports `E2001` at the second operator, while `(a in b) in c` parses

#### Scenario: Loops and patterns keep their in
- **WHEN** parsing `for (x in xs) {}` and `when (n) { in 0..<10 -> 1; else -> 2 }`
- **THEN** each parses as before: a loop over `xs` and an `in` range pattern

### Requirement: Index Lists
An index expression MUST hold one or more comma-separated index expressions, `a[i]` or `a[i, j]`, with an optional trailing comma. `a[]` MUST be rejected with `E2001`. An index list is valid wherever an index expression is, as an assignment or compound assignment target included.

#### Scenario: Several indices
- **WHEN** parsing `m[1, 2]`, `m[r, c] = 0.0`, `m[i, i + 1] += 1.0` and `grid[0][1]`
- **THEN** the first three are index expressions of `m` with two indices, used as a value, an assignment target and a compound assignment target, and the last is an index of an index

#### Scenario: An empty index list rejected
- **WHEN** parsing `fun f(m: M): Int = m[]`
- **THEN** the parser reports `E2001` at `]`

### Requirement: Vararg Parameter Modifier
A parameter of a `fun` declaration MAY be written with `vararg` before its name (`vararg elements: T`), the written type being the element type. A second `vararg` parameter in one declaration, a default value on one, and `vararg` on a struct's constructor field, a closure parameter, a context parameter or a parameter in a function type MUST each be rejected with `E2001`.

#### Scenario: Vararg parameters
- **WHEN** parsing `fun sum(vararg xs: Int): Int = 0`, `public fun <T> listOf(vararg elements: T): List<T> = elements`, `fun Builder.items(vararg names: String, separator: String = ", ") {}` and `compose fun Row(vararg labels: String) {}`
- **THEN** `xs`, `elements`, `names` and `labels` are vararg parameters with the element types `Int`, `T`, `String` and `String`, and `separator` is an ordinary parameter after the vararg

#### Scenario: Misplaced vararg rejected
- **WHEN** parsing `fun a(vararg x: Int, vararg y: Int) {}`, `fun b(vararg x: Int = 1) {}`, `struct S(vararg xs: Int)`, `fun d(f: (vararg Int) -> Unit) {}` or `fun e() { val g = { vararg x -> x } }`
- **THEN** the parser reports `E2001` for each, the first saying that a function has at most one vararg parameter and the second that a vararg's default is the empty list

### Requirement: Spread Arguments
An argument of a call MAY start with `*`, after its name when it is named, marking a spread argument whose expression follows (`sum(*numbers)`, `listOf(elements = *xs)`, `f(1, *a.items())`). Which spreads a call accepts is the rule of `vararg-parameters`. A `*` after an expression in an argument MUST stay multiplication.

#### Scenario: Spread arguments parse
- **WHEN** parsing `sum(*numbers)`, `listOf(elements = *xs)`, `f(1, *a.items())` and `f(a * b, a *b)`
- **THEN** the first three have one spread argument each, of the expressions `numbers`, `xs` and `a.items()`, and the last has two multiplications as arguments

### Requirement: Extension Property Getters
A `val` declaration with a receiver and without `intrinsic` MUST declare an extension property with a getter: an optional visibility, `val`, an optional type parameter list, a receiver type, `.`, the name, `:` and its type, then `get`, `(`, `)` and either `=` with an expression or a block. The getter MAY follow the type on the same line or after newlines (`public val Int.dp: Dp get() = Dp(this)`). `get` MUST be a keyword only there, and a name everywhere else.

#### Scenario: Extension property getters parse
- **WHEN** parsing `public val Int.dp: Dp get() = Dp(this)`, `val <T> List<T>.second: &T` followed by a newline and `get() = &this[1]`, and `private val Box.area: Int get() { return w * h }`
- **THEN** each parses as an extension property with its visibility, type parameters, receiver type, name, type and getter body, the second with an expression body and the third with a block body

#### Scenario: get as an identifier
- **WHEN** parsing `fun get(get: Int): Int = get`, `val get = 1`, `fun f(b: Bag) { b.get(0); val x = get }` and `struct S { val get: Int }`
- **THEN** each `get` parses as a function, parameter, variable, member, field or callee name

### Requirement: Extension Property Declarations Are Restricted
An extension property without `intrinsic` MUST have a getter and MUST NOT have an initializer; a `var` one MUST have a setter after its getter, and a `val` one MUST NOT have a setter. A `var` property MUST NOT have a `&mut` type. `compose` or a receiver mode before it, a type parameter not occurring in its receiver type, and a `Heap<...>`, `Rc<...>` or type-parameter receiver (as for functions) MUST be rejected. Each violation MUST be `E2001`, an initializer's with help suggesting `get() =`.

#### Scenario: Extension properties without a getter rejected
- **WHEN** parsing `val String.twice: Int` followed by a newline and `fun f() {}`, `val Int.half: Int = 2`, `var Int.twice: Int get() = 2`, `compose val Int.x: Int get() = 1`, and `val <T, R> List<T>.other: Int get() = 0`
- **THEN** the parser reports `E2001` for each, the first saying that an extension property has no stored value, the second with help suggesting `get() = 2`, the third saying that a `var` property declares a setter (`set(value) { ... }`), and the last saying that `R` does not occur in the receiver type

#### Scenario: Misplaced setters rejected
- **WHEN** parsing `val Int.twice: Int get() = 2 set(v) { }`, `var Int.twice: Int set(v) { } get() = 2`, `var Int.twice: Int get() = 2 set(v) { } set(w) { }` and `var Box.r: &mut Int get() = &mut n set(v) { }`
- **THEN** the parser reports `E2001` for each

#### Scenario: Property receivers follow extension receivers
- **WHEN** parsing `val Heap<User>.size: Int get() = 0` and `val <T> T.me: Int get() = 1`
- **THEN** the parser reports `E2001` for each, the first saying that reads look through `Heap`, so the property is declared on its contents, and the second that a bare type parameter cannot be a receiver

### Requirement: Struct Field Default Values
A struct field declaration MUST accept an optional default value after its type: `=` followed by an expression (`val count: Int = 0`, `private var title: String = ""`), on one line with other fields or on its own line. A default MUST NOT be written on an enum payload, and a field without a type annotation MUST still be rejected. Each violation MUST be `E2001`.

#### Scenario: Field defaults parse
- **WHEN** parsing `struct Model { val count: Int = 0, var title: String = "untitled" }` and a struct whose body puts `private val id: Int = nextId()` and `val done: MutableState<Bool> = mutableStateOf(false)` on lines of their own
- **THEN** each field parses with its visibility, mutability, name, type and default expression, and the fields keep their order

#### Scenario: Defaults on payloads and untyped fields rejected
- **WHEN** parsing `enum E { A(n: Int = 1) }` and `struct S { val n = 1 }`
- **THEN** the parser reports `E2001` for each

### Requirement: Extension Property Setters
A `var` declaration with a receiver and without `intrinsic` MUST declare a writable extension property: the header of an extension property with a getter (syntax, "Extension Property Getters") after `var`, then its getter, then `set`, `(`, a parameter name optionally followed by `:` and its type, `)`, and either `=` with an expression or a block. The setter MAY follow the getter on the same line or after newlines. `set` MUST be a keyword only there, and a name everywhere else.

#### Scenario: Writable properties parse
- **WHEN** parsing `var Counter.count: Int get() = n set(value) { n = value }` and `public var <T> Box<T>.value: &T` followed by newlines, `get() = &stored` and `set(value: T) { stored = value }`
- **THEN** each parses as a writable extension property with its getter and a setter whose parameter is `value`, the second with the parameter type `T`

#### Scenario: set as an identifier
- **WHEN** parsing `fun set(set: Int): Int = set` and `struct S { val set: Int }`
- **THEN** each `set` parses as a function, parameter or field name

### Requirement: Composable Annotation Placement
`@Composable` MUST mark what follows it as composable, as the `compose` modifier or prefix does, in four places: before a function declaration; before a function type, its receiver included, or a parenthesized nullable function type (`@Composable (() -> Unit)?`), after `escaping`; before a lambda; and before a `val` extension property's `get`. Anywhere else, with arguments, or together with `compose`, it MUST be rejected with `E2001`.

#### Scenario: Composable function types by annotation
- **WHEN** parsing `fun Column(content: @Composable ColumnScope.() -> Unit) { }`, `fun Button(onClick: () -> Unit, content: @Composable RowScope.() -> Unit) { }`, `fun Field(label: @Composable (() -> Unit)? = null) { }`, `fun later(f: escaping @Composable () -> Unit) { }` and `fun slot(s: (@Composable () -> Unit)?) { }`
- **THEN** each of these parameter types is the composable function type the `compose` prefix gives, with its receiver, and nullable where written

#### Scenario: Composable lambdas and getters by annotation
- **WHEN** parsing `val content = @Composable { Item() }` in a function body and `val Theme.accent: Int\n    @Composable get() = base`
- **THEN** the lambda and the getter are marked composable

#### Scenario: Misplaced composable annotation rejected
- **WHEN** parsing `@Composable struct A(val n: Int)`, `@Composable val x = 1`, `fun f(@Composable x: Int) { }`, `fun g(x: @Composable Int) { }`, `fun h(x: @Composable compose () -> Unit) { }`, `@Composable("x") fun i() { }`, `fun j() { val n = @Composable 1 }` and `var Counter.count: Int @Composable get() = n set(value) { n = value }`
- **THEN** the parser reports `E2001` for each, saying what `@Composable` marks

### Requirement: Increment and Decrement Operators
`++` and `--` MUST be single tokens and expressions, prefix (`++x`) or postfix (`x++`), whose operand is one that `=` accepts as a target: a variable, a `.` field access or an index expression. Any other operand MUST be rejected with `E2001`. A postfix operator MUST be on its operand's line: after a newline, `++` or `--` starts a prefix expression. A double negation or the subtraction of a negation MUST be written with a space or parentheses.

#### Scenario: Increment and decrement parse
- **WHEN** parsing the statements `x++`, `x--`, `++x`, `--x`, `u.count++`, `xs[i]--` and `++this.n`, the argument of `f(id++)`, and the unbraced bodies of `while (c) pos++` and `if (c) n++ else n--`
- **THEN** each is an increment or a decrement of its operand, prefix or postfix as written

#### Scenario: Postfix binds tighter than prefix and binary operators
- **WHEN** parsing `-x++`, `a + b++` and `!done && n-- > 0`
- **THEN** the operators apply to `x`, `b` and `n` alone

#### Scenario: A newline before an increment starts a prefix expression
- **WHEN** parsing `fun f() {\nvar x = 0\nvar y = 0\nx\n++y\n}`
- **THEN** the body holds the statement `x` and then the prefix increment of `y`

#### Scenario: Invalid increment operand rejected
- **WHEN** parsing `1++`, `g()++`, `(a + b)--`, `++1`, `a?.b++` or `x++ ++`
- **THEN** the parser reports `E2001` at the operand, as it does for an invalid target of `=`

#### Scenario: Double minus needs a space
- **WHEN** parsing `fun f(a: Int, b: Int): Int = a--b`, `fun g(a: Int, b: Int): Int = a - -b` and `fun h(x: Int): Int = -(-x)`
- **THEN** the parser reports `E2001` in `f`, where `a--` is a decrement that `b` cannot follow, and accepts `g` and `h`

### Requirement: Const Value Declarations
A top-level `val` MAY be marked `const`, written after its visibility and directly before `val` (`private const val Me = "You"`). `const` MUST be a contextual modifier, a name everywhere else, and MUST be rejected with `E2001` before anything but a top-level `val` that is no extension property. What a constant may hold is the rule of `type-system`.

#### Scenario: Const values parse
- **WHEN** parsing `private const val Me = "You"`, `const val MaxNameLength = 30` and `public const val Ratio: Double = 1.5`
- **THEN** each parses as a top-level `val` marked constant, with its visibility, type and initializer as written

#### Scenario: const as an identifier
- **WHEN** parsing `fun const(const: Int): Int = const`, `fun f() { val const = 1; g(const = const) }` and `x.const()`
- **THEN** each `const` parses as a function, parameter, variable, argument or member name, not as a modifier

#### Scenario: const on another declaration rejected
- **WHEN** parsing `const fun f() { }`, `const struct S(val n: Int)`, `const val Int.twice: Int get() = this * 2`, `const private val A = 1` or `fun g() { const val x = 1 }`
- **THEN** the parser reports `E2001` for each

### Requirement: Type Tests and Casts Are Infix Operators
After an operand, on the operand's line, the identifier `is` or the token `!is`, followed by a type, MUST parse as a type test, and the identifier `as`, or `as` directly followed by `?`, followed by a type, as a cast or a safe cast. `!is` MUST be one token unless `is` starts a longer name. A token after the operator that starts no type MUST be `E2001`.

#### Scenario: Type tests and casts parse
- **WHEN** `fun f(x: Any, y: Any?): Boolean = x is Double && y !is Char`, `fun g(x: Any): Double = x as Double` and `fun h(x: Any?): Char? = x as? Char` are parsed
- **THEN** the bodies are a conjunction of a type test of `x` for `Double` and a negated type test of `y` for `Char`, a cast of `x` to `Double`, and a safe cast of `x` to `Char`

#### Scenario: The negated test is one token
- **WHEN** `fun f(x: Any, xs: &List<Int>): Boolean = x !is Double && !xs.isEmpty() && !isReady(x)` is lexed, with a function `isReady` declared
- **THEN** `!is` before `Double` is one token, and `!` before `xs` and before `isReady` is the prefix operator

#### Scenario: A test or cast without a type rejected
- **WHEN** `fun f(x: Any): Boolean = x is 1` or `fun g(x: Any): Double = x as` is parsed
- **THEN** the parser emits `E2001` at the token after the operator, or at the end of the declaration, saying that a type is expected

### Requirement: Casts Bind Tighter Than Arithmetic and Tests Like Membership
A cast MUST bind tighter than `*`, `/` and `%` and looser than a prefix operator, and a type test MUST bind like `in`: looser than `?:`, ranges and arithmetic, tighter than comparison and equality. Both MUST be left-associative. The type after the operator MUST be read as a type is everywhere, so a `<` directly after its name starts type arguments.

#### Scenario: Precedence of casts and tests
- **WHEN** `a * b as Double`, `-a as Double`, `x as Any as Double`, `x as? Double ?: 0.0`, `a + b is Double` and `x is Double == true` are parsed
- **THEN** they are `a * (b as Double)`, `(-a) as Double`, `(x as Any) as Double`, `(x as? Double) ?: 0.0`, `(a + b) is Double` and `(x is Double) == true`

#### Scenario: Type arguments after a cast
- **WHEN** `fun f(x: Any): Rc<List<Any?>> = x as Rc<List<Any?>>` is parsed
- **THEN** the body is a cast of `x` to the type `Rc<List<Any?>>`

### Requirement: The Words is and as Are Identifiers Outside Infix Position
`is` and `as` MUST be ordinary identifiers wherever no operand precedes them on their line: as names of bindings, parameters, fields and functions, at the start of an expression or of a line, and `as` in a destructuring entry. A `!is` where an operand starts MUST be the negation of the name `is`. A program that was accepted before type tests and casts existed MUST parse as it did.

#### Scenario: is and as as names
- **WHEN** `struct User { val name: String, val email: String }` is declared and `fun f(u: User): Int { val (name as n, email) = u; val as = 1; val is = as + n.length; return is }` is parsed
- **THEN** it parses as before: a destructuring with the entry `name as n`, a binding named `as`, and a binding named `is` whose value is the sum of the binding `as` and `n.length`

#### Scenario: A line that starts with as
- **WHEN** a body holds `val a = x` and, on the next line, `as(1)`, with a function named `as` declared
- **THEN** the first line binds `a` to `x` and the second is a call of `as`: a cast does not continue onto a new line

#### Scenario: A negation of a value named is
- **WHEN** `fun f(is: Boolean, x: Any): Boolean = !is || x !is Double` is parsed, and a `main` prints `f(true, 1.5)` and `f(true, 'c')`
- **THEN** the body is a disjunction of the negation of the name `is` and of a negated type test of `x` for `Double`, and the program prints `false` and `true`

### Requirement: When Subject Declarations
The subject of a `when` MAY be a declaration `val name = expression` or `val name: Type = expression` between its parentheses, as in Kotlin. `var`, a missing initializer, and a destructuring declaration there MUST be `E2001`. The formatter prints the declaration as a local's (`formatting`), and the type checker binds it (`patterns`, "A When May Declare Its Subject").

#### Scenario: Parsing a declared subject
- **WHEN** parsing `fun f(): Int = when (val s = find()) { null -> 0; else -> 1 }` and `fun g(): Int = when (val n: Int? = pick()) { null -> 0; else -> 1 }`
- **THEN** each `when` holds a subject declaration with its name, its optional type and its initializer, and its branches as any `when` with a subject

#### Scenario: Malformed subject declarations rejected
- **WHEN** parsing `when (var s = find()) { else -> 1 }`, `when (val s) { else -> 1 }` or `when (val (a, b) = pair()) { else -> 1 }` in a function body
- **THEN** the parser reports `E2001` for each, saying that a `when` subject declares one `val` with an initializer

### Requirement: Import Declarations
An import MUST be a root-anchored import, `/` and identifiers separated by `/` (`import /core/fmt`), a sibling import, one identifier (`import doo`), or a group of names of one directory ("Grouped Imports"). A path with a dot (`import a.b.C`), a sibling path with a `/`, a `*` in place of a name, and an `as` after the path MUST each be rejected with `E2001`, whose message says that an import names one file and, for a dotted path, the import to write.

#### Scenario: The import forms
- **WHEN** parsing `import /a/b` and `import b`
- **THEN** they are a root-anchored import of `a/b` and a sibling import of `b`

#### Scenario: Malformed imports rejected
- **WHEN** parsing `import a.b.*`, `import *`, `import a.b.C as D`, `import /a/b as c`, `import a.b.C`, `import /a.b` or `import a/b`
- **THEN** the parser reports `E2001` for each, the first two saying that an import names one file, the next two that an import takes no alias, and the last three that an import names a file, with the root-anchored and the sibling import to write

#### Scenario: The word as stays an identifier
- **WHEN** parsing `fun f(as: Int): Int = as + 1`
- **THEN** it parses, `as` naming the parameter

### Requirement: The internal Modifier
`internal` MUST be accepted wherever `public`, `package` and `private` are: before a top-level declaration, and before `val` or `var` of a struct field. It MUST be a keyword only in those positions, and a declaration or field MUST carry at most one visibility modifier (`E2001`).

#### Scenario: Internal declarations and fields
- **WHEN** parsing `internal fun helper(): Int = 1`, `internal val limit: Int = 3` and `internal struct NodeId : Copy { internal val word: Int }`
- **THEN** each declaration, and the field, has internal visibility

#### Scenario: The word internal stays an identifier
- **WHEN** parsing `fun f(internal: Int): Int = internal + 1`
- **THEN** it parses, `internal` naming the parameter

#### Scenario: Two visibility modifiers rejected
- **WHEN** parsing `public internal fun f(): Int = 1`
- **THEN** the parser reports `E2001`

### Requirement: Lambda Parameter Types
A lambda's parameter MAY be followed by `:` and a type (`{ x: Int -> x + 1 }`, `{ a: Int, b -> a }`), as in Kotlin. A lambda's header MUST be recognized when the names after `{`, separated by commas, are followed by `->` or by `:`. A header whose parameter list does not end with `->` MUST be `E2001`.

#### Scenario: Parsing typed lambda parameters
- **WHEN** parsing `val f = { x: Int, y: (Int) -> Int -> y(x) }`, `apply { name: &String -> name.length }` and `pairs.each { key, value: Int -> value }`
- **THEN** each lambda holds its parameters with the types written, a function type's own `->` belonging to the type, and the last `->` at the list's level ending the header

#### Scenario: A typed header without an arrow rejected
- **WHEN** parsing `val f = { x: Int }` or `val g = { x: Int, y }`
- **THEN** the parser reports `E2001`, saying that a lambda's parameter list ends with `->`

#### Scenario: A lambda without a header is unchanged
- **WHEN** parsing `run { count }`, `run { a, b -> a }` and `run { -> 1 }`
- **THEN** each parses as it did: a body reading `count`, two untyped parameters, and no parameter

### Requirement: Class Declarations
A class declaration MUST be: optional annotations, an optional visibility, the word `class`, a name, an optional primary constructor, and an optional body in braces. The primary constructor MUST be a parameter list in parentheses, optionally preceded by a visibility and the word `constructor`. A class declaration MUST be accepted wherever a top-level declaration is, and in a class body.

#### Scenario: Class headers parse
- **WHEN** parsing `class Empty`, `class Counter { var count: Int = 0 }`, `public class Todo(val id: Int, var title: String, initialDone: Boolean = false,)`, `internal class Token private constructor(private val text: String)` and `@Stable class Model()`
- **THEN** each parses as a class with its visibility, name, constructor visibility, constructor parameters (each plain, `val` or `var`, with its own visibility and default) and members

### Requirement: Constructor Parameters
A constructor parameter MUST be a function parameter (a name, `:`, a type and an optional default), optionally preceded by a visibility and `val` or `var`, which make it a property. A trailing comma MUST be accepted. `val` and `var` MUST stay rejected before the parameters of functions.

#### Scenario: Constructor parameters parse
- **WHEN** parsing `class Todo(private val id: Int, var title: String = "", count: Int,)`
- **THEN** the constructor has three parameters: a private `val` property, a `var` property with a default, and a plain parameter

#### Scenario: A property modifier on a function parameter is still rejected
- **WHEN** parsing `fun f(val x: Int) { }`
- **THEN** the parser reports `E2001`

### Requirement: Properties Cannot Store Borrowed References
A property of a class, declared in its body or as a `val` or `var` constructor parameter, MUST NOT have a type that stores a borrowed reference (`&T` or `&mut T`), also nested in `?` or a type argument: the parser MUST reject it with `E2001`, as for a struct field. A plain constructor parameter MAY be a reference, and a borrow inside a function type MUST be accepted.

#### Scenario: A property declaring a borrowed reference is rejected
- **WHEN** parsing `class Holder(val text: &String)`, `class Holder(private var items: &mut List<Int>)`, `class Callback(val onClick: &() -> Unit)`, `class Holder(var text: (&String)?)` and `class Holder { var text: &String? = null }`
- **THEN** the parser reports `E2001` for each, saying that properties cannot have borrowed reference types

#### Scenario: A plain parameter may be a reference
- **WHEN** `class Label(text: &String, val measure: escaping (&String) -> Int) { val size: Int = measure(text) }` is declared and `fun main() { val text = "hello" + "!"; val label = Label(text, { it.length }); println(label.size); println(label.measure(text)) }` runs with `--check-allocations`
- **THEN** stdout is `6` and `6`, one per line, and the exit status is 0

### Requirement: Class Members
A class body MUST hold members separated by newlines or `;`, each optionally preceded by annotations and a visibility: a property; an initializer block (`init` and a block); a function, written as a top-level function without a receiver; a secondary constructor (`constructor`, a parameter list, an optional `:` with `this` or `super` and an argument list, and an optional block); or a class.

#### Scenario: Members parse
- **WHEN** parsing a class body holding, each on its own line, `private val items: List<Int> = listOf()`, `init { total = 1 }`, `fun add(n: Int) { total += n }`, `@Composable fun Show() { }`, `operator fun plus(other: Vec): Vec = this`, `constructor(n: Int) : this(n, n) { }` and `class Inner(val x: Int)`
- **THEN** it parses as a property, an initializer block, three functions, a secondary constructor delegating with two arguments, and a nested class

#### Scenario: A constructor calling super
- **WHEN** parsing `class B : A { constructor(x: Int) : super(x, 1) { } }` and formatting it with `prism fmt`
- **THEN** it parses as a class without a primary constructor whose secondary constructor calls `super` with two arguments, and the formatter prints `constructor(x: Int) : super(x, 1) {}` on its own line

#### Scenario: Members on one line need a separator
- **WHEN** parsing `class P { val x: Int = 1 val y: Int = 2 }`
- **THEN** the parser reports `E2001`, while `class P { val x: Int = 1; val y: Int = 2 }` parses

### Requirement: Member Properties and Their Accessors
A member property MUST be `val` or `var`, a name, an optional `:` and type, then either `by` and a delegate expression (with no initializer or custom accessor body, and an optional visibility-only `set` on a `var`), or an optional `=` and initializer and optional accessors: `get()` with an expression or block body and, for a `var`, `set(` a parameter name `)` with a body or `set` alone after a visibility, in either order. An accessor MAY follow the property's type on the same line, and MUST start on a following line after an initializer or delegate.

#### Scenario: Accessors parse
- **WHEN** parsing a class body holding, each on its own line, `var filter: Int = 0`, `private set`, `val left: Int get() = total - done`, `var name: String = ""`, `get() = field` and `set(value) { field = value }`
- **THEN** it parses as three properties: the first with a private default setter, the second with a getter on its line, the third with a getter and a setter after its initializer

#### Scenario: Delegated member properties parse
- **WHEN** parsing a class body holding `val title by lazy { "hi" }`, `var count: Int by mutableStateOf(0)` followed on the next line by `private set`, and `override val label: String by provider`
- **THEN** each parses as a delegated property with its visibility, modifiers, optional type, delegate expression and optional visibility-only setter

### Requirement: The Words of a Class Stay Identifiers
`class` MUST be a declaration word only where a declaration may start; `init` and `constructor` only where a member of a class may start, or, for `constructor`, before a primary constructor's parameter list; and `field` MUST be an ordinary name outside the accessors of a property. Everywhere else each MUST be an identifier, so that no program without classes changes its meaning.

#### Scenario: The words as names
- **WHEN** parsing `fun init(field: Int): Int = field`, `fun f() { val constructor = 1; val init = constructor }` and `struct S { val field: Int, val init: Int }`
- **THEN** each parses, with `init`, `field` and `constructor` as function, parameter, variable and field names

#### Scenario: class is not a name where a declaration starts
- **WHEN** parsing `class` followed by `= 1` at top level
- **THEN** the parser reports `E2001`, saying that a class needs a name

### Requirement: Identity Operators
`===` and `!==` MUST be binary operators with the precedence and associativity of `==`, each lexed as one token.

#### Scenario: Identity operators parse
- **WHEN** parsing `a === b && c !== d`
- **THEN** it parses as `(a === b) && (c !== d)`

### Requirement: Class Forms That Are Not Supported Yet Are Rejected
The parser MUST reject with `E2001`, naming the form as not supported yet: type parameters on a member function; `value`, `inner`, `annotation`, `lateinit`, `infix` and `suspend`; class delegation (`by` after a supertype); delegated top-level, extension, constructor or interface properties; a member with a receiver; a class or object in a function body; a labelled `this@`; a top-level `typealias`; and the forms of "Enum Class Bodies". The last two say what to write instead.

#### Scenario: Forms of later packets
- **WHEN** parsing `class K { fun <T> id(x: T): T = x }`, `value class Dp(val value: Float)`, `val x by lazy { 1 }` at top level, `class F(l: Listener) : Listener by l`, `class E { fun Int.twice(): Int = this * 2 }`, `fun f() { class Local }`, `fun g() { object Local }` or `typealias Handler = (Int) -> Unit`
- **THEN** the parser reports `E2001` for each, naming type parameters on a member function, `value`, top-level property delegation, delegation to an object (`by`), a member with a receiver, a class in a function body, an object in a function body and type aliases

#### Scenario: Forms of enum class bodies
- **WHEN** parsing `enum class Op { Plus { override fun apply(a: Int, b: Int): Int = a + b }; abstract fun apply(a: Int, b: Int): Int }`, `enum class Size : Labelled { Big }`, `class Card { enum class Suit { Hearts } }`, `enum class S(val w: Int) { A(1); val doubled = w * 2 }` or `enum class T { A; override fun toString(): String = "t" }`
- **THEN** the parser reports `E2001` for each, naming the form and saying what to write instead: one member with a `when (this)` over the entries, the members without the interface, the enum class at the top level, the property's type, and a final member

#### Scenario: Forms that are supported now
- **WHEN** parsing `class Vm : ViewModel()`, `open class A`, `class B : A() { override fun toString(): String = "b" }`, `abstract class S { protected abstract fun f(): Int }`, `class Box<T>(val value: T)`, `interface Source<out T> { fun next(): T }`, `data class P(val x: Int)`, `sealed interface Expr`, `class C { companion object { } }`, `object Registry`, `class D { val x by lazy { 1 } }` and `class L { inline fun each(f: (Int) -> Unit) {} }`
- **THEN** each parses

### Requirement: Literal Suffixes
A number literal MAY end in `L`, marking a `Long`, on a decimal, hexadecimal or binary integer, or in `f` or `F`, marking a `Float`, on a base-ten integer or decimal. A lower-case `l` MUST be an error saying to write `L`, and `u`, `U` or `uL` an error saying that unsigned types are not supported, both `E2001`. In a hexadecimal literal `f` MUST be a digit.

#### Scenario: Long and Float suffixes
- **WHEN** tokenizing `1L`, `0xFFL`, `0b101L`, `1_000L`, `1f`, `1.5F` and `1e3f`
- **THEN** the tokenizer emits `Long(1)`, `Long(255)`, `Long(5)`, `Long(1000)`, `Float(1.0)`, `Float(1.5)` and `Float(1000.0)`

#### Scenario: A hexadecimal f is a digit
- **WHEN** tokenizing `0x1f`
- **THEN** the tokenizer emits `Int(31)`

#### Scenario: Unsupported suffixes rejected
- **WHEN** `val a = 1l`, `val b = 1u`, `val c = 1UL` or `val d = 1.5L` is checked
- **THEN** each is rejected with `E2001`, the first saying to write `1L` and the second and third that unsigned types are not supported

### Requirement: Infix Calls of the Bit Functions
After an operand, one of the identifiers `shl`, `shr`, `ushr`, `and`, `or` and `xor` on the operand's line MUST be parsed as an infix call, `a shl b` being the method call `a.shl(b)` written infix. It MUST be left-associative, bind tighter than comparison, equality, the logical operators and `?:`, and looser than a range and arithmetic. Everywhere else the six words MUST stay identifiers.

#### Scenario: Infix calls and their precedence
- **WHEN** parsing `1 shl 2 + 3`, `a and b == c`, `a or b xor c` and `-8 shr 1`
- **THEN** they parse as `1.shl(2 + 3)`, `a.and(b) == c`, `a.or(b).xor(c)` and `(-8).shr(1)`

#### Scenario: The six words are identifiers
- **WHEN** parsing `fun or(xor: Int): Int { val and = xor; val shl = and + 1; return shl }`
- **THEN** it parses, each of the words naming a function, a parameter or a local

#### Scenario: An infix word starts no line
- **WHEN** parsing a block holding `val x = a` and, on the next line, `and(b)`
- **THEN** the block has two statements, a declaration and a call of `and`, as a newline before a binary operator ends the expression

### Requirement: Interface Declarations
`[visibility] [fun] interface Name [<T, ...>] [: Supertype, ...] [{ members }]` MUST parse as an interface declaration. Its members are functions and properties, each with the modifiers of a class member and with or without a body or a getter; a property MUST take no initializer. `init` blocks, constructors and nested declarations in an interface MUST be `E2001`. The word `interface` MUST start a declaration only where one may start, alone or after `fun`.

#### Scenario: Parsing an interface
- **WHEN** parsing `public fun interface Mapper<T> : Named, Source<T> { fun apply(value: T): T; val name: Int; val twice: Int get() = name * 2; private fun helper(): Int = 1 }`
- **THEN** the AST holds a public `fun interface` `Mapper` with the type parameter `T`, two supertypes, the abstract function `apply`, the abstract property `name`, the property `twice` with a getter and the private function `helper` with a body

#### Scenario: The word interface as a name
- **WHEN** parsing `fun f(interface: Int): Int { val open = interface + 1; return open }`
- **THEN** the body parses, `interface` and `open` being identifiers

### Requirement: Supertype Lists
After a class's name and primary constructor, and after an interface's name and type parameters, `:` MUST start a list of supertypes separated by commas: a type, or a type followed by a parenthesized argument list, which may be empty and takes named arguments as a call does. The list MAY continue on the next lines after a comma.

#### Scenario: Parsing supertypes
- **WHEN** parsing `class ChatViewModel(private val repository: ChatRepository) : ViewModel(), Listener, Source<Int>` and `class ParseException(message: String, val position: Int) : Exception(message)`
- **THEN** the first class has the supertypes `ViewModel` with an empty argument list, `Listener` and `Source<Int>` without one, and the second `Exception` with the argument `message`

### Requirement: Inheritance Modifiers
`open`, `abstract`, `override` and `final` MUST be read as modifiers before `class`, `fun`, `val` and `var` in a class or interface body, before a top-level `class`, and, except `abstract`, before `val` or `var` in a constructor parameter. `protected` MUST be read as a visibility of a member and of a constructor. Modifiers MAY come in any order after annotations; one repeated, and `open` or `abstract` before `interface`, MUST be `E2001`. Each word MUST stay an identifier elsewhere.

#### Scenario: Parsing modifiers
- **WHEN** parsing `abstract class Screen(open val id: Int) { protected abstract fun title(): Int; final override fun toString(): String = "s"; open var depth: Int = 0 }` and `class Home(override val id: Int) : Screen(id) { override fun title(): Int = 1 }`
- **THEN** the AST holds `Screen` as abstract with an open constructor property, a protected abstract function, a final override and an open property, and `Home` with an overriding constructor property and an override

#### Scenario: A repeated modifier
- **WHEN** parsing `open open class A`
- **THEN** the parser reports `E2001`, saying that `open` is written twice

### Requirement: Super Expressions
In the body of a class, an interface or an object expression, `super` followed by `.` and a name, and `super<Type>` followed by `.` and a name, MUST parse as a super expression, which is called, read or assigned like a member access. A binding named `super` MUST NOT be declared there (`E2001`); elsewhere `super` MUST stay an identifier.

#### Scenario: Parsing super
- **WHEN** parsing `class A : B(), I { override fun f(): Int = super.f() + super<I>.g(); override var n: Int get() = super.n; set(value) { super.n = value } }`
- **THEN** the body of `f` adds a call of `f` on `super` and a call of `g` on `super` qualified with `I`, and the accessors read and assign `n` on `super`

### Requirement: Object Expressions
The word `object` followed by `:` and a supertype list, or directly by `{`, MUST parse as an object expression where an expression may start: the supertype list of a class and a class body without constructors. Where a declaration may start, `object` followed by a name MUST be an object declaration. The word MUST stay an identifier in any other position.

#### Scenario: Parsing an object expression
- **WHEN** parsing `val l = object : Listener, Base(1) { val seen: Int = 0; override fun onEvent(id: Int): Int = id }` and `val o = object { val x: Int = 1 }`
- **THEN** the first initializer is an object expression with two supertypes, a property and a function, and the second one with no supertype and one property

#### Scenario: The word object as a name
- **WHEN** parsing `fun f(object: Int): Int = object + 1` and then `object Registry { }`
- **THEN** the first parses with `object` as a parameter, and the second as an object declaration

### Requirement: SAM Constructor Calls
A call of a name with a trailing lambda and no parenthesized arguments, or with one argument, MUST parse as any call does: whether the name is a `fun interface` is decided by the type checker.

#### Scenario: Parsing a SAM constructor
- **WHEN** parsing `val t = Transform { it + 1 }` and `val u = Transform(f)`
- **THEN** both initializers are calls of `Transform`, the first with a trailing lambda and the second with one argument

### Requirement: Character Literals Hold One UTF-16 Unit
A character literal MUST hold exactly one UTF-16 unit. A literal whose character is above U+FFFF, written as itself or as `\u{...}`, MUST be `E2001`, with help saying that the character takes two units and can be written as a string. `\uXXXX` MUST accept a surrogate: in a character literal it is that unit.

#### Scenario: Characters of one and of two units
- **WHEN** `val a = 'é'`, `val b = '\uD83D'`, `val c = '\u{20AC}'`, `val d = '🚀'` and `val e = '\u{1F680}'` are tokenized
- **THEN** the first three are character tokens, and the last two are `E2001`, with help naming the string `"🚀"`

### Requirement: Surrogate Escapes in String Literals
In a string literal or a template's text run, a `\uXXXX` escape of a high surrogate followed directly by a `\uXXXX` escape of a low surrogate MUST be the scalar value the pair encodes. A surrogate escape that is not part of such a pair MUST be `E2001`, with help naming the character literal and `toString()`.

#### Scenario: A pair written as two escapes
- **WHEN** `fun main() { val s = "\uD83D\uDE80"; println(s); println(s == "🚀"); println(s.length) }` runs
- **THEN** it prints `🚀`, `true` and `2`

#### Scenario: A lone surrogate escape in a string rejected
- **WHEN** `val s = "a\uD83D"` and `val t = "\uDE80\uD83D"` are tokenized
- **THEN** each is `E2001`, with help naming `'\uD83D'.toString()`

### Requirement: A Type Argument May Be a Star
A type argument MAY be written `*`, a star projection, wherever a type with arguments is written. A type argument written `out T` or `in T`, a use-site projection, MUST be rejected with `E2001`, saying that variance is declared on the type parameter and suggesting `*` or a type parameter.

#### Scenario: Stars and use-site projections
- **WHEN** parsing `fun f(b: Box<*>, p: Pair<Int, *>?): Boolean = b is Box<*>`, and then `fun g(xs: MutableList<out Number>) {}` and `fun h(c: Comparator<in Int>) {}`
- **THEN** the first parses with two star projections in its parameter types and one in its test, and the parser reports `E2001` for `out Number` and for `in Int`, each saying that variance is declared on the type parameter

### Requirement: Grouped Imports
An import line MAY end in braces holding one or more file names of one directory, separated by commas, with an optional trailing comma, on one line or several: after a root-anchored directory (`import /a/b/{c, d}`), after the root (`import /{c, d}`), or alone, for files beside the importing file (`import {c, d}`). It MUST parse as one import per name, in written order: a root-anchored import of the directory's path and the name, or a sibling import of the name.

#### Scenario: The grouped forms
- **WHEN** parsing `import /a/b/{c, d}`, `import /{e, f}` and `import {g, h}`
- **THEN** the file's imports are, in order, root-anchored imports of `a/b/c`, `a/b/d`, `e` and `f`, and sibling imports of `g` and `h`, each located at its name

#### Scenario: A group over several lines
- **WHEN** parsing `import /prism/compose/material3/{\n    button,\n    text,\n}\nfun main() {}`
- **THEN** the file's imports are root-anchored imports of `prism/compose/material3/button` and `prism/compose/material3/text`, and its declaration is `main`

#### Scenario: A group of one and a repeated name
- **WHEN** parsing `import /a/{b}` and `import /a/{b, b}`
- **THEN** the first is one root-anchored import of `a/b`, and the second two

#### Scenario: Malformed groups rejected
- **WHEN** parsing `import /a/{}`, `import /a/{b/c}`, `import /a/{b.c}`, `import /a/{b, {c}}`, `import /a/{..}`, `import /a/{*}`, `import a/{b}`, `import /a/{b}/c`, `import /a/{b} as c`, `import /a/{b as c}` or `import /a/{b, c`
- **THEN** the parser reports `E2001` for each, at the token that is wrong: the first saying that a group names at least one file, the next three that each name of a group is one file of its directory, `{..}` that import paths cannot contain `.` or `..`, `{*}` that there is no star import, `import a/{b}` that an import names a file, `import /a/{b}/c` that a group ends its import, the two with `as` that an import takes no alias, and the last that a `}` is expected

### Requirement: Data, Sealed and Enum Class Declarations
`data` before `class`, `sealed` before `class` or `interface`, and `enum` before `class` MUST be read as modifiers of the declaration, after its annotations and visibility and with the inheritance modifiers, at top level and in a class body. The words MUST stay identifiers everywhere else, and `enum` alone MUST still start a Prism enum.

#### Scenario: Parsing the modifiers
- **WHEN** parsing `public data class Post(val id: Int, val title: String,)`, `sealed interface Expr { data class Num(val value: Double) : Expr }`, `sealed class Shape`, `enum class Color(val rgb: Int) { Red(0xFF0000), Green(0x00FF00); fun hex(): String = "" }`, `enum Old { A, B }` and `fun f(data: Int, sealed: Int): Int = data + sealed`
- **THEN** each parses: a data class, a sealed interface holding a nested data class, a sealed class, an enum class with two entries and a member, a Prism enum, and a function whose parameters are named `data` and `sealed`

### Requirement: Enum Class Bodies
An enum class's body MUST start with its entries, separated by commas with an optional trailing comma, each a name with an optional argument list; a `;` MUST end the entries when members follow, and MAY end them otherwise. A member before the entries, or members without the `;`, MUST be `E2001`, and so, saying what to write instead, MUST an entry with a body, an enum class with a supertype or in a class, and an open, abstract or overriding member or an untyped property of an enum class.

#### Scenario: Entries with arguments and a trailing comma
- **WHEN** parsing `enum class Color(val rgb: Int) { Red(0xFF0000), Green(0x00FF00); fun hex(): String = "" }` and `enum class E { A, B, }`
- **THEN** the first has two entries with arguments and one member, and the second two entries

#### Scenario: Members without the semicolon
- **WHEN** parsing `enum class E { A, B fun f(): Int = 1 }`
- **THEN** the parser reports `E2001`, saying that a `;` ends the entries before members

### Requirement: Object Declarations
`object Name [: Supertypes] [{ members }]` and `data object Name …` MUST parse as object declarations at top level and in a class body, and `companion object [Name] [: Supertypes] [{ members }]` in a class or interface body. The body MUST be a class body without constructors. `companion` MUST stay an identifier elsewhere.

#### Scenario: Parsing objects
- **WHEN** parsing `object Registry { val items: Int = 0 }`, `data object Loading : FeedUiState`, `class Todo { companion object Factory : Maker { fun create(): Todo = Todo() } }` and `fun f(companion: Int): Int = companion`
- **THEN** each parses: an object with a property, a data object with a supertype, a class with a companion named `Factory`, and a function with a parameter named `companion`

### Requirement: When Conditions
A branch of a `when` with a subject MUST accept, among its comma-separated conditions, `is` and `!is` followed by a type, and `in` and `!in` followed by an expression, as in Kotlin, before an optional guard. In a branch of a `when` without a subject they MUST be `E2001`, as patterns are there.

#### Scenario: Parsing conditions
- **WHEN** parsing `when (x) { is Circle, is Square -> 1; !is Shape -> 2; in odd -> 3; !in 0..9 -> 4; is Success if x.ok -> 5; else -> 6 }`
- **THEN** the branches hold two type tests, a negated type test, a membership, a negated membership of a range, and a type test with a guard

### Requirement: Destructuring Lambda Parameters
A lambda's parameter MUST be accepted as a parenthesized list of destructuring entries, `{ (a, b) -> }` and `{ i, (k, _) -> }`, each entry as in a destructuring declaration's list.

#### Scenario: Parsing a destructuring lambda
- **WHEN** parsing `xs.forEach { (author, count) -> println(author) }` and `ys.forEachIndexed { i, (k, _) -> println(k) }`
- **THEN** the first lambda has one destructuring parameter of two entries, and the second a plain parameter `i` and a destructuring one of two entries, the second skipped

### Requirement: Interfaces Nested in Interfaces and Classes
An `interface` declaration MUST be accepted in the body of an interface or a class, as a nested type named `Outer.Inner` from outside. It MUST NOT see the outer type's type parameters or `this`.

#### Scenario: A nested entry interface
- **WHEN** `interface Table<K, out V> { interface Row<out A, out B> { val key: A; val value: B }; fun rows(): List<Table.Row<K, V>> }` is checked
- **THEN** the file typechecks

#### Scenario: A nested interface does not see the outer parameters
- **WHEN** `interface Table<K> { interface Row { val key: K } }` is checked
- **THEN** the type checker emits `E4001` for `K`

### Requirement: UnsafeVariance on a Type Argument
`@UnsafeVariance` MUST be accepted on any type in a member's declared types, a type argument included, and exempt from the variance check exactly the occurrences inside the type it is written on.

#### Scenario: Kotlin's containsAll
- **WHEN** `interface Bag<out E> { fun containsAll(elements: Collection<@UnsafeVariance E>): Boolean; fun first(other: Collection<E>): Boolean }` is checked
- **THEN** the type checker accepts `containsAll` and emits `E4049` for `first`'s parameter

### Requirement: The Infix Word to
After an operand, the identifier `to` on the operand's line MUST be parsed as an infix call with the precedence of the bit words (`shl`, `and`, ...): `a to b` is the call `to(a, b)` of the function `/prism/core/pair` declares. Everywhere else `to` MUST stay an identifier.

#### Scenario: Pairs written infix
- **WHEN** `fun move(from: Int, to: Int): Int = to - from` is declared and `fun main() { val to = 3; val p = 1 to move(1, to); println(p) }` runs, importing `/prism/core/pair`
- **THEN** stdout is `(1, 2)`

### Requirement: Throw Expressions
`throw` MUST be a reserved keyword starting a prefix expression `throw <expr>`, binding looser than Elvis and parsed wherever an expression may stand.

#### Scenario: Throw as a statement and expression
- **WHEN** parsing `fun f(x: Int?): Int { val v = x ?: throw IllegalArgumentException("missing"); throw IllegalStateException("stop") }`
- **THEN** both `throw` forms parse as `Throw` expressions, the first as the right operand of `?:`

### Requirement: Try, Catch and Finally Expressions
`try`, `catch` and `finally` MUST be reserved keywords. A `try` expression MUST take a block followed by one or more `catch (<name>: <Type>) { ... }` clauses, an optional `finally { ... }` block, or a `finally { ... }` block alone; a bare `try { ... }` with neither MUST be `E2001`.

#### Scenario: Try with catch and finally
- **WHEN** parsing `try { a() } catch (e: IllegalStateException) { b() } catch (e: Exception) { c() } finally { d() }`
- **THEN** it parses as a `Try` expression with two typed `catch` clauses and a `finally` block

#### Scenario: Bare try rejected
- **WHEN** parsing `fun main() { try { 1 } }`
- **THEN** the parser reports `E2001` requiring at least one `catch` or `finally` clause

### Requirement: Delegated Locals and Properties
`val name[: Type] by expr` and `var name[: Type] by expr` MUST parse as delegated declarations in block statement position and in a class body (not in an interface). Combining `by` with `=` or custom `get()`/`set(...)` bodies, or using `by` on top-level `val`, extension properties, constructor parameters or supertypes, MUST be `E2001` naming the unsupported form. `by` MUST stay an ordinary identifier everywhere else.

#### Scenario: Delegated locals parse and by stays an identifier
- **WHEN** parsing `fun f(by: Int): Int { var count by mutableStateOf(by); val lazyVal: Int by lazy { count }; return lazyVal }`
- **THEN** `by` in the parameter and expression parses as an identifier, and both local declarations parse as delegated bindings

#### Scenario: Unsupported delegation forms rejected
- **WHEN** parsing `val x by e` at top level, `val Int.x by e`, `class A(val x by e)`, `interface I { val x by e }`, `class B { val x = 1 by e }`, `class C { val x by e\n get() = 1 }` or `class D : I by d`
- **THEN** the parser reports `E2001` for each, naming the unsupported form

### Requirement: Inline Modifiers
`inline` MUST be accepted before `fun` on a top-level function, an extension and a member, and `noinline` and `crossinline` before a parameter of function type of an `inline fun`, as in Kotlin. `noinline` or `crossinline` anywhere else, and `reified`, MUST be `E2001`. `prism fmt` MUST print them in Kotlin's order.

#### Scenario: Inline functions and their parameter modifiers
- **WHEN** parsing `inline fun <T> T.also(block: (T) -> Unit): T { block(this); return this }` and `inline fun each(noinline log: () -> Unit, crossinline body: () -> Unit) {}`
- **THEN** both parse, `also` and `each` are inline functions, `log` is `noinline` and `body` is `crossinline`

#### Scenario: Parameter modifiers outside an inline function rejected
- **WHEN** parsing `fun f(noinline g: () -> Unit) {}`, `inline fun h(crossinline n: Int) {}` or `inline fun <reified T> k() {}`
- **THEN** the parser reports `E2001` for each, naming the modifier and, for `reified`, saying it is not supported yet

### Requirement: A Reference to a Function Type Is Rejected
`&` before a function type, with or without a receiver, parenthesized or not, MUST be rejected with `E2001`, with a message saying that a function value is shared and is written without `&`.

#### Scenario: A function reference type rejected
- **WHEN** parsing `fun f(onClick: &() -> Unit) {}` or `fun g(p: &(Scope.(Int) -> Int)) {}`
- **THEN** the parser reports `E2001` at `&` for each, saying to write the function type alone
