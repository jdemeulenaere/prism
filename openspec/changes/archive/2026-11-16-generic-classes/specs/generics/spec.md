## ADDED Requirements

### Requirement: Generic Classes and Interfaces Are Compiled Once
A generic class or interface MUST have one layout, one descriptor, one set of tables and one compiled body per member, accessor, constructor and initializer, whatever type arguments the program uses, and its type arguments MUST NOT exist at run time. Using it at another type argument MUST compile nothing but the use.

#### Scenario: One box at five type arguments
- **WHEN** `class Box<T>(val value: T) { fun get(): T = value }` and `class Pet(val id: Int)` are declared and `fun main() { println(Box(4).get() + 1); println(Box(5L).value * 2L); val n: Box<Int?> = Box(null); println(n.value ?: 7); println(Box(Pet(3)).get().id); println(Box("hi").value.length) }` runs with `--check-allocations`
- **THEN** stdout is `5`, `10`, `7`, `3` and `2`, one per line, and the exit status is 0

#### Scenario: No instance of a generic class
- **WHEN** `prism dump-clif --instances main.prism` runs on that program
- **THEN** it prints no function whose symbol names `Box`, and `prism dump-clif main.prism` prints `main::Box.get` once

### Requirement: A Type Argument of a Class or Interface Has a Word Form
A type argument of a class or interface, written or inferred, MUST have a word form: a number type, `Char`, `Boolean`, `String`, a class, an interface, `Any`, `Rc<T>`, `Nothing`, a type parameter that is a word, or the nullable of one. A struct, an enum, a `List`, a `Heap`, a function type, `Unit` or a reference MUST be `TypeArgumentNotAnObject` (`E4048`), with help saying that its values are not objects yet.

#### Scenario: Types that are not objects yet
- **WHEN** `class Box<T>(val value: T)` and `struct Point(val x: Int)` are declared and `fun f(p: Point): Box<Point> = Box(p)`, `fun g(b: Box<List<Int>>) {}`, `fun h(b: Box<() -> Unit>) {}` and `fun k(b: Box<Unit>) {}` are checked
- **THEN** the type checker emits `E4048` for each, the first with help saying that a struct is not an object yet and suggesting a class

### Requirement: A Function's Type Parameter Given to a Class Has a Word Form
A type parameter of a function MUST be a word, and so a valid type argument of a class or interface, when it is bounded by a class, an interface, `Any` or `Any?`, or when the function's signature gives it to a class or interface. Otherwise giving it to one in the function's body MUST be `E4048`, with help suggesting the bound `Any?`. A call MUST be checked against the signature alone.

#### Scenario: A signature that gives the parameter to a class
- **WHEN** `class Box<T>(val value: T)` and `class Pet(val id: Int)` are declared with `fun <T> wrap(x: T): Box<T> = Box(x)` and `fun <T> unwrap(b: Box<T>): T = b.value`, and `fun main() { println(unwrap(wrap(2)) + 1); println(unwrap(wrap(3L))); println(unwrap(wrap(Pet(4))).id) }` runs with `--check-allocations`
- **THEN** stdout is `3`, `3` and `4`, one per line, and the exit status is 0

#### Scenario: A body that gives an unbounded parameter to a class
- **WHEN** `class Box<T>(val value: T)` is declared and `fun <T> count(x: T): Int { val b = Box(x); return 1 }` and `fun <T : Any?> counted(x: T): Int { val b = Box(x); return 1 }` are checked
- **THEN** the type checker emits `E4048` at `Box(x)` in `count`, with help suggesting `<T : Any?>`, and accepts `counted`

#### Scenario: A struct given where the signature asks for a word
- **WHEN** with those declarations `struct Point(val x: Int)` is declared and `fun f(p: Point): Int = unwrap(wrap(p)).x` is checked
- **THEN** the type checker emits `E4048` at the call of `wrap`, naming `Point`

### Requirement: Type Parameters Have One Upper Bound
A type parameter of a class, an interface or a function MAY have one upper bound: a class, an interface, `Any` or `Any?`, which may mention the declaration's type parameters (`T : Comparable<T>`); a function's MAY instead be bounded by `Copy` or `Clone`. A type argument, written or inferred, that is not assignable to its parameter's bound with the arguments substituted MUST be `E4021`.

#### Scenario: A repository of entities
- **WHEN** `open class Entity(val id: Int)`, `class Post(id: Int) : Entity(id)` and `class Repository<T : Entity> { var last: T? = null; fun save(item: T): Int { last = item; return item.id } }` are declared and `fun main() { val r = Repository<Post>(); println(r.save(Post(7))); println(r.last?.id ?: 0) }` runs with `--check-allocations`, and then `fun f(r: Repository<Int>) {}` is checked
- **THEN** stdout is `7` and `7`, one per line, and the type checker emits `E4021` in `f`, saying that `Int` is not an `Entity`

### Requirement: Members of a Bound Are Called on a Type Parameter
A member of a type parameter's bound, and an operator its bound declares, MUST be callable on a value of the type parameter, through the bound with the type arguments substituted. A value converted to a class bound MUST be checked as an unbox is; one converted to an interface bound MUST be checked by the call.

#### Scenario: The larger of two through Comparable
- **WHEN** `class Money(val cents: Int) : Comparable<Money> { override fun compareTo(other: Money): Int = cents - other.cents }`, `fun <T : Comparable<T>> larger(a: T, b: T): T = if (a > b) a else b` and `class Best<T : Comparable<T>>(var best: T) { fun offer(x: T) { if (x.compareTo(best) > 0) best = x } }` are declared and `fun main() { println(larger(Money(3), Money(5)).cents); val b = Best(Money(1)); b.offer(Money(4)); b.offer(Money(2)); println(b.best.cents) }` runs with `--check-allocations`
- **THEN** stdout is `5` and `4`, one per line, and the exit status is 0

### Requirement: Declaration-Site Variance
A type parameter of a class or interface MAY be declared `out` or `in`. `C<A>` MUST be a subtype of `C<B>` when, for each parameter, the arguments are equal, or the parameter is `out` and `A`'s argument a subtype of `B`'s, or `in` and a supertype. Through a supertype, the arguments it is given by the class's own MUST be compared.

#### Scenario: A source of numbers as a source of words
- **WHEN** `interface Source<out T> { fun next(): T }`, `class Numbers : Source<Int> { override fun next(): Int = 7 }`, `interface Sink<in T> { fun put(x: T): Int }` and `class Counter : Sink<Any> { override fun put(x: Any): Int = 1 }` are declared and `fun take(s: Source<Any>): Any = s.next()`, `fun give(s: Sink<Int>): Int = s.put(3)` and `fun main() { println(take(Numbers())); println(give(Counter())) }` run with `--check-allocations`, and then `fun bad(s: Source<Any>): Source<Int> = s` is checked
- **THEN** stdout is `7` and `1`, one per line, and the type checker emits `E4005` in `bad`

### Requirement: Variance Is Checked Where a Parameter Occurs
An `out` type parameter MUST NOT occur in an in-position and an `in` one in an out-position: parameter types are in-positions, results, `val` types and supertypes out-positions, `var` types both, and an argument of an `in` parameter flips. A violation MUST be `VarianceConflict` (`E4049`) at the occurrence. Private members and occurrences annotated `@UnsafeVariance` MUST NOT be checked; a private member that would violate MUST be used on `this` only, any other receiver being `E4007`.

#### Scenario: Out and in where they cannot be
- **WHEN** `class Producer<out T>(var held: T)`, `class Consumer<in T> { fun give(): T? = null }`, `interface In<in T>`, `interface Mixed<out T> : In<T>`, `class Held<out T>(private var held: T) { fun get(): T = held }` and `interface Reader<out E> { fun contains(element: @UnsafeVariance E): Boolean }` are checked
- **THEN** the type checker emits `E4049` at `T` in `Producer` (an `out` parameter in a `var`), in `Consumer` (an `in` parameter in a result) and in `Mixed` (an `out` parameter given to an `in` one), and accepts `Held` and `Reader`

#### Scenario: A private member through another reference
- **WHEN** `class Holder<out T>(first: T) { private var held: T = first; fun get(): T = held; fun replace(other: Holder<Any?>, value: Any?) { other.held = value } }` is checked, and then the same class with `replace` writing `this.held` and a lambda writing `held`, and `class Reader<out T>(first: T) { private val kept: T = first; fun keptBy(other: Reader<Any?>): Any? = other.kept }`
- **THEN** the type checker emits `E4007` at `other.held`, as Kotlin's "private to this", and accepts the second form and `Reader`, whose private member keeps to the variance

### Requirement: Star Projections
`C<*>` MUST be a type for every class and interface `C`: every `C<A>` is assignable to it. On a value of type `C<*>`, a member MUST be typed with each `*` parameter read as its bound (or `Any?`) where it occurs in an out-position, and as `Nothing` where it occurs in an in-position.

#### Scenario: Reading and writing through a star
- **WHEN** `class Box<T>(var value: T)` is declared and `fun show(b: Box<*>): Any = b.value ?: 0` and `fun main() { println(show(Box(3))); println(show(Box(Box(1))) is Box<*>) }` run with `--check-allocations`, and then `fun bad(b: Box<*>) { b.value = 1 }` is checked
- **THEN** stdout is `3` and `true`, one per line, and the type checker emits `E4002` in `bad`, the property's type there being `Nothing`

### Requirement: Type Parameters in Members' Declared Types Are Words
In the declared types of a generic class's or interface's constructor parameters, properties and member functions, its type parameters MUST occur only as themselves, as their nullables, or within the type arguments of a class or interface type. An occurrence within a struct, an enum, a `List`, a `Heap`, an `Rc` or a function type MUST be `E4044`, saying that it is not supported yet.

#### Scenario: A list and a callback of the element type
- **WHEN** `class Holder<T>(val items: List<T>)`, `class Button<T>(val onClick: (T) -> Unit)` and `class Pair2<A, B>(val first: Box<A>, val second: B?)`, with `class Box<T>(val value: T)`, are checked
- **THEN** the type checker emits `E4044` at `List<T>` and at `(T) -> Unit`, saying that a type parameter of a class inside a list or a function type is not supported yet, with help suggesting an extension function; and accepts `Pair2`

### Requirement: A Constructor's Type Arguments Are Inferred
A call of a generic class's constructor without type arguments MUST infer them in one pass, as a generic function's: from the expected type, then from the arguments left to right, lambdas last. A `fun interface` written with a lambda MUST take its type arguments from the expected type, else from the lambda's written parameter types. Anything else MUST be `E4013`.

#### Scenario: Arguments, the expected type and a lambda's parameters
- **WHEN** `class Box<T>(val value: T)` is declared and `fun main() { val a = Box(1); val b: Box<Any> = Box(2); val c = Comparator { x: Int, y: Int -> x - y }; println(a.value + (b.value as Int) + c.compare(5, 2)) }` runs, and then `fun f() { val c = Comparator { x, y -> 0 } }` is checked
- **THEN** stdout is `6`, and the type checker emits `E4013` in `f`, naming the type parameter `T` of `Comparator` and suggesting `Comparator<Int> { ... }`

### Requirement: Generic Classes May Reach Themselves With Growing Arguments
A generic class or interface MAY hold, extend or take itself with a type argument that nests its own type parameter, since it has one body whatever its arguments: neither `E4027` nor `E6004` MUST be reported for it. A generic function that reaches itself with such an argument MUST still be `E4027`.

#### Scenario: A nest of boxes
- **WHEN** `class Box<T>(val value: T)` and `class Nest<T>(val value: T, val next: Nest<Box<T>>?)` are declared and `fun main() { val n = Nest(1, Nest(Box(2), null)); println(n.next?.value?.value ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: Generic Classes Cost Linear Compile Time
Checking and compiling generic classes MUST take time linear in their declarations and their uses, with a constant cost per use whatever type argument it names, and MUST add no stage and no instance.

#### Scenario: The generic shapes
- **WHEN** the `compile_timing` shapes `generic-classes`, `generic-uses`, `generic-hierarchies`, `variance-checks` and `generic-overrides` are compiled at 256, 1,024 and 4,096 declarations or uses
- **THEN** each of the stages `type`, `mir`, `borrow`, `lower` and `clif` grows at most x4.6 per x4 in instructions on average, and the `inst` stage of `generic-uses` takes no more at 4,096 than at 256

## MODIFIED Requirements

### Requirement: Generic Declarations
Functions, extension functions, structs, enums, classes and interfaces MUST accept type parameters. A function's MUST be in scope in its receiver, parameters, default values, return type and body; a struct's or enum's in its fields or payloads; a class's or interface's in its supertypes, constructor, members and their bodies. A type parameter MUST shadow a type of the same name. A duplicate type parameter, or one named like a built-in type other than `Range`, MUST be rejected with `E4010`.

#### Scenario: Generic function, struct and enum
- **WHEN** `fun <T> id(x: T): T = x`, `struct Box<T>(val v: T)` and `enum Option<T> { Some(T), None }` are declared, and `fun f(): Int = id(1)`, `fun g(b: Box<Int>): Int = b.v` and `fun h(): Option<Int> = Option.Some(2)` are checked
- **THEN** the file typechecks successfully

#### Scenario: Generic class and interface
- **WHEN** `interface Source<T> { fun next(): T }`, `class Cell<T>(var value: T) : Source<T> { override fun next(): T = value }` and `fun f(c: Cell<Int>): Int { c.value = 2; return c.next() }` are checked
- **THEN** the file typechecks successfully, `c.next()` being an `Int`

#### Scenario: A type parameter shadows a struct
- **WHEN** `struct T { val n: Int }` and `fun <T> id(x: T): T = x` are declared and `fun f(): String = id("a")` is checked
- **THEN** the file typechecks successfully, because `T` in `id` is its type parameter, not the struct

#### Scenario: Duplicate and built-in type parameter names rejected
- **WHEN** `fun <T, T> f(x: T): T = x` or `fun <Int> g(x: Int): Int = x` is declared
- **THEN** the type checker emits `E4010`

### Requirement: Unbounded Type Parameters Are Move-Only
In a generic function's body, a value of a type parameter that is unbounded, or bounded by `Any` or `Any?`, MUST be neither `Copy` nor `Clone`. It MAY be moved, borrowed, dropped, passed on, returned, wrapped in `T?` or `Heap<T>` and stored in a generic struct. Calling `clone()` on it MUST be `E4018`, accessing a member `E4006`, and applying `==`, `!=`, an ordering or an arithmetic operator to it `E4002`. A class's type parameter is shared (`ownership`).

#### Scenario: Using an unbounded value twice
- **WHEN** `struct Pair<A, B>(val a: A, val b: B)` is declared and `fun <T> dup(x: T): Pair<T, T> = Pair(x, x)` is checked
- **THEN** the borrow checker emits `E5001` at the second `x`, because a type-parameter value moves

#### Scenario: Cloning and comparing an unbounded value rejected
- **WHEN** `fun <T> c(x: &T): T = x.clone()` or `fun <T> same(a: &T, b: &T): Bool = a == b` is checked
- **THEN** the type checker emits `E4018` for `c`, with help suggesting the bound `<T : Clone>`, and `E4002` for `same`

#### Scenario: Comparing type-parameter values names the operator
- **WHEN** `fun <T> same(a: &T, b: &T): Bool = a == b` and `fun <T> differ(a: &T, b: &T): Bool = a != b` are checked
- **THEN** the type checker emits `E4002` for each, saying that operator `==` (or `!=`) cannot be applied to `T` and `T`, with help saying that type parameters have no equality until traits exist

#### Scenario: Moving out of a borrowed type parameter rejected
- **WHEN** `fun <T> get(x: &T): T = x` is checked
- **THEN** the type checker emits `E4017`, because only a `Copy` value is copied out of a borrow

### Requirement: Explicit Type Arguments
A call of a generic function, extension, struct constructor, payload variant or class constructor MAY give its type arguments explicitly, one per type parameter, in declaration order. An extension's type arguments MUST include the type parameters that appear in its receiver. A wrong number of type arguments, or type arguments for a callee that is not generic, MUST be rejected with `WrongTypeArgumentCount` (`E4020`).

#### Scenario: Explicit type arguments
- **WHEN** `fun <T> id(x: T): T = x` and `struct Box<T>(val v: T)` are declared and `fun f(): Int? = id<Int?>(1)` and `fun g(): Box<Int?> = Box<Int?>(null)` are checked
- **THEN** the file typechecks successfully

#### Scenario: A class constructor's explicit type arguments
- **WHEN** `class Cell<T>(var value: T)` is declared and `fun f(): Cell<Any> = Cell<Any>(1)` and `fun g(): Cell<Int> = Cell<Int, Int>(1)` are checked
- **THEN** the type checker accepts `f` and emits `E4020` in `g`

#### Scenario: Wrong number of type arguments rejected
- **WHEN** `fun <T> id(x: T): T = x` and `fun one(): Int = 1` are declared and `fun f(): Int = id<Int, Int>(1)` or `fun g(): Int = one<Int>()` is checked
- **THEN** the type checker emits `E4020` for each, naming the expected and the given number of type arguments
