## ADDED Requirements

### Requirement: A Data Class's Members Are Glue of Its Layout
A data class's generated `equals`, `hashCode` and `toString` MUST be functions of its unit generated from its layout, filling its descriptor's equality, hash and text entries and its table slots for `Any`'s three members. They MUST read the other object's fields in place after one descriptor compare, and MUST reach a property's own `equals`, `hashCode` or `toString` from generated code, so that an error it raises unwinds.

#### Scenario: Equality of data objects in the IR dump
- **WHEN** `data class P(val x: Int, val s: String)` and `fun same(a: P, b: P): Boolean = a == b` are declared and `prism dump-clif main.prism` runs
- **THEN** `same` calls the class's equality function directly, which compares the descriptors, then the `Int` fields inline and the strings through the string's equality, and no function calls `prism_rt_word_equals`

### Requirement: An Enum Class Has a Registered Type Id
An enum class's descriptor MUST ask for a type id, and its word form MUST be the narrow immediate of that id with the ordinal as payload. The descriptor's equality, hash and text entries MUST answer from static data of the unit (names, hashes), without initializing the entries' properties.

#### Scenario: The word of an entry
- **WHEN** `enum class Mode { On, Off }` and `fun word(): Any = Mode.Off` are declared and a Rust test calls `word` after linking
- **THEN** it returns `1 << 32 | id << 2 | 1` for the id the registry gave `Mode`'s fingerprint, an id of 16 or more

### Requirement: An Object's Storage Is Read Without a Share
An object's instance and an enum class's entry table MUST live in top-level storage of their unit, initialized as top-level values are; a read of an initialized object MUST take no share of it, since its storage is not written while `main` runs.

#### Scenario: Reading an object in a loop
- **WHEN** `object Counter { var n: Int = 0 }` and `fun bump() { Counter.n += 1 }` are declared and `prism dump-clif main.prism` runs
- **THEN** `bump` tests the storage's state byte, loads the instance and writes its field, and calls no retain or release
