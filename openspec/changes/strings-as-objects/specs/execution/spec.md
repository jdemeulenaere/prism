# Spec Delta: execution

## ADDED Requirements

### Requirement: Strings Are Freed With Their Last Reference
A string made at run time MUST be freed when the last reference to it is released, at once and exactly once, whichever holder releases it: a binding at the end of its scope, a field with its owner, an element with its list, a word, a kept slot, a text node. A literal MUST never be freed. Under the allocation check a string still referenced when `main` returns MUST be reported with the objects of type `String`.

#### Scenario: One string held by many
- **WHEN** `struct Tag { val text: String }` and `fun make(): List<Tag> { val s = 77.toString(); val xs = listOf(Tag(s), Tag(s)); return xs }` are declared and `fun main() { val xs = make(); val a: Any = xs[0].text; println(xs[1].text + a.toString()) }` runs with `--check-allocations`
- **THEN** it prints `7777`, reports no live allocation and no invalid free, and the exit status is 0

#### Scenario: A literal outlives every holder
- **WHEN** `fun pick(n: Int): String = if (n > 0) "yes" else "no"` is declared and `fun main() { var s = ""; for (i in 0..<1000) { s = pick(i % 2); val t = s }; println(s) }` runs with `--check-allocations`
- **THEN** it prints `yes`, and the exit status is 0

## MODIFIED Requirements

### Requirement: String Length and Characters
`s.length` MUST be the number of UTF-16 units of `s`, and `s[i]` the unit at index `i`, counting units from 0 (`strings`, "Strings Are Sequences of UTF-16 Units"). An index outside `0..<s.length` MUST raise the runtime error "string index <i> out of range for length <n>" at the indexing expression.

#### Scenario: Characters beyond ASCII
- **WHEN** `fun main() { val s = "héllo"; println(s.length); println(s[1]); println(s[4]) }` runs
- **THEN** it prints `5`, `é` and `o`

#### Scenario: An index out of range
- **WHEN** `fun main() { val s = "abc"; println(s[0]); println(s[3]) }` runs
- **THEN** stdout holds `a` and a newline, stderr holds `panic: string index 3 out of range for length 3` and the location of `s[3]`, and the exit status is 101

### Requirement: Cloning Values That Own Storage
`x.clone()` of a value that owns storage MUST give a value that shares no owned memory with it, immutable strings aside, which the clone shares, so that changing or dropping either leaves the other unchanged. When neither its type nor any of its parts has a clone hook (`ownership`), the clone MUST be equal to `x` and MUST run no user code; otherwise the hooks build those parts.

#### Scenario: String clone is independent
- **WHEN** `fun main() { var a = 1.toString(); val b = a.clone(); a = 2.toString(); println(a); println(b) }` runs with `--check-allocations`
- **THEN** it prints `2` and then `1`, writes nothing to stderr and exits with status 0

#### Scenario: Struct clone clones each field
- **WHEN** `struct User : Clone { var name: String, val nick: String? }` is declared and `fun main() { var a = User(1.toString(), 2.toString()); val b = a.clone(); a.name = 3.toString(); println(a.name); println(b.name); println(b.nick == a.nick) }` runs with `--check-allocations`
- **THEN** it prints `3`, `1` and `true`, writes nothing to stderr and exits with status 0

### Requirement: Character Codes
`c.code` MUST be the UTF-16 unit that the `Char` `c` holds (`strings`, "A Char Is One UTF-16 Unit"). `n.toChar()` MUST be the `Char` whose code is the low 16 bits of `n`; `c + n` and `c - n` the `Char` whose code is the low 16 bits of the sum or difference; and `c - d` the difference of the codes. A `Char` whose code is a surrogate (`0xD800` to `0xDFFF`) MUST be a value like any other, written as U+FFFD wherever it becomes text.

#### Scenario: Codes of characters
- **WHEN** `fun main() { println('a'.code); println(97.toChar()); println('a' + 1); println('z' - 'a'); println('7' - '0'); println(65601.toChar()); println(0xD800.toChar().code); println(0xD800.toChar()) }` runs with `--check-allocations`
- **THEN** stdout is `97`, `a`, `b`, `25`, `7`, `A`, `55296` and the replacement character U+FFFD, one per line, and the exit status is 0
