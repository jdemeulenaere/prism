## ADDED Requirements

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
