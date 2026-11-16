## MODIFIED Requirements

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
