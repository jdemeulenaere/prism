## MODIFIED Requirements

### Requirement: A Type Argument of a Class or Interface Has a Word Form
A type argument of a class or interface, written or inferred, MUST have a word form: a number type, `Char`, `Boolean`, `String`, a class (a data class or an object included), an interface (the collection interfaces among them), an enum class, a function type, `Any`, `Rc<T>`, `Nothing`, a type parameter that is a word, or the nullable of one. A struct, an enum, a `Heap`, `Unit` or a reference MUST be `TypeArgumentNotAnObject` (`E4048`), with help saying that its values are not objects yet.

#### Scenario: Types that are not objects yet
- **WHEN** `class Box<T>(val value: T)` and `struct Point(val x: Int)` are declared and `fun f(p: Point): Box<Point> = Box(p)` and `fun k(b: Box<Unit>) {}` are checked, alongside `fun h(b: Box<() -> Unit>) {}`
- **THEN** the type checker emits `E4048` for `Point` (with help saying that a struct is not an object yet and suggesting a data class) and `Unit`, and accepts `Box<() -> Unit>`

#### Scenario: Data classes and enum classes as type arguments
- **WHEN** `class Box<T>(val value: T)`, `data class Point(val x: Int)` and `enum class Mode { On, Off }` are declared and a `main` prints `Box(Point(1)).value` and `Box(Mode.Off).value`, with `--check-allocations`
- **THEN** stdout is `Point(x=1)` and `Off`, and the exit status is 0

#### Scenario: A collection is a type argument
- **WHEN** `class Box<T>(val value: T)` is declared and `fun g(b: Box<List<Int>>): Int = b.value.size` is checked
- **THEN** the type checker accepts it

### Requirement: Type Parameters in Members' Declared Types Are Words
In the declared types of a generic class's or interface's constructor parameters, properties and member functions, its type parameters MUST occur only as themselves, as their nullables, within the type arguments of a class or interface type (not nested inside a function type that is itself a class/interface type argument), or in parameter and return positions of a function type (or nullable or nested function type, not under a borrow). An occurrence within a struct, an enum, a `Heap`, an `Rc`, under a reference (`&T`, `T.() -> Unit`), or inside a function type given as a type argument of a class or interface (`List<(T) -> Unit>`) MUST be `E4044`, saying that it is not supported yet.

#### Scenario: A list and a callback of the element type
- **WHEN** `class Box<T>(val value: T)`, `class Holder<T>(val items: List<T>)`, `class Button<T>(val onClick: (T) -> Unit)` and `class Pair2<A, B>(val first: Box<A>, val second: B?)` are checked and run
- **THEN** the type checker accepts all four declarations, and unsupported occurrences (`Struct<T>`, `(&T) -> Unit`, `T.() -> Unit`, `List<(T) -> Unit>`) still emit `E4044`
