## MODIFIED Requirements

### Requirement: Unresolved Library Names Suggest Their Import
When a bare name, type name (`E4001`), or member/extension (`E4006`) is not found, and a public declaration in a library file matches, the diagnostic MUST carry one help line per such file naming its import (`import /prism/core/exceptions` for standard exception classes). A name no library file declares MUST get no such help.

#### Scenario: An unimported library function
- **WHEN** a file without imports declares `fun main() { println(1) }`
- **THEN** `prism check` reports `E4001` for `println` with the help line `'println' is declared by the library module '/prism/core': add 'import /prism/core'`

#### Scenario: An unimported library extension
- **WHEN** a file without imports declares `fun f(xs: &List<Int>): Int = xs.sumOf { x -> x }` and `fun g(n: Int): Int = n.sumOf { x -> x }`, and another declares its own `struct Composition(val n: Int)` and `fun h(c: &Composition): Bool = c.recompose()`
- **THEN** the `E4006` for `sumOf` in `f` carries help naming `import /prism/collections/sum_of`, and those in `g` and `h` carry none, since no library file declares `sumOf` on `Int` or `recompose` on the file's own `Composition`

#### Scenario: An unimported library extension, to
- **WHEN** a file importing only `/prism/core` prints `"a" to 1`
- **THEN** the `E4006` for `to` carries help naming `import /prism/core/pair`, whose function `to` the infix word calls when the receiver has no `to` of its own

#### Scenario: A name the library does not declare
- **WHEN** a file without imports declares `fun main() { printn(1) }`
- **THEN** `prism check` reports `E4001` for `printn` with no help naming an import

#### Scenario: A name of a small library file
- **WHEN** a file that declares `import /prism/compose/material3/text` declares `@Composable fun Screen() { Column { Text("a") } }`
- **THEN** `prism check` reports `E4001` for `Column` with the help line `'Column' is declared by the library module '/prism/compose/layout/column': add 'import /prism/compose/layout/column'`

#### Scenario: An unimported exception class
- **WHEN** a file without imports declares `fun main() { throw IllegalStateException("boom") }`
- **THEN** `prism check` reports `E4001` for `IllegalStateException` with help naming `import /prism/core/exceptions`

## ADDED Requirements

### Requirement: Exception Surface Errors Have Codes
A `throw` operand or `catch` parameter type that is not a non-null subtype of `Throwable` MUST be reported as `E4050` (`NotAThrowable`), added to the catalog. Calling a composable inside a `try` block MUST be `E4008` (`InvalidComposeContext`), and a bare `try` without `catch` or `finally` MUST be `E2001`.

#### Scenario: The catalog lists E4050
- **WHEN** the diagnostics catalog is read
- **THEN** it lists `E4050` (`NotAThrowable`) under `E4xxx` with its meaning
