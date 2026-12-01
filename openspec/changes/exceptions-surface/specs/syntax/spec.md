## MODIFIED Requirements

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

## ADDED Requirements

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
