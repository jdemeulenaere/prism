## MODIFIED Requirements

### Requirement: Unresolved Library Names Suggest Their Import
When a bare name, type name (`E4001`), member/extension (`E4006`) or missing operator (`E4002`) is not found and a public library declaration matches, the diagnostic MUST carry one help line per file naming its import (`k_property`, `lazy`, `exceptions`, `preconditions`, `weak_reference` included). An extension MUST match only when its receiver type constructor is the receiver's, a library type or a type parameter. A name no library file declares MUST get no such help.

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

#### Scenario: An unimported WeakReference
- **WHEN** a file without importing `/prism/core/weak_reference` calls `WeakReference(x)` or names `WeakReference<Node>`
- **THEN** `prism check` reports `E4001` for `WeakReference` with help naming `import /prism/core/weak_reference`

## ADDED Requirements

### Requirement: Weak Reference Errors Use Existing Codes
Misuse of `@Weak` (disallowed target type, disallowed placement, or repeated `@Weak`) MUST be reported as `E4029` in both workspace and library files and MUST NOT be `E3002`. `@Weak` with arguments or a use-site target MUST be `E2001`. Unnarrowed uses of `@Weak` properties or locals MUST carry existing nullability codes (`E4006`, `E4002`, `E4004`, `E4005`, `E4026`) with help naming `val p = ... ?: return` and `?.`.

#### Scenario: Weak diagnostics carry their catalog codes
- **WHEN** files write `@Weak val name: String?`, `@Weak("x") val p: Node?`, and `if (parent != null) parent.replies.size`
- **THEN** the compiler reports `E4029`, `E2001`, and `E4006` respectively

## Catalog rows this change edits

No code is added, retired or reassigned.

| Code | Edit |
|---|---|
| `E2001` | `@Weak` with arguments or a use-site target is rejected as a syntax error, like `@Composable`. |
| `E3002` | Clarify that `@Weak` is accepted in workspace files alongside `@Composable` and ignored annotations. |
| `E4001` | Unknown annotation help lists `@Weak` alongside `@Composable` and ignored annotations; `WeakReference` suggests `import /prism/core/weak_reference`. |
| `E4002`, `E4004`, `E4005`, `E4006` | Unnarrowed `@Weak` properties and locals carry smart-cast help naming `val p = ... ?: return` and `?.` instead of cast help; a `data class` with a `@Weak` property has identity (`===` accepted). |
| `E4003` | Mutable borrow (`&mut`) of a `@Weak` property or local is rejected. |
| `E4029` | Remove *"Workspace files never reach it: they get `E3002`."* and add misuse of `@Weak` (disallowed target type, disallowed placement, or repeated `@Weak`) in both workspace and library files. |
