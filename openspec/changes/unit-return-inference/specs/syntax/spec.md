## MODIFIED Requirements

### Requirement: Mandatory Explicit Types on Exported Declarations
All declarations marked `public` or `package` MUST declare explicit parameter types and explicit return types, except that a function with a block body and no return type returns `Unit` at every visibility, as in Kotlin (user direction 2026-10-20). An expression body's type is never read from the body for an exported function.

#### Scenario: Exported function with explicit types
- **WHEN** a `public` or `package` function declares all parameter types and a return type (`public fun add(a: Int, b: Int): Int = a + b`)
- **THEN** the declaration is valid and its ABI signature can be extracted in Phase 1 without inspecting the body

#### Scenario: Exported function omitting return type
- **WHEN** a `public` or `package` function with an expression body omits its return type (`public fun compute(x: Int) = x * 2`)
- **THEN** the compiler MUST emit a compile error requiring an explicit return type

#### Scenario: Exported block body without a return type returns Unit
- **WHEN** a `public` or `package` function, extension, `operator` function or `compose fun` with a block body omits its return type (`public fun log(x: Int) { println(x) }`, `public fun Counter.reset() { }`, `public compose fun Title() { }`)
- **THEN** the declaration is valid and returns `Unit`, exactly as if it declared `: Unit`

#### Scenario: Private function with inferred return type
- **WHEN** a private function omits its return type (`fun localCompute(x: Int) = x * 2`)
- **THEN** type inference is permitted and the compiler infers the return type during body typechecking
