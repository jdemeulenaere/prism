# strings Specification

## Purpose
What a `String` is and does: an immutable, shared sequence of UTF-16 units with Kotlin's semantics, stored as UTF-8 that foreign code can borrow, with the positions, comparisons, runtime entries and library functions that follow from it.

## Requirements

### Requirement: Strings Are Sequences of UTF-16 Units
`s.length` MUST be the number of UTF-16 units of `s`, and `s[i]` the unit at `i`, counting from 0, as a `Char`. Every position a string function takes or returns MUST be such an offset. A scalar value outside the Basic Multilingual Plane MUST count as two units, a high surrogate followed by a low one. An index outside `0..<s.length` MUST raise the runtime error "string index <i> out of range for length <n>", with `n` in units.

#### Scenario: A character outside the basic plane is two units
- **WHEN** `fun main() { val s = "a🚀b"; println(s.length); println(s[0]); println(s[3]); println(s[1] == '\uD83D'); println(s[2] == '\uDE80') }` runs
- **THEN** it prints `4`, `a`, `b`, `true` and `true`

#### Scenario: Text of the basic plane keeps its positions
- **WHEN** `fun main() { val s = "日本語"; println(s.length); println(s[2]); println("naïve".length) }` runs
- **THEN** it prints `3`, `語` and `5`

#### Scenario: An index past the last unit
- **WHEN** `fun main() { val s = "🚀"; println(s[1] == '\uDE80'); println(s[2]) }` runs
- **THEN** stdout holds `true`, stderr holds `IndexOutOfBoundsException: Index 2 out of bounds for length 2` and the location of `s[2]`, and the exit status is 101

### Requirement: A Char Is One UTF-16 Unit
A `Char` MUST be one UTF-16 unit, from 0 to 65,535, and MAY be a surrogate. Two `Char`s MUST be equal and ordered by their unit. The text form of a `Char`, in `print`, a template and `toString()`, MUST be the UTF-8 encoding of its unit; a surrogate printed on its own MUST be written as U+FFFD.

#### Scenario: A surrogate prints as the replacement character
- **WHEN** `fun main() { val s = "🚀"; println(s[0]); println(s[0] < s[1]); println(s[0].toString().length) }` runs
- **THEN** it prints `�` (U+FFFD), `true` and `1`

#### Scenario: The halves of a pair joined print as their character
- **WHEN** `fun main() { val s = "🚀"; println(s[0].toString() + s[1].toString()); println("${s[0]}${s[1]}" == s) }` runs
- **THEN** it prints `🚀` and `true`

### Requirement: A String May Hold a Lone Surrogate
A string MUST be able to hold a surrogate that is not half of a pair, which `substring`, `Char.toString()` and concatenation can produce. Such a string MUST have the length, the units, the equality, the order and the hash that its units give. Printed, each lone surrogate MUST be written as U+FFFD.

#### Scenario: A substring that cuts a pair
- **WHEN** `fun main() { val s = "a🚀"; val t = s.substring(0, 2); println(t.length); println(t[1] == '\uD83D'); println(t); println(t == "a" + s[2].toString()) }` runs with `--check-allocations`
- **THEN** it prints `2`, `true`, `a�` and `false`, and the exit status is 0

### Requirement: Surrogate Halves That Meet Become a Pair
Where an operation puts a high surrogate directly before a low surrogate (a concatenation, a template, `repeat`, `replace`, a string made from UTF-16), the result MUST hold the scalar value they encode: it MUST be equal to the same text written as one literal, and have its hash and its length.

#### Scenario: A pair cut and joined again
- **WHEN** `fun main() { val s = "🚀"; val a = s.substring(0, 1); val b = s.substring(1, 2); val j = a + b; println(j == s); println(j.length); println(j.hashCode() == s.hashCode()); println(j) }` runs with `--check-allocations`
- **THEN** it prints `true`, `2`, `true` and `🚀`, and the exit status is 0

#### Scenario: Halves joined by a template across an empty part
- **WHEN** `fun main() { val s = "🚀"; val e = ""; println("${s[0]}$e${s[1]}" == s); println((s.substring(1) + s.substring(0, 1)).repeat(2).substring(1, 3) == s) }` runs
- **THEN** it prints `true` and `true`

### Requirement: Strings Are Ordered by Unit
`a.compareTo(b)` on two strings MUST compare them unit by unit and give the difference of the first two units that differ, else the difference of the lengths. `<`, `<=`, `>` and `>=` on two strings MUST compare that result with zero. A scalar value above U+FFFF therefore orders before one from U+E000 to U+FFFF, as in Kotlin.

#### Scenario: Ordering strings
- **WHEN** `fun main() { println("apple" < "banana"); println("app".compareTo("apple")); println("b".compareTo("a")); println("a" >= "a") }` runs
- **THEN** it prints `true`, `-2`, `1` and `true`

#### Scenario: Unit order is not scalar order
- **WHEN** `fun main() { println("🚀" < "\uFFFF"); println("🚀".compareTo("\uE000") < 0); println("🚀".substring(0, 1) < "🚀") }` runs
- **THEN** it prints `true`, `true` and `true`: a pair orders by its high surrogate, and a lone high surrogate before the pair it starts

### Requirement: A String's Hash Code Is Kotlin's
`s.hashCode()` MUST be Kotlin's: starting from 0, `h = 31 * h + unit` for each UTF-16 unit, wrapping at 32 bits, as an `Int`. Two equal strings MUST have the same hash, however they were made. `s.toString()` MUST be `s`.

#### Scenario: Hash codes
- **WHEN** `fun main() { println("".hashCode()); println("a".hashCode()); println("hello".hashCode()); println("Hello, World!".hashCode()); println("🚀".hashCode()); println(("hel" + "lo").hashCode() == "hello".toString().hashCode()) }` runs
- **THEN** it prints `0`, `97`, `99162322`, `1498789909`, `1773027` and `true`

### Requirement: Identity of Strings Is Equality
`===` and `!==` with an operand typed `String` or `String?` MUST be `E4002`, with help naming `==`, as on a data class of values (`classes`): in Kotlin two equal strings made apart are distinct objects, and Prism gives a string no identity typed code may test. On two strings held in an `Any`, `a === b` and `a !== b` MUST be `a == b` and `a != b`: a program MUST NOT be able to tell a literal from an equal string made at run time.

#### Scenario: Equal strings are identical
- **WHEN** `fun main() { val a = "ab"; val b = "a" + "b"; val x: Any = a; val y: Any = b; println(x === y); val z: Any = "ac"; println(x !== z) }` runs with `--check-allocations`
- **THEN** it prints `true` and `true`, and the exit status is 0

#### Scenario: Identity of typed strings rejected
- **WHEN** `fun f(a: String, b: String?): Boolean = a === b` and `fun g(a: String): Boolean = a !== "x"` are checked
- **THEN** the type checker emits `E4002` for each, with help suggesting `a == b` and `a != "x"`

### Requirement: Positions Are Found in Bounded Time
`length` MUST take constant time. Finding a position MUST take constant time in ASCII text, and in other text a time bounded by a constant number of units walked, whatever the string's length. What gives this bound MUST be part of the string when it is made: no operation changes a string, and nothing about one is cached elsewhere. A benchmark MUST report indexing against targets; it MUST NOT fail a test run on time alone.

#### Scenario: Every position of a text with an index
- **WHEN** `fun main() { val s = "aé日🚀".repeat(60); var ok = 0; for (i in 0..<s.length) { if (s[i] == s[i % 5]) { ok += 1 } }; println(s.length); println(ok); println(s.substring(295) == "aé日🚀"); println(s.indexOf("🚀a", 250)) }` runs with `--check-allocations`
- **THEN** it prints `300`, `300`, `true` and `253`, and the exit status is 0

#### Scenario: The string benchmark
- **WHEN** `cargo test --release -p prism-cli --test string_timing -- --ignored --nocapture` runs
- **THEN** it reports the nanoseconds of a sequential and of a random `s[i]` over ASCII, Latin, CJK and emoji texts of 2,000 and of 200,000 units, against 3 ns for sequential ASCII, 20 ns for the other sequential figures and 45 ns for every random one, and the cost of a share of a string against a share of an object

### Requirement: A String Holds at Most 2,147,483,647 Bytes
A string whose text would be longer than 2,147,483,647 bytes MUST NOT be made, whatever its length in units (execution, "Lists and Strings Hold at Most the Largest Int"): the operation that would make it, a `repeat`, a `replace` or a case mapping as well as a concatenation or a template, MUST raise the runtime error `out of memory`, before it allocates. Every unit takes at least one byte, so `length` is then an exact `Int`.

#### Scenario: A repeat past the limit
- **WHEN** `fun main() { val s = "ab".repeat(1073741824); println(s.length) }` runs
- **THEN** stdout is empty, stderr holds `panic: out of memory`, and the exit status is 101

### Requirement: Substrings
`s.substring(startIndex, endIndex)` MUST be the units of `s` from `startIndex` to `endIndex` exclusive, and `s.substring(startIndex)` those to the end. `take(n)`, `drop(n)`, `takeLast(n)` and `dropLast(n)` MUST be the substrings Kotlin gives, with `n` capped at the length. A range outside `0..length`, or whose start is after its end, MUST raise the located runtime error `string range <start>..<end> out of range for length <n>`.

#### Scenario: Substrings by unit offsets
- **WHEN** `fun main() { val s = "hello, wörld"; println(s.substring(7)); println(s.substring(0, 5)); println(s.take(2)); println(s.drop(7)); println(s.takeLast(3)); println(s.dropLast(7)); println(s.take(99)) }` runs with `--check-allocations`
- **THEN** it prints `wörld`, `hello`, `he`, `wörld`, `rld`, `hello` and `hello, wörld`, and the exit status is 0

#### Scenario: A range out of range
- **WHEN** `fun main() { val s = "abc"; println(s.substring(1, 3)); println(s.substring(2, 5)) }` runs
- **THEN** stdout holds `bc`, stderr holds `IndexOutOfBoundsException: Range 2..5 out of bounds for length 3` and the location of the call, and the exit status is 101

### Requirement: Searching a String
`s.indexOf(x, startIndex, ignoreCase)` and `s.lastIndexOf(x, startIndex, ignoreCase)`, for a `String` or a `Char` `x`, MUST give the unit offset of the first occurrence at or after `startIndex`, or of the last at or before it, or -1. `startIndex` defaults to 0, or to the last index, and is coerced into range; `ignoreCase` defaults to `false`. `contains(x, ignoreCase)` MUST be `indexOf(x, 0, ignoreCase) >= 0`. An empty string is found at `startIndex`.

#### Scenario: Searching ASCII text
- **WHEN** `fun main() { val s = "one two one"; println(s.indexOf("one")); println(s.indexOf("one", 1)); println(s.lastIndexOf("one")); println(s.indexOf('t')); println(s.indexOf("three")); println(s.contains("TWO")); println(s.contains("TWO", ignoreCase = true)); println(s.indexOf("")) }` runs
- **THEN** it prints `0`, `8`, `8`, `4`, `-1`, `false`, `true` and `0`

#### Scenario: Positions in text that is not ASCII
- **WHEN** `fun main() { val s = "naïve 🚀 café"; println(s.indexOf("🚀")); println(s.indexOf("café")); println(s.lastIndexOf('é')); println(s.indexOf('a', 2)) }` runs
- **THEN** it prints `6`, `9`, `12` and `10`

### Requirement: Prefixes, Suffixes and Regions
`startsWith(prefix)`, `endsWith(suffix)` and `regionMatches(thisOffset, other, otherOffset, length)` MUST compare units, each with `ignoreCase` defaulting to `false`; `startsWith` and `endsWith` also take a `Char`. A region outside either string MUST be `false`, not an error. `a.equals(b, ignoreCase)` MUST compare whole strings. With `ignoreCase`, two units match when they are equal or when their one-unit uppercase or lowercase mappings are.

#### Scenario: Prefixes, suffixes and regions
- **WHEN** `fun main() { val s = "Hello.kt"; println(s.startsWith("Hell")); println(s.endsWith(".KT")); println(s.endsWith(".KT", ignoreCase = true)); println(s.startsWith('H')); println(s.regionMatches(5, "x.kt", 1, 3)); println(s.regionMatches(6, "kt!", 0, 3)); println(s.equals("HELLO.KT", ignoreCase = true)) }` runs
- **THEN** it prints `true`, `false`, `true`, `true`, `true`, `false` and `true`

### Requirement: Ignoring Case Compares Scalars Where Units Differ
With `ignoreCase`, two units that do not match MUST be compared again, as the JVM does, as the scalars they belong to: a surrogate joined with its other half when that half is inside the same region. So a letter outside the Basic Multilingual Plane matches its other case in `equals`, `regionMatches`, `indexOf`, `lastIndexOf`, `contains`, `startsWith`, `endsWith` and `replace` of a `String`.

#### Scenario: Letters outside the basic plane ignoring case
- **WHEN** `fun main() { val small = "x\uD801\uDC28y"; val capital = "X\uD801\uDC00Y"; println(small.equals(capital, ignoreCase = true)); println(small.contains("\uD801\uDC00", ignoreCase = true)); println(small.regionMatches(2, capital, 2, 1, ignoreCase = true)); println(small.replace("\uD801\uDC00", "-", ignoreCase = true)) }` runs, with DESERET SMALL LETTER LONG I and its capital, whose high halves are equal
- **THEN** it prints `true`, `true`, `false` (a region of the low halves alone) and `x-y`

### Requirement: Before and After a Delimiter
`substringBefore(d)`, `substringAfter(d)`, `substringBeforeLast(d)` and `substringAfterLast(d)`, for a `String` or `Char` delimiter `d`, MUST give the part of the string before or after the first or the last occurrence of `d`, and, when `d` does not occur, their second argument `missingDelimiterValue`, which defaults to the string itself.

#### Scenario: Parts of a path
- **WHEN** `fun main() { val p = "src/main/app.prism"; println(p.substringBefore("/")); println(p.substringAfter("/")); println(p.substringBeforeLast('/')); println(p.substringAfterLast('.')); println(p.substringAfter("?")); println(p.substringAfter("?", "none")) }` runs with `--check-allocations`
- **THEN** it prints `src`, `main/app.prism`, `src/main`, `prism`, `src/main/app.prism` and `none`, and the exit status is 0

### Requirement: Whitespace and Trimming
`Char.isWhitespace()` MUST be `true` exactly for Kotlin's whitespace: U+0009 to U+000D, U+001C to U+0020, U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F and U+3000. `trim()`, `trimStart()` and `trimEnd()` MUST remove such units from both ends, the start or the end of a string.

#### Scenario: Trimming
- **WHEN** `fun main() { val s = "\t hello \u00A0\n"; println(s.trim()); println(s.trimStart().length); println(s.trimEnd().length); println('\u3000'.isWhitespace()); println('_'.isWhitespace()) }` runs with `--check-allocations`
- **THEN** it prints `hello`, `8`, `7`, `true` and `false`, and the exit status is 0

### Requirement: Empty and Blank Tests
`isEmpty()` and `isNotEmpty()` MUST test whether the length is 0, and `isBlank()` and `isNotBlank()` whether every unit is whitespace, an empty string being blank. `ifEmpty { }` and `ifBlank { }` MUST give the string itself, or the result of their lambda when the string is empty or blank; the lambda runs at most once.

#### Scenario: Empty and blank
- **WHEN** `fun main() { println("".isEmpty()); println(" ".isEmpty()); println(" \t".isBlank()); println(" a ".isNotBlank()); println("".ifEmpty { "none" }); println("x".ifEmpty { "none" }); println("  ".ifBlank { "blank" }) }` runs
- **THEN** it prints `true`, `false`, `true`, `true`, `none`, `x` and `blank`

### Requirement: Case Conversion
`lowercase()` and `uppercase()` MUST apply Unicode's full case mappings to a string, without a locale: a unit may become several, and a lone surrogate is unchanged. A string that the mapping does not change MUST be given back as it is.

#### Scenario: Case of ASCII and other text
- **WHEN** `fun main() { println("Hello, World".uppercase()); println("ÉCOLE Été".lowercase()); println("straße".uppercase()); println("abc".lowercase() == "abc") }` runs with `--check-allocations`
- **THEN** it prints `HELLO, WORLD`, `école été`, `STRASSE` and `true`, and the exit status is 0

### Requirement: Replacing, Repeating and Padding
`replace(oldValue, newValue, ignoreCase)` MUST replace every occurrence of a `String` or a `Char`, from the start and without overlap, and give the string itself when nothing occurs; an empty `oldValue` matches before each unit and at the end. `repeat(n)` MUST be `n` copies, the empty string for 0 and a located runtime error for a negative `n`. `padStart(length, padChar)` and `padEnd(length, padChar)` MUST pad with `padChar`, a space by default, up to `length` units.

#### Scenario: Replace, repeat and pad
- **WHEN** `fun main() { println("a-b-c".replace("-", "+")); println("aaa".replace("aa", "b")); println("ab".replace("", "-")); println("Tea".replace('T', 's', ignoreCase = true)); println("ab".repeat(3)); println("ab".repeat(0).length); println("7".padStart(3, '0')); println("ab".padEnd(4) + "|") }` runs with `--check-allocations`
- **THEN** it prints `a+b+c`, `ba`, `-a-b-`, `sea`, `ababab`, `0`, `007` and `ab  |`, and the exit status is 0

#### Scenario: A negative repeat
- **WHEN** `fun main() { println("ab".repeat(-1)) }` runs
- **THEN** stderr holds `IllegalArgumentException: repeat count -1 is less than zero` and the location of the call, and the exit status is 101

### Requirement: Characters by Position
`getOrNull(i)` MUST be the unit at `i` or `null` out of range. `first()` and `last()` MUST be the first and last units, and a located runtime error on an empty string; `firstOrNull()` and `lastOrNull()` give `null` there. `lastIndex` MUST be `length - 1` and `indices` the range `0..<length`.

#### Scenario: Ends and indices
- **WHEN** `fun main() { val s = "abc"; println(s.first()); println(s.last()); println(s.lastIndex); println(s.getOrNull(3) == null); println("".firstOrNull() == null); var n = 0; for (i in s.indices) { n += i }; println(n) }` runs
- **THEN** it prints `a`, `c`, `2`, `true`, `true` and `3`

### Requirement: Strings Convert to Numbers
`toIntOrNull()` MUST give the `Int` that a decimal text of digits with an optional leading `+` or `-` writes, and `null` for any other text or a value outside `Int`. `toDoubleOrNull()` MUST accept what Kotlin's does for decimal and exponent notation, `NaN` and `Infinity`. `toInt()` and `toDouble()` MUST give the same values, and raise the located runtime error `number format: "<text>"` where the others give `null`.

#### Scenario: Parsing numbers
- **WHEN** `fun main() { println("42".toIntOrNull() ?: -1); println("-7".toInt()); println("4x".toIntOrNull() == null); println("".toIntOrNull() == null); println("1.5e2".toDoubleOrNull() ?: 0.0); println(" 1".toIntOrNull() == null); println("x".toInt()) }` runs
- **THEN** stdout holds `42`, `-7`, `true`, `true`, `150.0` and `true`, stderr holds `NumberFormatException: For input string: "x"` and the location of the call, and the exit status is 101

### Requirement: Digits of Other Scripts
A digit of `toIntOrNull()` and `toInt()` MUST be any unit the JVM's `Character.digit(c, 10)` reads, as Kotlin's: the ASCII digits and the other decimal digits of the Basic Multilingual Plane.

#### Scenario: Digits of other scripts
- **WHEN** `fun main() { println("\u0663".toIntOrNull() ?: -1); println("-\u0661\u0662".toInt()); println("\uFF19\u0669".toIntOrNull() ?: -1); println("\u0669\u066A".toIntOrNull() == null) }` runs, with Arabic-Indic, fullwidth and Arabic-Indic digits and the Arabic percent sign
- **THEN** it prints `3`, `-12`, `99` and `true`

### Requirement: Kotlin's Members of String Are Members
`length`, `s[i]`, `+`, `==`, `compareTo`, `hashCode()` and `toString()` MUST be usable on a `String` in every file without an import, through reference layers, and before any extension: the last three are declared by the library's member file of the primitives. A workspace extension named as one of them on `String` MUST be `E4010`.

#### Scenario: Members need no import
- **WHEN** a file with no import declares `fun f(a: String, b: &String): Int = a.compareTo(b) + a.hashCode() + a.toString().length + (if (a < b) 1 else 0)`
- **THEN** the file passes `prism check`

#### Scenario: An extension named as a member
- **WHEN** `operator fun String.compareTo(other: String): Int = 0` is checked
- **THEN** the type checker emits `E4010`

### Requirement: Other String Functions Are Imported by File
Every string function that is not a member MUST be declared in a library file that a program imports, one family of functions per file, and no such file MUST exceed 200 lines. A use without its import MUST be the error of any unresolved member, with help naming the file to import. Importing one family MUST NOT bring the names of another.

#### Scenario: A function used without its import
- **WHEN** a file whose only import brings `println` declares `fun main() { println(" a ".trim()) }`
- **THEN** `prism check` reports the error of an unresolved member at `trim`, with help naming the library file that declares it, and the same file with that import prints `a`

### Requirement: Foreign Code Makes and Borrows Strings
The runtime table MUST give foreign code four entries: a string from valid UTF-8, a string from UTF-16 (pairs joined, lone surrogates kept), the address and byte length of a string's text when it holds no lone surrogate (null otherwise), and a copy of any string's text into the caller's buffer with U+FFFD for each lone surrogate. A lent text MUST stay valid and unchanged for as long as the caller holds a reference to its string.

#### Scenario: A string made from UTF-8 and lent back
- **WHEN** a Rust test of the runtime makes a string from the UTF-8 of `"héllo 🚀"` through the table, asks for its text, and compares it
- **THEN** the text is lent as the same bytes, its length in units is 8, and after the reference is released under the allocation check no allocation is live

#### Scenario: A string with a lone surrogate is not lent
- **WHEN** a Rust test of the runtime makes a string from the UTF-16 units `0x61, 0xD83D` and from `0xD83D, 0xDE80`
- **THEN** the first is not lent, and its copy is `a` followed by U+FFFD in 4 bytes; the second is lent as the four bytes of `🚀`

### Requirement: Scenarios Written Before Strings Were Shared
A scenario of these specifications in which a program is rejected because a `String` or `String?` is moved, taken out of a place, captured or kept (`E5001`, `E4017`, `E5005`, `E4028`, `E5007` or `E4037` about that string) MUST be read as accepting that use: the string is shared. Its fixture MUST keep its name, run the program under the allocation check and pin its output. What the scenario states about a value of another type stands, and a moved string place in a dump reads as a shared one.

#### Scenario: A scenario about a moved string
- **WHEN** the scenario "Moving a non-Copy field rejected" of `ownership` says that `val n = u.name` is `E4017` for a field `name: String`, and "Help for a field that cannot be cloned" that `s.token` is `E4017` for a field of a struct type
- **THEN** the fixture of the first passes `prism check` and runs, and the fixture of the second still expects `E4017`

### Requirement: Splitting Text Into Lists
`/prism/text/split` MUST declare Kotlin's `split(vararg delimiters: String, ignoreCase: Boolean = false, limit: Int = 0): List<String>`, `/prism/text/lines` `lines(): List<String>` (splitting at `\r\n`, `\n` and `\r`), and `/prism/text/to_list` `String.toList(): List<Char>`, each giving Kotlin's parts, empty parts kept.

#### Scenario: Kotlin's parts
- **WHEN** `fun main() { println("a,b,,c".split(",")); println("a\nb\r\nc".lines()); println("a-b-c".split("-", limit = 2)); println("ab".toList()) }` runs with `--check-allocations`
- **THEN** stdout is `[a, b, , c]`, `[a, b, c]`, `[a, b-c]` and `[a, b]`, as Kotlin 2.1, and the exit status is 0
