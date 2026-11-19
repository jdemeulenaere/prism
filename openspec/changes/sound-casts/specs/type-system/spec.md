## ADDED Requirements

### Requirement: A Cast the Run Cannot Check Is Rejected
`x as U` and `x as? U` MUST be an error when `U` is a type parameter, or a class or interface type with a type argument that is not `*` and that the static type of `x` does not imply. The help MUST name the form to write. A cast Kotlin accepts without an unchecked-cast warning MUST stay accepted.

#### Scenario: To a parameterized type from Any
- **WHEN** `val nodes = raw as MutableList<Node>` is checked with `raw` an `Any`
- **THEN** it is an error whose help writes `raw as MutableList<*>`

#### Scenario: Implied by the operand
- **WHEN** `val list = items as List<Node>` is checked with `items` a `Collection<Node>`
- **THEN** it is accepted and checked when it runs

#### Scenario: To a type parameter
- **WHEN** `class Cache<T> { fun read(slot: Any?): T = slot as T }` is checked
- **THEN** it is an error whose help names declaring the storage with its type

### Requirement: A Typed Value Is of Its Type
A value whose static type is a class or interface type MUST be, when the program runs, null where its type allows or an object of that type, whatever generic position it was read from; an ordinary run MUST NOT test it at the read, and a checked run MUST.

#### Scenario: An element read
- **WHEN** a loop reads each element of a `List<Node>` and calls a member of `Node`, and its code is dumped
- **THEN** the element is not tested for its class between the read and the call

#### Scenario: The assertion in a checked run
- **WHEN** a test of the runtime stores an object of another class in a list's array behind the compiler's back and a checked run reads it as a `Node`
- **THEN** the run ends with an internal error that names the read
