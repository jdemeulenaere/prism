## ADDED Requirements

### Requirement: Extension Property Setters
A `var` declaration with a receiver and without `intrinsic` MUST declare a writable extension property: the header of an extension property with a getter (syntax, "Extension Property Getters") after `var`, then its getter, then `set`, `(`, a parameter name optionally followed by `:` and its type, `)`, and either `=` with an expression or a block. The setter MAY follow the getter on the same line or after newlines. `set` MUST be a keyword only there, and a name everywhere else.

#### Scenario: Writable properties parse
- **WHEN** parsing `var Counter.count: Int get() = n set(value) { n = value }` and `public var <T> Box<T>.value: &T` followed by newlines, `get() = &stored` and `set(value: T) { stored = value }`
- **THEN** each parses as a writable extension property with its getter and a setter whose parameter is `value`, the second with the parameter type `T`

#### Scenario: set as an identifier
- **WHEN** parsing `fun set(set: Int): Int = set` and `struct S { val set: Int }`
- **THEN** each `set` parses as a function, parameter or field name

## MODIFIED Requirements

### Requirement: Intrinsic Writable Properties
`intrinsic var`, optionally after a visibility modifier, MUST declare an extension property as `intrinsic val` does, with an optional type parameter list, a receiver type, `.`, the name, `:` and its type, and no initializer. A `var` declaration with a receiver and without `intrinsic` MUST declare a property with a getter and a setter (syntax, "Extension Property Setters"), and one without them, or an `intrinsic var` with an initializer, MUST be rejected with `E2001`.

#### Scenario: A writable intrinsic property parses
- **WHEN** parsing `public intrinsic var <T> MutableState<T>.value: T`
- **THEN** it is an intrinsic extension property marked writable, with type parameter `T`, receiver `MutableState<T>`, name `value` and type `T`

#### Scenario: Writable extension properties need intrinsic
- **WHEN** parsing `var Int.twice: Int` or `intrinsic var Int.twice: Int = 2`
- **THEN** the parser reports `E2001`

### Requirement: Extension Property Declarations Are Restricted
An extension property without `intrinsic` MUST have a getter and MUST NOT have an initializer; a `var` one MUST have a setter after its getter, and a `val` one MUST NOT have a setter. A `var` property MUST NOT have a `&mut` type. `compose` or a receiver mode before it, a type parameter not occurring in its receiver type, and a `Heap<...>`, `Rc<...>` or type-parameter receiver (as for functions) MUST be rejected. Each violation MUST be `E2001`. The message for an initializer suggests `get() =`, and the one for a missing getter says that an extension property has no stored value.

#### Scenario: Extension properties without a getter rejected
- **WHEN** parsing `val String.twice: Int` followed by a newline and `fun f() {}`, `val Int.half: Int = 2`, `var Int.twice: Int get() = 2`, `compose val Int.x: Int get() = 1`, and `val <T, R> List<T>.other: Int get() = 0`
- **THEN** the parser reports `E2001` for each, the second with help suggesting `get() = 2`, the third saying that a `var` property declares a setter (`set(value) { ... }`), and the last saying that `R` does not occur in the receiver type

#### Scenario: Misplaced setters rejected
- **WHEN** parsing `val Int.twice: Int get() = 2 set(v) { }`, `var Int.twice: Int set(v) { } get() = 2`, `var Int.twice: Int get() = 2 set(v) { } set(w) { }` and `var Box.r: &mut Int get() = &mut n set(v) { }`
- **THEN** the parser reports `E2001` for each

#### Scenario: Property receivers follow extension receivers
- **WHEN** parsing `val Heap<User>.size: Int get() = 0` and `val <T> T.me: Int get() = 1`
- **THEN** the parser reports `E2001` for each, the first saying that reads look through `Heap`, so the property is declared on its contents, and the second that a bare type parameter cannot be a receiver

