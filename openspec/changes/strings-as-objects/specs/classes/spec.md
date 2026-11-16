# Spec Delta: classes

## MODIFIED Requirements

### Requirement: Properties of Single-Owner Types Are Lent
Until collections are objects, a property whose type is a `List`, a struct or enum that is not `Copy`, or a function type MUST behave as a field of a struct held in an `Rc` does: readable in place, lent for its statement or loop, called in place. Taking its value where a value is expected MUST be `E4017`, with help naming `.clone()` where the type is `Clone`. A `String` or `String?` property MUST be shared out instead, as any string place (`ownership`, "Consuming a String Takes a Share").

#### Scenario: Reading, cloning and changing a string and a list property
- **WHEN** `class Model(var name: String) { var items: List<Int> = listOf(1) }` is declared and `fun main() { val m = Model("ada"); println(m.name.length); val copy = m.name.clone(); m.name = "grace"; m.items.add(2); println("$copy ${m.name} ${m.items.size}") }` runs with `--check-allocations`
- **THEN** stdout is `3` and `ada grace 2`, one per line, and the exit status is 0

#### Scenario: Taking a string out of an object
- **WHEN** `class Model(var name: String)` is declared and `fun a(m: Model): String = m.name` and `fun b(m: Model) { val n = m.name }` are checked
- **THEN** the file passes `prism check`: `m.name` is shared out in `a` and in `b`, and `m` keeps its property
