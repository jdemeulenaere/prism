# Spec Delta: syntax

## ADDED Requirements

### Requirement: When Subject Declarations
The subject of a `when` MAY be a declaration `val name = expression` or `val name: Type = expression` between its parentheses, as in Kotlin. `var`, a missing initializer, and a destructuring declaration there MUST be `E2001`. The formatter prints the declaration as a local's (`formatting`), and the type checker binds it (`patterns`, "A When May Declare Its Subject").

#### Scenario: Parsing a declared subject
- **WHEN** parsing `fun f(): Int = when (val s = find()) { null -> 0; else -> 1 }` and `fun g(): Int = when (val n: Int? = pick()) { null -> 0; else -> 1 }`
- **THEN** each `when` holds a subject declaration with its name, its optional type and its initializer, and its branches as any `when` with a subject

#### Scenario: Malformed subject declarations rejected
- **WHEN** parsing `when (var s = find()) { else -> 1 }`, `when (val s) { else -> 1 }` or `when (val (a, b) = pair()) { else -> 1 }` in a function body
- **THEN** the parser reports `E2001` for each, saying that a `when` subject declares one `val` with an initializer
