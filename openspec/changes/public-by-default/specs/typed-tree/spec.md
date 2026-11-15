## ADDED Requirements

### Requirement: The Dump Shows a Visibility That Is Not the Default
`prism dump-typed-tree` MUST print the visibility of a function, value, struct or enum before it only when it is not `public`: `private`, `internal` or `package`. A declaration without a modifier and one marked `public` MUST print alike, with no prefix.

#### Scenario: Visibility prefixes of the dump
- **WHEN** `prism dump-typed-tree` runs on a file declaring `fun a(): Int = 1`, `public fun b(): Int = 2`, `private fun c(): Int = 3` and `internal fun d(): Int = 4`
- **THEN** its items start with `fun main::a`, `fun main::b`, `private fun main::c` and `internal fun main::d`
