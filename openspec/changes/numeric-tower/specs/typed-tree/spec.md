## ADDED Requirements

### Requirement: Number Literals and Conversions in the Typed Tree
Every number literal node MUST have its number type, and an `Int` literal-only expression widened to an expected `Long` a number coercion around it. An operand converted for a mixed operation MUST be wrapped in a number coercion (`coerce number`) whose node has the type it is converted to, and a written conversion (`n.toLong()`) MUST be a call of the built-in `convertNumber` of the target type; both lower to one conversion (mir, "Number Conversions Are Rvalues").

#### Scenario: Literals and a converted operand
- **WHEN** `prism dump-typed-tree` runs on `fun f(n: Int): Long { val day: Long = 24 * 60; return n + day }`
- **THEN** both literals and their product have type `Int`, the product is wrapped in `coerce number` of type `Long`, and the sum has type `Long` with `n` wrapped in `coerce number` of type `Long`

#### Scenario: A written conversion is the same built-in
- **WHEN** `prism dump-typed-tree` runs on `fun f(n: Int): Long = n.toLong()`
- **THEN** the body is a call of `builtin convertNumber` of type `Long` on the binding `n`
