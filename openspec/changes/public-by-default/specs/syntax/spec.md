## ADDED Requirements

### Requirement: Scenarios Written Before the Public Default
A scenario of these specifications written before `public-by-default` that shows a declaration without a modifier and calls it private, hidden or not exported MUST be read with `private` written on that declaration, and its fixtures and tests MUST write it. The scenarios that state the default itself are modified by that change.

#### Scenario: A scenario calling an unmarked declaration private
- **WHEN** a scenario of `compilation-and-abi` says that `lib/a.prism` declares the private `struct Helper { val h: Int }`, or that a private helper function is modified, or one of `operators` that an unmarked `equals` is private for a public type
- **THEN** its sources declare `private struct Helper { val h: Int }`, `private fun` and `private operator fun`, and its outcome is the one it states

## MODIFIED Requirements

### Requirement: Default Public Visibility and Visibility Modifiers
The compiler MUST treat any top-level declaration without an explicit visibility modifier as `public`, as Kotlin does. `private` MUST limit a declaration to its declaring source file, `internal` to its workspace, and `package`, which stays accepted until the old surface is removed, to the files of its package directory.

#### Scenario: Declaration without visibility modifier
- **WHEN** a function, struct, or enum is declared without a visibility modifier (`fun foo(): Int = 42`)
- **THEN** the symbol is accessible from every file, exactly as one declared `public`, and is part of the exported ABI

#### Scenario: Package visibility modifier
- **WHEN** a declaration is annotated with the `package` modifier (`package fun helper(): Int`)
- **THEN** the symbol is accessible only by files sharing the identical package directory

#### Scenario: Public visibility modifier
- **WHEN** a declaration is annotated with the `public` modifier (`public fun api(): Int`)
- **THEN** the symbol is accessible across all packages via imports, as it is without the modifier

#### Scenario: Private visibility modifier
- **WHEN** a function, struct or enum is declared `private` (`private fun foo(): Int = 42`), and another file that imports its file names it
- **THEN** the symbol is accessible only within the declaring source file and is excluded from the exported ABI: the other file is rejected with `E4001`

### Requirement: A Declaration May Omit Its Type
Every declaration MUST write its parameter types. A function with a block body and no return type returns `Unit` at every visibility, as in Kotlin (user direction 2026-10-20), and a value initialized with one literal has the literal's type. A function with an expression body, or a value with another initializer, MAY omit its type at every visibility: it is inferred from its body, and usable in its own file only (`type-system`).

#### Scenario: Exported function with explicit types
- **WHEN** a function that is not private declares all parameter types and a return type (`public fun add(a: Int, b: Int): Int = a + b`)
- **THEN** the declaration is valid and its ABI signature can be extracted in Phase 1 without inspecting the body

#### Scenario: Exported function omitting return type
- **WHEN** a `public`, `package` or unmarked function with an expression body omits its return type (`public fun compute(x: Int) = x * 2`), or a value that is not private omits its type (`public val limit = compute(2)`)
- **THEN** the declaration is valid, its type is inferred during body typechecking, and no error is reported while only its own file uses it

#### Scenario: Exported block body without a return type returns Unit
- **WHEN** a `public`, `package` or unmarked function, extension, `operator` function or `compose fun` with a block body omits its return type (`public fun log(x: Int) { println(x) }`, `public fun Counter.reset() { }`, `public compose fun Title() { }`)
- **THEN** the declaration is valid and returns `Unit`, exactly as if it declared `: Unit`

#### Scenario: Private function with inferred return type
- **WHEN** a private function omits its return type (`private fun localCompute(x: Int) = x * 2`)
- **THEN** type inference is permitted and the compiler infers the return type during body typechecking

#### Scenario: A value initialized with a literal
- **WHEN** `val retries = 3`, `const val Tag = "todo"` and `val ratio = -1.5` are declared without types
- **THEN** each parses, and has its literal's type, `Int`, `String` and `Double`, in every file that reads it

## RENAMED Requirements

- FROM: `### Requirement: Default Private Visibility and Export Modifiers`
- TO: `### Requirement: Default Public Visibility and Visibility Modifiers`
- FROM: `### Requirement: Mandatory Explicit Types on Exported Declarations`
- TO: `### Requirement: A Declaration May Omit Its Type`
