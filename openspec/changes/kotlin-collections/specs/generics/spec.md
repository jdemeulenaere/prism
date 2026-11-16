## ADDED Requirements

### Requirement: Collections Are Type Arguments
A collection type (any of the collection interfaces or classes, with any arguments) MUST have a word form: it MAY be a type argument of a class or an interface, an `Any`, a state's value and a property's type, and a member of a generic class MAY declare `List<T>`, `Map<K, V>` or any collection over its own type parameters.

#### Scenario: A list in a generic class and in Any
- **WHEN** `class Page<T>(val items: List<T>) { fun first(): T = items[0] }` is declared and `fun main() { val p = Page(listOf("a", "b")); val any: Any = p.items; println("${p.first()} ${any is List<*>} ${Page(listOf(listOf(1))).first()}") }` runs with `--check-allocations`
- **THEN** stdout is `a true [1]`, and the exit status is 0

### Requirement: Generic Functions Over Collections Need No Word Bound
A generic function whose body gives its type parameter to a collection (`fun <T> twice(x: T): List<T> = listOf(x, x)`) MUST need no `<T : Any?>` bound when its signature names a collection of `T`, as for any class; one whose body alone does keeps `generic-classes`' rule.

#### Scenario: A generic helper building a list
- **WHEN** `fun <T> twice(x: T): List<T> = listOf(x, x)` is declared and `fun main() { println(twice(1)); println(twice("a")) }` runs
- **THEN** stdout is `[1, 1]` and `[a, a]`
