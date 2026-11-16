## MODIFIED Requirements

### Requirement: A Type Argument of a Class or Interface Has a Word Form
A type argument of a class or interface, written or inferred, MUST have a word form: a number type, `Char`, `Boolean`, `String`, a class (a data class or an object included), an interface, an enum class, `Any`, `Rc<T>`, `Nothing`, a type parameter that is a word, or the nullable of one. A struct, an enum, a `List`, a `Heap`, a function type, `Unit` or a reference MUST be `TypeArgumentNotAnObject` (`E4048`), with help saying that its values are not objects yet.

#### Scenario: Types that are not objects yet
- **WHEN** `class Box<T>(val value: T)` and `struct Point(val x: Int)` are declared and `fun f(p: Point): Box<Point> = Box(p)`, `fun g(b: Box<List<Int>>) {}`, `fun h(b: Box<() -> Unit>) {}` and `fun k(b: Box<Unit>) {}` are checked
- **THEN** the type checker emits `E4048` for each, the first with help saying that a struct is not an object yet and suggesting a data class

#### Scenario: Data classes and enum classes as type arguments
- **WHEN** `class Box<T>(val value: T)`, `data class Point(val x: Int)` and `enum class Mode { On, Off }` are declared and a `main` prints `Box(Point(1)).value` and `Box(Mode.Off).value`, with `--check-allocations`
- **THEN** stdout is `Point(x=1)` and `Off`, and the exit status is 0
