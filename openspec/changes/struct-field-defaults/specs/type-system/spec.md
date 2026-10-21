## ADDED Requirements

### Requirement: Constructions Omit Fields With Defaults
A struct construction MUST bind its arguments to fields as a call binds arguments to parameters: positional arguments in field order, then named ones, then a trailing lambda to the last field. A field left unset MUST take its default value, and one without a default MUST be reported missing (`E4004`).

#### Scenario: Omitting defaulted fields
- **WHEN** `struct Todo { val id: Int, val title: String, var done: Bool = false }` and `struct Model { val count: Int = 0, val step: Int = 1 }` are declared and a body runs `Todo(1, "a")`, `Todo(id = 2, title = "b", done = true)`, `Model()` and `Model(step = 5)`
- **THEN** every construction typechecks, and `Todo(1)` is rejected with `E4004` naming `title`

### Requirement: Field Defaults Are Checked Like Parameter Defaults
A field's default MUST be typechecked against the field's type in a scope holding only the struct's type parameters and the earlier fields, read as shared borrows: a mismatch MUST emit `E4002`, and a later field, `this` or an unknown name `E4001`. A default MUST NOT move an earlier field (`E4017`), nor let a closure it returns own one (`E4028`), and MUST NOT be a composable context (`E4008`).

#### Scenario: A default reading an earlier field
- **WHEN** `struct Range2 { val start: Int, val end: Int = start + 10 }` and `struct Label { val text: String, val size: Int = text.length }` are declared
- **THEN** both typecheck

#### Scenario: Invalid defaults rejected
- **WHEN** `struct A { val n: Int = "s" }`, `struct B { val a: Int = b, val b: Int = 0 }`, `struct C { val s: String, val t: String = s }`, `struct D { val n: Int = remember { 0 } }` and `struct F { val s: String, val f: () -> Int = { s.length } }` are checked, with `/prism/compose/runtime` imported for `D`
- **THEN** the type checker emits `E4002` for `A`, `E4001` for `B`, `E4017` for `C`, `E4008` for `D`, noting that default values are not composable, and `E4028` for `F`, noting that a default only borrows the earlier fields

## MODIFIED Requirements

### Requirement: Constructing a Struct Needs Every Field Visible
A construction of a struct, positional or named, MUST be rejected with `E4007` where a field it gives, or a field without a default value that it omits, is not visible, naming the first such field. A struct with a `private` field without a default MUST therefore be constructed only in its own file, while a hidden field with a default MAY be omitted anywhere the struct is visible, since its own file's default initializes it.

#### Scenario: A handle cannot be forged
- **WHEN** `lib/handle.prism` exports `public struct Handle : Copy { private val word: Int }` and `public fun make(): Handle = Handle(7)`, and a file importing `/lib/handle` declares `fun forge(): Handle = Handle(7)` and `fun named(): Handle = Handle(word = 7)`
- **THEN** `lib/handle.prism` typechecks, and the type checker emits `E4007` for each construction in the importing file, naming the private field `word`

#### Scenario: A hidden field with a default is omitted
- **WHEN** `lib/model.prism` exports `public struct Model { private val id: Int = 7, public val title: String }`, and a file importing `/lib/model` declares `fun make(): Model = Model(title = "a")` and `fun forge(): Model = Model(id = 1, title = "a")`
- **THEN** `make` typechecks, and the type checker emits `E4007` for `forge`, naming the private field `id`
