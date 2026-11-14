## ADDED Requirements

### Requirement: Division by Zero Stands for ArithmeticException
Until errors can be caught (`exceptions-surface`), `/` or `%` of any integer type by zero MUST be the located runtime error `division by zero` of "Runtime Errors End the Program". It is the error Kotlin reports as `ArithmeticException` with the message `/ by zero`, which it MUST become when exceptions exist.

#### Scenario: Division by zero of a Long
- **WHEN** `app/main.prism` declares `fun zero(): Long = 0` on line 2 and `fun main() { println(7L % zero()) }` on line 3, with `7L % zero()` starting at column 22
- **THEN** stderr is exactly `panic: division by zero` and `  at app/main.prism:3:22`, each followed by a newline, and the exit status is 101

### Requirement: Conversions Between Number Types
A conversion between integer types MUST keep the low bits of the value, sign-extending when it widens. An integer to `Float` or `Double` MUST give the nearest value, ties to even. `Float` or `Double` to `Int` or `Long` MUST truncate toward zero, giving `0` for NaN and the type's limit beyond it. `Float` to `Double` MUST be exact, and `Double` to `Float` the nearest value. None MUST raise a runtime error.

#### Scenario: Converting between number types
- **WHEN** `fun main() { println(300.toByte()); println((-1).toLong()); println(3000000000.toInt()); println(1e10.toLong()); println(1e19.toLong()); println(16777217.toFloat()); println(0.1f.toDouble()); println(0.1.toFloat()); println((0f / 0f).toLong()); println(70000.toShort()) }` runs with `--check-allocations`
- **THEN** stdout is `44`, `-1`, `-1294967296`, `10000000000`, `9223372036854775807`, `1.6777216E7`, `0.10000000149011612`, `0.1`, `0` and `4464`, one per line, and the exit status is 0

### Requirement: Float Arithmetic
`Float` arithmetic MUST follow IEEE 754 binary32 with rounding to nearest, each operation's result being a `Float`, and MUST never raise a runtime error. `%` and comparisons with NaN MUST behave as "Double Arithmetic" states for `Double`.

#### Scenario: Float results
- **WHEN** a program prints `0.1f + 0.2f`, `1f / 3f`, `16777216f + 1f`, `-7.5f % 2f`, `1f / 0f` and, for `val n = 0f / 0f`, `n == n`
- **THEN** it prints `0.3`, `0.33333334`, `1.6777216E7`, `-1.5`, `Infinity` and `false`

#### Scenario: Mixed operands run at the wider type
- **WHEN** a program prints `1 + 2.5f`, `2 * 1.5`, `3000000000 + 1`, `7 / 2`, `7 / 2.0` and `1L + 1.5f`
- **THEN** it prints `3.5`, `3.0`, `3000000001`, `3`, `3.5` and `2.5`

### Requirement: Float Text Form
A `Float` MUST be written as Kotlin writes it (Java's `Float.toString`): the shortest decimal that reads back as the same `Float`, with at least one digit after the point, in scientific notation when its magnitude is at least 10^7 or below 10^-3, and as `NaN`, `Infinity`, `-Infinity` and `-0.0` for those values.

#### Scenario: Printing floats
- **WHEN** a program prints `1f`, `0.1f`, `1.1f`, `10000000f`, `0.0001f`, `3.4028235e38f`, `1.4e-45f` and `-0f`, each with `println`
- **THEN** stdout holds the lines `1.0`, `0.1`, `1.1`, `1.0E7`, `1.0E-4`, `3.4028235E38`, `1.4E-45` and `-0.0`

### Requirement: Bit Operations
`and`, `or` and `xor` MUST combine the bits of their operands, and `inv()` MUST flip every bit. `shl` MUST shift left, `shr` right copying the sign bit, and `ushr` right filling with zeros, by the low 5 bits of the count for an `Int` and the low 6 for a `Long`. On `Bool`s, `and`, `or` and `xor` MUST evaluate both operands.

#### Scenario: Bit functions
- **WHEN** `fun main() { println(1 shl 33); println(1L shl 33); println(-8 shr 1); println(-8 ushr 28); println(-1L ushr 60); println(0xFF and 0x0F); println(1 or 6 xor 2); println(0.inv()); println(5.shl(1)) }` runs
- **THEN** stdout is `2`, `8589934592`, `-4`, `15`, `15`, `15`, `5`, `-1` and `10`, one per line

#### Scenario: Boolean bit functions evaluate both sides
- **WHEN** `fun t(): Bool { println("t"); return true }` is declared and `fun main() { println(false and t()); println(true or t()); println(true xor t()) }` runs
- **THEN** stdout is `t`, `false`, `t`, `true`, `t` and `false`, one per line

### Requirement: Character Codes
`c.code` MUST be the Unicode scalar value of the `Char` `c`. `n.toChar()` MUST be the `Char` whose code is the low 16 bits of `n`; `c + n` and `c - n` the `Char` whose code is the low 16 bits of the sum or difference; and `c - d` the difference of the codes. A `Char` whose code is a surrogate (`0xD800` to `0xDFFF`) MUST be a value like any other, written as U+FFFD wherever it becomes text.

#### Scenario: Codes of characters
- **WHEN** `fun main() { println('a'.code); println(97.toChar()); println('a' + 1); println('z' - 'a'); println('7' - '0'); println(65601.toChar()); println(0xD800.toChar().code); println(0xD800.toChar()) }` runs with `--check-allocations`
- **THEN** stdout is `97`, `a`, `b`, `25`, `7`, `A`, `55296` and the replacement character U+FFFD, one per line, and the exit status is 0

### Requirement: Lists and Strings Hold at Most the Largest Int
A list MUST hold at most 2,147,483,647 elements and a string at most 2,147,483,647 bytes of text, so that `size` and `length` are exact `Int`s. An operation that would pass the limit (`add`, `insert`, a call building a vararg's list, a concatenation, a template) MUST raise the runtime error "out of memory".

#### Scenario: A list at the limit
- **WHEN** a Rust test of the runtime asks for the growth of a list of zero-sized elements whose size is 2,147,483,647, and for a list of capacity 2,147,483,648
- **THEN** each request raises "out of memory", and neither list is given a size or capacity beyond the limit

#### Scenario: A string at the limit
- **WHEN** a Rust test of the runtime asks for the concatenation of two strings whose recorded lengths total 2,147,483,648 bytes
- **THEN** the request raises "out of memory" before any byte is copied

## MODIFIED Requirements

### Requirement: Integer Arithmetic
`Byte`, `Short`, `Int` and `Long` MUST be two's complement integers of 8, 16, 32 and 64 bits. `+`, `-`, `*` and unary `-` MUST wrap, keeping the low bits of the exact result. `/` and `%` by zero MUST raise "division by zero". `/` MUST truncate toward zero and `%` MUST take the sign of the dividend; the smallest value `/ -1` MUST be itself, and `% -1` MUST be `0`. Compound assignments MUST behave as their operators.

#### Scenario: Overflowing addition
- **WHEN** `fun main() { val big = 2147483647; println(big + 1); println(2) }` runs
- **THEN** stdout is `-2147483648` and `2`, one per line, stderr is empty, and the exit status is 0

#### Scenario: Overflow in every form
- **WHEN** a program prints `2147483647 * 2`, or `-2147483647 - 2`, or `-m` or `m / -1` for `val m = -2147483647 - 1`, or `n` after `var n = 2147483647; n += 1`
- **THEN** it prints `-2`, `2147483647`, `-2147483648`, `-2147483648` and `-2147483648` respectively, and exits with status 0

#### Scenario: Division by zero
- **WHEN** `fun zero(): Int = 0` is declared and a program evaluates `7 / zero()`, or `7 % zero()`
- **THEN** it raises "division by zero" and exits with status 101

#### Scenario: Truncating division and remainder
- **WHEN** a program prints `-7 / 2`, `-7 % 2`, `7 % -2` and `m % -1` for `val m = -2147483647 - 1`
- **THEN** it prints `-3`, `-1`, `1` and `0`

#### Scenario: Each width wraps at its own limit
- **WHEN** `fun main() { val big = 9223372036854775807; println(big + 1); println(3000000000 * 3); val b: Byte = 127; println((b + 1).toByte()); val s: Short = -32768; println((s - 1).toShort()) }` runs
- **THEN** stdout is `-9223372036854775808`, `9000000000`, `-128` and `32767`, one per line, and the exit status is 0

### Requirement: Int and Double Conversions
`n.toDouble()` MUST give the `Double` nearest to the `Int` `n`, rounding to nearest even. `d.toInt()` MUST give the `Double` `d` truncated toward zero, `0` for NaN, `Int`'s maximum for values at or above it, positive infinity included, and `Int`'s minimum for values at or below it. Neither MUST raise a runtime error.

#### Scenario: Converting numbers
- **WHEN** a file importing `/prism/core` runs `fun main() { println(7.toDouble() / 2.0); println((3.9).toInt()); println((-3.9).toInt()); println((0.0 / 0.0).toInt()); println((1.0 / 0.0).toInt()); println((-1.0 / 0.0).toInt()) }` with `--check-allocations`
- **THEN** stdout is `3.5`, `3`, `-3`, `0`, `2147483647` and `-2147483648`, one per line, and the exit status is 0

### Requirement: Runtime Errors in Library Code
A runtime error raised by code of a library module MUST name its location by the module path followed by `.prism` (`prism/collections.prism`) and the line and column of the failing operation in the library's source. Runtime errors raised by an intrinsic MUST be located at the call in the calling file.

#### Scenario: An overflow inside a library helper
- **WHEN** `fun main() { val xs = listOf(2147483647, 1); println(xs.sumOf { x -> x }) }` runs with `--check-allocations`
- **THEN** stdout is `-2147483648`, stderr is empty and the exit status is 0: the addition in `sumOf`'s body wraps, and library code raises no runtime error for it

#### Scenario: A division by zero inside a library module
- **WHEN** a Rust test adds the library module `prism/test`, whose line 3 declares `public fun half(n: Int, d: Int): Int = n / d`, and a program importing `/prism/test` runs `fun main() { println(half(1, 0)) }`
- **THEN** stderr holds `panic: division by zero` and `  at prism/test.prism:3:<column>`, the column of the division, and the exit status is 101
