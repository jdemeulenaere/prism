## ADDED Requirements

### Requirement: Splitting Text Into Lists
`/prism/text/split` MUST declare Kotlin's `split(vararg delimiters: String, ignoreCase: Boolean = false, limit: Int = 0): List<String>`, `/prism/text/lines` `lines(): List<String>` (splitting at `\r\n`, `\n` and `\r`), and `/prism/text/to_list` `String.toList(): List<Char>`, each giving Kotlin's parts, empty parts kept.

#### Scenario: Kotlin's parts
- **WHEN** `fun main() { println("a,b,,c".split(",")); println("a\nb\r\nc".lines()); println("a-b-c".split("-", limit = 2)); println("ab".toList()) }` runs with `--check-allocations`
- **THEN** stdout is `[a, b, , c]`, `[a, b, c]`, `[a, b-c]` and `[a, b]`, as Kotlin 2.1, and the exit status is 0
