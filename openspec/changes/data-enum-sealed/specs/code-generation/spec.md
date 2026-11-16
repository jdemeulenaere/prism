## ADDED Requirements

### Requirement: A Data Class's Members Are Glue of Its Layout
A data class's generated `equals`, `hashCode` and `toString` MUST fill its descriptor's equality, hash and text entries and its slots for `Any`'s members. The form of `equals` that `==` calls, which takes no share of its operands, MUST be compiled from the layout, reading both objects in place after one descriptor compare. They MUST reach a property's own `equals`, `hashCode` or `toString` from generated code, so that an error it raises unwinds.

#### Scenario: Equality of data objects in the IR dump
- **WHEN** `data class P(val x: Int, val s: String)` and `fun same(a: P, b: P): Boolean = a == b` are declared and `prism dump-clif main.prism` runs
- **THEN** `same` calls the class's equality function directly, which compares the descriptors, then the `Int` fields inline and the strings through the string's equality, and no function calls `prism_rt_word_equals`

### Requirement: A Data Class's Members Read Its Table
A data class whose properties are numbers, `Char`, `Boolean`, `String`, `Unit`, words or nullables of them, and whose base is in its own unit, MUST have a table of its properties (names, offsets, kinds) in its unit's data, and its members `equals`, `hashCode` and `toString` MUST each be one call of the runtime's entry with the table. Adjacent properties compared by their bits MUST be compared as one range. Other data classes' members MUST be glue.

#### Scenario: The member equals in the IR dump
- **WHEN** `data class P(val x: Int, val s: String)` is declared and compared with `==` and `prism dump-clif main.prism` runs
- **THEN** the member `equals` calls `prism_rt_data_equals_owned` with the class's table, and `hashCode` and `toString` call their entries likewise

### Requirement: Calls of copy and componentK Are Written at the Call
No unit MUST compile the generated `copy` or `componentK` for a call that may read every property it keeps: a call of `copy` MUST construct the class from the written arguments and the receiver's other properties where it is written, and a call of `componentK` or a destructuring MUST read the property. Only a `copy` keeping a property less visible than itself, or beside another member named `copy`, MUST be compiled by its unit.

#### Scenario: No copy in the IR dump
- **WHEN** `data class P(val x: Int, val s: String)` is declared, `p.copy(x = 2)` and `val (a, b) = p` are written and `prism dump-clif main.prism` runs
- **THEN** the unit has no function `copy`, `copy#default` or `component1`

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
