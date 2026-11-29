## ADDED Requirements

### Requirement: Interfaces Nested in Interfaces and Classes
An `interface` declaration MUST be accepted in the body of an interface or a class, as a nested type named `Outer.Inner` from outside. It MUST NOT see the outer type's type parameters or `this`.

#### Scenario: A nested entry interface
- **WHEN** `interface Table<K, out V> { interface Row<out A, out B> { val key: A; val value: B }; fun rows(): List<Table.Row<K, V>> }` is checked
- **THEN** the file typechecks

#### Scenario: A nested interface does not see the outer parameters
- **WHEN** `interface Table<K> { interface Row { val key: K } }` is checked
- **THEN** the type checker emits `E4001` for `K`

### Requirement: UnsafeVariance on a Type Argument
`@UnsafeVariance` MUST be accepted on any type in a member's declared types, a type argument included, and exempt from the variance check exactly the occurrences inside the type it is written on.

#### Scenario: Kotlin's containsAll
- **WHEN** `interface Bag<out E> { fun containsAll(elements: Collection<@UnsafeVariance E>): Boolean; fun first(other: Collection<E>): Boolean }` is checked
- **THEN** the type checker accepts `containsAll` and emits `E4049` for `first`'s parameter

### Requirement: The Infix Word to
After an operand, the identifier `to` on the operand's line MUST be parsed as an infix call with the precedence of the bit words (`shl`, `and`, ...): `a to b` is the call `to(a, b)` of the function `/prism/core/pair` declares. Everywhere else `to` MUST stay an identifier.

#### Scenario: Pairs written infix
- **WHEN** `fun move(from: Int, to: Int): Int = to - from` is declared and `fun main() { val to = 3; val p = 1 to move(1, to); println(p) }` runs, importing `/prism/core/pair`
- **THEN** stdout is `(1, 2)`
