## MODIFIED Requirements

### Requirement: Phase 1 Exported Surface Extraction
The compiler MUST extract each source file's exported ABI surface (`public` and `package` structs, enums and function signatures) from its AST without typechecking function bodies.

#### Scenario: Phase 1 surface extraction
- **WHEN** the compiler extracts the ABI of a source file
- **THEN** it records the file's package and the signatures of its `public` and `package` structs, enums and functions, without typechecking function bodies

#### Scenario: Private symbols excluded from the ABI
- **WHEN** a source file declares functions, structs or enums without a visibility modifier
- **THEN** those declarations are absent from the extracted ABI's exported symbols, and a private struct or enum is recorded only as a reachable type definition, when an export reaches it

#### Scenario: Exported function without explicit return type rejected
- **WHEN** a `public` or `package` function with an expression body omits its return type (`public fun add(a: Int, b: Int) = a + b`)
- **THEN** ABI extraction fails with a missing explicit return type error (`E3001`) naming the function and its visibility, and the type checker does not run on the file

#### Scenario: Exported block body without a return type recorded as Unit
- **WHEN** `lib/log.prism` exports `public fun log(x: Int) { println(x) }` and `package fun Int.show() { }` without return types
- **THEN** ABI extraction records both as returning `Unit`, `prism abi lib/log.prism` prints `: Unit` for each, and the file's ABI hash equals that of the same file with `: Unit` written on both
