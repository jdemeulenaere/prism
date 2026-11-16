# Spec Delta: references

## MODIFIED Requirements

### Requirement: Writes of Guarded Fields Are Exclusive Accesses
A write of a guarded field MUST be an exclusive access for the write alone, and a mutable borrow taken through a shared reference of a place reached through a guarded field MUST hold its access to the last guarded field it crosses exclusive. An access that conflicts with a held one, their memory overlapping and one of them exclusive, MUST raise the run-time error `field accessed while borrowed` at the new access. A `var` field of a `Copy` type MUST take no access.

#### Scenario: Writing an element's field while the list is read
- **WHEN** `struct Todo { var title: String }` and `struct Bag { var items: List<Todo> }` are declared and `fun f(a: &Bag, b: &Bag) { for (t in a.items) { b.items[0].title = "y" } }` and `fun main() { val bag = Bag(listOf(Todo("x"))); f(bag, bag); println(bag.items[0].title) }` run with `--check-allocations`
- **THEN** stdout is `y`, and the exit status is 0: the loop only reads the list, and the write replaces a field of an element

#### Scenario: Copy fields take no access
- **WHEN** `struct Counter { var n: Int }` is declared and `fun f(a: &Counter, b: &Counter) { val r = &a.n; b.n = 5; println(r) }` and `fun main() { val c = Counter(1); f(c, c) }` run
- **THEN** stdout is `5`, and the exit status is 0
