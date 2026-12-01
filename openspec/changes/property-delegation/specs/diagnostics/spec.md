## MODIFIED Requirements

### Requirement: Unresolved Library Names Suggest Their Import
When a bare name, type name (`E4001`), member/extension (`E4006`) or missing operator (`E4002`) is not found, and a public library declaration matches, the diagnostic MUST carry one help line per file naming its import (`import /prism/core/k_property`, `import /prism/core/lazy`, `import /prism/core/exceptions`, `import /prism/core/preconditions`). An extension MUST match only when its receiver type constructor is the receiver's, a library type or a type parameter.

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

#### Scenario: An unimported precondition or use
- **WHEN** a file without importing `/prism/core/preconditions` calls `require(true)` or `res.use { it }`
- **THEN** `prism check` reports `E4001` for `require` and `E4006` for `use`, each with help naming `import /prism/core/preconditions`

#### Scenario: An unimported KProperty or lazy
- **WHEN** a file without importing `/prism/core/k_property` or `/prism/core/lazy` names `KProperty<*>` or calls `lazy { 1 }`
- **THEN** `prism check` reports `E4001` for `KProperty` with help naming `import /prism/core/k_property` and `E4001` for `lazy` with help naming `import /prism/core/lazy`

## ADDED Requirements

### Requirement: Delegation Errors Use Existing Codes
Property delegation MUST use existing catalog codes without adding new codes: unsupported `by` forms MUST be `E2001`, invalid `operator fun getValue`/`setValue` declarations MUST be `E4035`, missing or incompatible `getValue`/`setValue` at `by` MUST be `E4002`, direct early reads of a delegated class property MUST be `E4042`, and exported unannotated delegated class properties MUST be `E4043`.

#### Scenario: Delegation diagnostics carry their catalog codes
- **WHEN** files trigger an unsupported `by` form, an invalid `operator fun getValue`, a missing `getValue` at `by`, and a direct early read of a delegated class property
- **THEN** the compiler reports `E2001`, `E4035`, `E4002` and `E4042` respectively
