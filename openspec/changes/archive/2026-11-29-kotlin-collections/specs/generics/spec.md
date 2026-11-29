## MODIFIED Requirements

### Requirement: A Type Argument of a Class or Interface Has a Word Form
A type argument of a class or interface, written or inferred, MUST have a word form: a number type, `Char`, `Boolean`, `String`, a class (a data class or an object included), an interface (the collection interfaces among them), an enum class, `Any`, `Rc<T>`, `Nothing`, a type parameter that is a word, or the nullable of one. A struct, an enum, a `Heap`, a function type, `Unit` or a reference MUST be `TypeArgumentNotAnObject` (`E4048`), with help saying that its values are not objects yet.

#### Scenario: Types that are not objects yet
- **WHEN** `class Box<T>(val value: T)` and `struct Point(val x: Int)` are declared and `fun f(p: Point): Box<Point> = Box(p)`, `fun h(b: Box<() -> Unit>) {}` and `fun k(b: Box<Unit>) {}` are checked
- **THEN** the type checker emits `E4048` for each, the first with help saying that a struct is not an object yet and suggesting a data class

#### Scenario: Data classes and enum classes as type arguments
- **WHEN** `class Box<T>(val value: T)`, `data class Point(val x: Int)` and `enum class Mode { On, Off }` are declared and a `main` prints `Box(Point(1)).value` and `Box(Mode.Off).value`, with `--check-allocations`
- **THEN** stdout is `Point(x=1)` and `Off`, and the exit status is 0

#### Scenario: A collection is a type argument
- **WHEN** `class Box<T>(val value: T)` is declared and `fun g(b: Box<List<Int>>): Int = b.value.size` is checked
- **THEN** the type checker accepts it

## ADDED Requirements

### Requirement: Generic Functions Over Collections Need No Word Bound
A generic function whose body gives its type parameter to a collection (`fun <T> twice(x: T): List<T> = listOf(x, x)`) MUST need no `<T : Any?>` bound when its signature names a collection of `T`, as for any class; one whose body alone does keeps `generic-classes`' rule.

#### Scenario: A generic helper building a list
- **WHEN** `fun <T> twice(x: T): List<T> = listOf(x, x)` is declared and `fun main() { println(twice(1)); println(twice("a")) }` runs
- **THEN** stdout is `[1, 1]` and `[a, a]`

### Requirement: Collections Are Type Arguments
A collection type (any of the collection interfaces or classes, with any arguments) MUST have a word form: it MAY be a type argument of a class or an interface, an `Any`, a state's value and a property's type, and a member of a generic class MAY declare `List<T>`, `Map<K, V>` or any collection over its own type parameters.

#### Scenario: A list in a generic class and in Any
- **WHEN** `class Page<T>(val items: List<T>) { fun first(): T = items[0] }` is declared and `fun main() { val p = Page(listOf("a", "b")); val any: Any = p.items; println("${p.first()} ${any is List<*>} ${Page(listOf(listOf(1))).first()}") }` runs with `--check-allocations`
- **THEN** stdout is `a true [1]`, and the exit status is 0
