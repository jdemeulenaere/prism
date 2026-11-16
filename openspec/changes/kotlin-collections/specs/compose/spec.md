## ADDED Requirements

### Requirement: Collections Are Kept by Identity
A composable parameter of a collection type MUST be keepable: the composition keeps a share of the argument, and the call skips when the new argument is the same object (`===`), as Compose's strong skipping does for a type it cannot prove stable. A different object with equal contents MUST NOT skip; a collection changed in place MUST NOT invalidate its readers unless it is a state list.

#### Scenario: The same list skips, an equal one does not
- **WHEN** `@Composable fun Names(names: List<String>) { println("names ${names.size}") }` is composed with a list `a`, then recomposed with `a`, with `a.toList()`, and with `a` after `a` (a `MutableList`) was given an element
- **THEN** `Names` runs on the first pass, skips on the second, runs on the third, and skips on the fourth
