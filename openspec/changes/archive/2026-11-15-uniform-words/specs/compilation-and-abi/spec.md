## ADDED Requirements

### Requirement: Any Is a Built-In Type of the ABI
A signature that mentions `Any` MUST record it as a built-in type of the ABI, printed `Any`, and the ABI hash MUST cover it as it covers every built-in type. The ABI and its hash MUST hold nothing of how a word is encoded: no type id, no tag and no descriptor, so that they are the same in every process and for every order in which units are linked.

#### Scenario: A signature over words in the ABI
- **WHEN** `public fun describe(value: Any?): Any = value ?: false` is declared and `prism abi main.prism` runs
- **THEN** it prints `public fun describe(value: Any?): Any`

#### Scenario: Any and its nullable differ in the hash, bodies do not
- **WHEN** `public fun pick(value: Any): Boolean = value is Double` has its parameter changed to `value: Any?`, and separately its body changed to `value is Char`
- **THEN** the first edit changes the file's ABI hash and the second does not
