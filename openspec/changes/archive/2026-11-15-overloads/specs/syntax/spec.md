# Spec Delta: syntax

## ADDED Requirements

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
