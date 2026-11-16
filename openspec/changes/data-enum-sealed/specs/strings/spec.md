## MODIFIED Requirements

### Requirement: Identity of Strings Is Equality
`===` and `!==` with an operand typed `String` or `String?` MUST be rejected with `E4002`, with help naming `==`, as on a data class of values (`classes`, "Identity Is Not Tested on a Data Class of Values"): in Kotlin two equal strings made apart are not the same object, and Prism gives a string no identity, so typed code may not ask for one. On two strings held in an `Any`, `a === b` and `a !== b` MUST be `a == b` and `a != b`: a program MUST NOT be able to tell a literal from an equal string made at run time.

#### Scenario: Equal strings are identical
- **WHEN** `fun main() { val a = "ab"; val b = "a" + "b"; val x: Any = a; val y: Any = b; println(x === y); val z: Any = "ac"; println(x !== z) }` runs with `--check-allocations`
- **THEN** it prints `true` and `true`, and the exit status is 0

#### Scenario: Identity of typed strings rejected
- **WHEN** `fun f(a: String, b: String?): Boolean = a === b` and `fun g(a: String): Boolean = a !== "x"` are checked
- **THEN** the type checker emits `E4002` for each, with help suggesting `a == b` and `a != "x"`
