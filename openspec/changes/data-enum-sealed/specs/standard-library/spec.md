## ADDED Requirements

### Requirement: Numbers, Characters and Booleans Have hashCode
`hashCode()` MUST be a member of `Int`, `Short`, `Byte`, `Long`, `Float`, `Double`, `Char` and `Boolean`, declared in the scalars' member file, giving Kotlin's hash, the same as the value's hash as a word: the value, `(v xor (v ushr 32)).toInt()` for a `Long`, the bits with a canonical NaN for `Float` and `Double` (folded for `Double`), the code for a `Char`, and 1231 or 1237 for a `Boolean`.

#### Scenario: Hashes of scalars
- **WHEN** a `main` prints `7.hashCode()`, `1234567890123L.hashCode()`, `1.5.hashCode()`, `(0.0 / 0.0).hashCode()`, `'x'.hashCode()` and `true.hashCode()`
- **THEN** stdout is `7`, `1912276436`, `1073217536`, `2146959360`, `120` and `1231`, as Kotlin 2.1 prints them
