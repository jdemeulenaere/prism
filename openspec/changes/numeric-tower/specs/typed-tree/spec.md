## ADDED Requirements

### Requirement: Number Literals and Conversions in the Typed Tree
Every number literal node MUST have its number type, each literal of a literal-only expression under an expected type having that type. An operand converted for a mixed operation MUST be wrapped in a call of the built-in `convertNumber` whose node has the operation's type: the node a written conversion (`n.toLong()`) gives.

#### Scenario: Literals and a converted operand
- **WHEN** `prism dump-typed-tree` runs on `fun f(n: Int): Long { val day: Long = 24 * 60; return n + day }`
- **THEN** both literals and their product have type `Long`, and the sum has type `Long` with `n` wrapped in `builtin convertNumber` of type `Long`

#### Scenario: A written conversion is the same built-in
- **WHEN** `prism dump-typed-tree` runs on `fun f(n: Int): Long = n.toLong()`
- **THEN** the body is a call of `builtin convertNumber` of type `Long` on the binding `n`
