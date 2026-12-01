## MODIFIED Requirements

### Requirement: Reserved Bits of the Count Word
The flags of a count word MUST be: bit 0, a static object; bit 1, a weak reference to the object exists; bit 2, the object is immutable and shared between threads; bit 3, the object is being destroyed; bits 4 to 7, reserved (no cycle collector exists); bit 8, a closure in a frame; bit 9 and bit 63, a part closure. Bits 10 to 15 MUST be zero. Generated code and the runtime MUST leave bits 4 to 7 zero, and leave bits 1 and 2 zero until weak references and shared objects exist.

#### Scenario: Sharing sets no flag
- **WHEN** a Rust test compiles `fun make(): Rc<Int> = Rc(7)` and `fun both(a: &Rc<Int>): Rc<Int> = a.clone()`, calls `make`, calls `both` on its result and reads the object's count word
- **THEN** it is 131072: a count of two and no flag

## ADDED Requirements

### Requirement: Property Names Beside Descriptors
In a run with cycle reporting enabled, each compiled class, struct and closure descriptor MUST carry static metadata naming its traced properties or captures in trace order and marking nullable class or interface properties and lambda `this`-captures. Without cycle reporting, the backend MUST emit no metadata bytes and no extra instructions, and a unit's cache code key MUST include the report switch so cached units with and without metadata stay separate.

#### Scenario: Property metadata is omitted when cycle reporting is off
- **WHEN** a Rust test lowers a file declaring `class Node(val name: String) { var next: Node? = null }` with cycle reporting off and inspects its descriptor and data symbols
- **THEN** the descriptor's field-names flag is 0 and no property-name table data is emitted

#### Scenario: Property metadata names traced fields and marks weak candidates when cycle reporting is on
- **WHEN** a Rust test lowers a file declaring `class Node(val name: String) { var next: Node? = null; val items: MutableList<Node> = mutableListOf() }` with cycle reporting on and reads its descriptor's field-name table
- **THEN** the descriptor's field-names flag is set and the table names `next` (marked as a nullable class/interface reference) and `items` (not marked as a nullable class/interface reference) in trace order

#### Scenario: Code cache entries separate units with and without property metadata
- **WHEN** a program runs with the cache without cycle reporting and then with `--check-allocations`
- **THEN** the two runs do not share a unit code entry and each produces the descriptor form its switch requires
