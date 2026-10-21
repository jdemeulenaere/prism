## ADDED Requirements

### Requirement: Struct Field Default Values
A struct field declaration MUST accept an optional default value after its type: `=` followed by an expression (`val count: Int = 0`, `private var title: String = ""`), on one line with other fields or on its own line. A default MUST NOT be written on an enum payload, and a field without a type annotation MUST still be rejected. Each violation MUST be `E2001`.

#### Scenario: Field defaults parse
- **WHEN** parsing `struct Model { val count: Int = 0, var title: String = "untitled" }` and a struct whose body puts `private val id: Int = nextId()` and `val done: MutableState<Bool> = mutableStateOf(false)` on lines of their own
- **THEN** each field parses with its visibility, mutability, name, type and default expression, and the fields keep their order

#### Scenario: Defaults on payloads and untyped fields rejected
- **WHEN** parsing `enum E { A(n: Int = 1) }` and `struct S { val n = 1 }`
- **THEN** the parser reports `E2001` for each
