# Spec Delta: syntax

## ADDED Requirements

### Requirement: Character Literals Hold One UTF-16 Unit
A character literal MUST hold exactly one UTF-16 unit. A literal whose character is above U+FFFF, written as itself or as `\u{...}`, MUST be `E2001`, with help saying that the character takes two units and can be written as a string. `\uXXXX` MUST accept a surrogate: in a character literal it is that unit.

#### Scenario: Characters of one and of two units
- **WHEN** `val a = 'é'`, `val b = '\uD83D'`, `val c = '\u{20AC}'`, `val d = '🚀'` and `val e = '\u{1F680}'` are tokenized
- **THEN** the first three are character tokens, and the last two are `E2001`, with help naming the string `"🚀"`

### Requirement: Surrogate Escapes in String Literals
In a string literal or a template's text run, a `\uXXXX` escape of a high surrogate followed directly by a `\uXXXX` escape of a low surrogate MUST be the scalar value the pair encodes. A surrogate escape that is not part of such a pair MUST be `E2001`, with help naming the character literal and `toString()`.

#### Scenario: A pair written as two escapes
- **WHEN** `fun main() { val s = "\uD83D\uDE80"; println(s); println(s == "🚀"); println(s.length) }` runs
- **THEN** it prints `🚀`, `true` and `2`

#### Scenario: A lone surrogate escape in a string rejected
- **WHEN** `val s = "a\uD83D"` and `val t = "\uDE80\uD83D"` are tokenized
- **THEN** each is `E2001`, with help naming `'\uD83D'.toString()`
