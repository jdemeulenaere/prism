# Spec Delta: formatting

## ADDED Requirements

### Requirement: Inline Modifiers Are Printed
The formatter MUST print `inline` before `fun` in Kotlin's canonical modifier order, and `noinline` or `crossinline` before the parameter name of an `inline` function, each followed by one space.

#### Scenario: Inline modifiers formatted
- **WHEN** formatting `public  inline  fun  run( f : ()->Unit,  noinline  keep : ()->Unit,  crossinline  body : ()->Unit ) {}`
- **THEN** the result is `public inline fun run(f: () -> Unit, noinline keep: () -> Unit, crossinline body: () -> Unit) {}`

## MODIFIED Requirements

### Requirement: Comments Before Closing Parentheses
A comment before the `)` of a parenthesized expression, or between the empty parentheses of a call with a trailing lambda, MUST stay before that `)`, the empty parentheses kept. A comment that starts a line before the `{` of a block MUST move into the block, as one that ends a line does. Printed elsewhere, each would end a line where the grammar ends the expression or the call.

#### Scenario: A comment before a closing parenthesis stays before it
- **WHEN** formatting `fun f(a: Int, b: Int, c: Int): Int = (a + b // the base\n) * c` and, inside a function, `run( // why\n) { compute() }`
- **THEN** the results are `fun f(a: Int, b: Int, c: Int): Int = (a + b // the base\n    ) * c` and `run(\n    // why\n) { compute() }`, each parsing as its input does

#### Scenario: A comment before an escaping parameter stays before escaping
- **WHEN** formatting `fun g(h: /* kept */ () -> Int): Int = h()`
- **THEN** the result is identical to its input (`escaping` left the language, so the comment stays directly before the function type)

#### Scenario: A comment on its own line before an opening brace moves into the block
- **WHEN** formatting a `when` branch written `Box.Of(var n)\n    /* counted */ ->\n    /* once */ {\n        n += 1\n        n\n    }`
- **THEN** the result is `Box.Of(var n) -> {\n    /* counted */ /* once */ n += 1\n    n\n}`: the `{` stays on the line of its `->`

### Requirement: Receivers and Context Parameters Are Printed
The formatter MUST print a function type's receiver as written, with no space around its `.` and one space after `compose` and `mut`, and MUST print a context parameter on its own line directly above the rest of its declaration, as `context(name: Type)`. Comments before a declaration MUST stay above its context line.

#### Scenario: Receiver types and contexts printed
- **WHEN** formatting `fun f(a: ColumnScope . ()->Unit, b: compose  mut Builder.(Int)->Unit) {}` and `// Weight.` followed by `context( scope : RowScope ) public fun Modifier.weight(w: Double): Modifier = this`
- **THEN** the results are `fun f(a: ColumnScope.() -> Unit, b: compose mut Builder.(Int) -> Unit) {}`, and `// Weight.`, `context(scope: RowScope)` and `public fun Modifier.weight(w: Double): Modifier = this` on three lines

#### Scenario: A reference to a function type with a receiver keeps its parentheses
- **WHEN** formatting `fun g(p: MeasureScope.(Int) -> Int, q: mut Builder.() -> Unit) {}`
- **THEN** the result is identical to its input (function reference types `&(R.() -> T)` left the language and are rejected with `E2001`)

## REMOVED Requirements

### Requirement: Escaping Modifiers Are Kept
**Reason**: `escaping` leaves the language (`shared-function-values` D-025).
**Migration**: Remove `escaping`; see "Inline Modifiers Are Printed".
