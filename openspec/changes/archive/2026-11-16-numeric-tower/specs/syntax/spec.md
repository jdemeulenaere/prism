## ADDED Requirements

### Requirement: Literal Suffixes
A number literal MAY end in `L`, marking a `Long`, on a decimal, hexadecimal or binary integer, or in `f` or `F`, marking a `Float`, on a base-ten integer or decimal. A lower-case `l` MUST be an error saying to write `L`, and `u`, `U` or `uL` an error saying that unsigned types are not supported, both `E2001`. In a hexadecimal literal `f` MUST be a digit.

#### Scenario: Long and Float suffixes
- **WHEN** tokenizing `1L`, `0xFFL`, `0b101L`, `1_000L`, `1f`, `1.5F` and `1e3f`
- **THEN** the tokenizer emits `Long(1)`, `Long(255)`, `Long(5)`, `Long(1000)`, `Float(1.0)`, `Float(1.5)` and `Float(1000.0)`

#### Scenario: A hexadecimal f is a digit
- **WHEN** tokenizing `0x1f`
- **THEN** the tokenizer emits `Int(31)`

#### Scenario: Unsupported suffixes rejected
- **WHEN** `val a = 1l`, `val b = 1u`, `val c = 1UL` or `val d = 1.5L` is checked
- **THEN** each is rejected with `E2001`, the first saying to write `1L` and the second and third that unsigned types are not supported

### Requirement: Infix Calls of the Bit Functions
After an operand, one of the identifiers `shl`, `shr`, `ushr`, `and`, `or` and `xor` on the operand's line MUST be parsed as an infix call, `a shl b` being the method call `a.shl(b)` written infix. It MUST be left-associative, bind tighter than comparison, equality, the logical operators and `?:`, and looser than a range and arithmetic. Everywhere else the six words MUST stay identifiers.

#### Scenario: Infix calls and their precedence
- **WHEN** parsing `1 shl 2 + 3`, `a and b == c`, `a or b xor c` and `-8 shr 1`
- **THEN** they parse as `1.shl(2 + 3)`, `a.and(b) == c`, `a.or(b).xor(c)` and `(-8).shr(1)`

#### Scenario: The six words are identifiers
- **WHEN** parsing `fun or(xor: Int): Int { val and = xor; val shl = and + 1; return shl }`
- **THEN** it parses, each of the words naming a function, a parameter or a local

#### Scenario: An infix word starts no line
- **WHEN** parsing a block holding `val x = a` and, on the next line, `and(b)`
- **THEN** the block has two statements, a declaration and a call of `and`, as a newline before a binary operator ends the expression

## MODIFIED Requirements

### Requirement: Numeric Literal Formats
The lexer MUST parse decimal integers, hexadecimal, binary, floating-point numbers with fractional decimals, visual digit separators (`_`), and scientific notation. An integer literal MUST be at most the largest `Long`, 9223372036854775807.

#### Scenario: Radix integers with digit separators
- **WHEN** numeric literals are written with prefixes and separators (`0xFF_FF`, `0b1010_0001`)
- **THEN** the tokenizer emits `Int(65535)` and `Int(161)`

#### Scenario: Floating point with scientific notation
- **WHEN** a float literal is written with exponents (`3.14e-2`)
- **THEN** the tokenizer emits `Double(0.0314)`

#### Scenario: Out-of-range numeric literals rejected
- **WHEN** a float literal overflows to infinity (`1e999`) or an integer literal exceeds the `Long` range (`9223372036854775809`)
- **THEN** tokenizer emits an `Error` token instead of an infinite or wrapped value

#### Scenario: Minimum Int literal
- **WHEN** unary minus is applied directly to `9223372036854775808` with no postfix operator after it (`-9223372036854775808`)
- **THEN** the parser produces the literal `-9223372036854775808`, the smallest `Long`, while `9223372036854775808` alone is rejected as out of range; `-2147483648` is the smallest `Int`

#### Scenario: Disambiguation between float and range operator
- **WHEN** integer literal is immediately followed by range operator (`4..10`)
- **THEN** tokenizer emits `Int(4)`, `DotDot`, and `Int(10)` rather than a malformed float
