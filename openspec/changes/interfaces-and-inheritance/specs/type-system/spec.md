# Spec Delta: type-system

## ADDED Requirements

### Requirement: Classes and Interfaces Are Subtypes of Their Supertypes
A value of a class type MUST be assignable to the type of each class it extends and each interface it implements, directly or through others, and a value of an interface type to each interface that one extends; both MUST be assignable to `Any`, and their nullables to the nullables. The conversion MUST keep the object. Nothing MUST convert the other way without a cast. Two branches of class types MUST join to their nearest common superclass, or to `Any` when they have none.

#### Scenario: Up, never down
- **WHEN** `interface Named`, `open class Shape : Named`, `class Circle : Shape()` and `class Square : Shape()` are declared and `fun a(c: Circle): Shape = c`, `fun b(c: Circle?): Named? = c`, `fun d(c: Circle): Any = c`, `fun e(s: Shape): Circle = s` and `fun f(n: Named): Shape = n` are checked
- **THEN** `a`, `b` and `d` typecheck, and the type checker emits `E4005` in `e` and in `f`, each with help suggesting `as`

#### Scenario: The join of two branches
- **WHEN** with those declarations and `class Other`, `fun g(flag: Boolean): Shape { val s = if (flag) Circle() else Square(); return s }` and `fun h(flag: Boolean): Shape { val s = if (flag) Circle() else Other(); return s }` are checked
- **THEN** `g` typechecks, `s` having the type `Shape`, and the type checker emits `E4005` in `h`, where `s` is an `Any`

### Requirement: Type Tests Give Facts
`p is T` MUST give the stable path `p` the fact that it is a `T` where the test is true, and `p !is T` where it is false; `p as T` MUST give it to the code that runs after the cast. A fact of a type that is not nullable MUST also be the fact that `p` is not `null`. Type facts MUST follow every rule null facts follow: where they hold, what ends them, loops, lambdas and `var` locals.

#### Scenario: Narrowing through an if, a return and a cast
- **WHEN** `open class Shape`, `class Circle(val r: Int) : Shape()` and `class Square(val side: Int) : Shape()` are declared and `fun a(s: Shape): Int = if (s is Circle) s.r else 0`, `fun b(s: Shape?): Int { if (s !is Square) return 0; return s.side }`, `fun c(x: Any): Int { x as Circle; return x.r }` and `fun d(s: Shape, t: Shape): Int = if (s is Circle && t is Square) s.r + t.side else 0` are checked
- **THEN** every function typechecks

#### Scenario: A fact ends where a null fact would
- **WHEN** with those declarations `fun e(shapes: List<Shape>): Int { var s = shapes[0]; if (s is Circle) { s = shapes[1]; return s.r }; return 0 }` is checked
- **THEN** the type checker emits `E4006` for `r`: the assignment ended the fact

### Requirement: A Narrowed Path Has the Type It Was Tested For
A read of a path with type facts MUST have the one known type that is a subtype of its declared type and of every other type known of it; when no known type is a subtype of the others, the type tested last. A narrowed read to a class or interface type MUST be the same object, with no test of its own; one to a scalar type MUST be the value the word holds.

#### Scenario: Narrowing a word to an object and to a number
- **WHEN** `interface Named { fun id(): Int }` and `class Todo(val n: Int) : Named { override fun id(): Int = n }` are declared and `fun show(x: Any?): Int = if (x is Todo) x.n else if (x is Named) x.id() else if (x is Int) x + 1 else if (x is Double) x.toInt() else 0` and `fun main() { println(show(Todo(4))); println(show(41)); println(show(2.5)); println(show(null)) }` run with `--check-allocations`
- **THEN** stdout is `4`, `42`, `2` and `0`, one per line, and the exit status is 0

#### Scenario: Two unrelated facts
- **WHEN** `interface Named { fun id(): Int }`, `open class Shape { fun area(): Int = 1 }` and `fun f(x: Any): Int = if (x is Shape && x is Named) x.id() + x.area() else 0` are checked
- **THEN** the type checker emits `E4006` for `area`, with help suggesting `(x as Shape).area()`: `x` has the type tested last, `Named`

### Requirement: Type Facts Meet at Joins
Where two paths of control join, a path MUST keep a type fact both sides hold; a type one side holds and a supertype of it the other holds MUST be kept as the supertype; any other type fact MUST end.

#### Scenario: Two subclasses meet as their superclass
- **WHEN** `open class Shape { fun area(): Int = 1 }`, `open class Round : Shape()`, `class Circle : Round()` and `fun f(x: Any, flag: Boolean): Int { if (flag) { if (x !is Circle) return 0 } else { if (x !is Round) return 0 }; return x.area() }` are checked
- **THEN** the function typechecks: after the `if`, `x` is a `Round`

### Requirement: Open Properties Are Not Narrowed
A `val` property MUST be a step of a stable path only when it is final and has its default getter: a property that is `open`, an override that a subclass may override again, and a property of an interface MUST NOT be narrowed, by a null fact or a type fact, and the help MUST say that a subclass may give the property a getter.

#### Scenario: A final and an open property
- **WHEN** `open class Shape`, `class Circle(val r: Int) : Shape()`, `open class Holder(val fixed: Shape) { open val loose: Shape = fixed }` and `fun f(h: Holder): Int { if (h.fixed is Circle) { return h.fixed.r }; if (h.loose is Circle) { return h.loose.r }; return 0 }` are checked
- **THEN** the type checker accepts `h.fixed.r` and emits `E4006` for `h.loose.r`, with help saying that `loose` is open and suggesting to read it into a `val` first

## MODIFIED Requirements

### Requirement: Type Tests Have Type Boolean
`e is T` and `e !is T` MUST have the type `Boolean`. `e` MUST be an `Any`, a value of a class or interface type, the nullable of one, or a shared reference to one, and is read in place, never moved. `T` MUST be `Boolean`, `Char`, a number type, an `Rc` type, a class, an interface or `Any`, or the nullable of one, for which `null` passes. What a test proves about `e` afterwards is in "Type Tests Give Facts".

#### Scenario: Type tests typecheck
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any, y: &Any?): Boolean = x is Double || x !is Rc<Todo> || y is Char? || y is Any` is checked
- **THEN** the file typechecks, and `x` is still usable after the tests

#### Scenario: A test does not change the operand's type
- **WHEN** `fun f(x: Any): Double = if (x is Double) x else 0.0` and `fun g(x: Any): Double { val t = x is Double; return x }` are checked
- **THEN** `f` typechecks, `x` being a `Double` in the branch the test guards, and the type checker emits `E4005` at `x` in `g`: outside such a branch it is still an `Any`

#### Scenario: Tests between classes and interfaces
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named` and `class Other` are declared and `fun f(s: Shape, n: Named?, c: Circle): Boolean = s is Circle || s is Named || n is Shape || n !is Named? || c is Shape || s is Other` is checked
- **THEN** the file typechecks: `c is Shape` is always true and `s is Other` always false, and neither is an error

### Requirement: Casts Convert a Word to a Type With a Word Form
`e as T` MUST have the type `T` and `e as? T` the type `T?`. When `e` is assignable to `T`, `e as T` MUST be that conversion and nothing more, and `e as? T` that conversion as a `T?`. Otherwise `e` MUST be an operand a type test accepts, and `T` a type that a type test accepts. Whether the cast succeeds is decided when the program runs (`execution`).

#### Scenario: Casts typecheck
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any, y: Any?, r: &Any): Double { val c: Char? = y as Char?; val t: Rc<Todo>? = y as? Rc<Todo>; val up: Any? = 1.5 as Any?; val b: Boolean = r as Boolean; return x as Double }` is checked
- **THEN** the file typechecks, and `1.5 as Any?` is the conversion of `1.5` to `Any?`

#### Scenario: A safe cast to a nullable type has that type
- **WHEN** `fun f(x: Any?): Double? = x as? Double?` is checked
- **THEN** the file typechecks: the cast has the type `Double?`, not a nullable of it

#### Scenario: A safe cast that cannot fail
- **WHEN** `struct Todo { val title: String }` is declared and a `main` runs `val a: Any? = 1.5 as? Any; val t = Rc(Todo("t")); val b: Any? = t.clone() as? Any; val c: Rc<Todo>? = t as? Rc<Todo>; val d: Char? = 'c' as? Char` and prints `a == 1.5`, `b != null`, `c != null` and `d ?: 'z'`, with `--check-allocations`
- **THEN** it prints `true`, `true`, `true` and `c`, and exits with status 0: each safe cast is the conversion of its operand, as a nullable

#### Scenario: Casts down a hierarchy and to an interface
- **WHEN** `interface Named`, `open class Shape` and `class Circle(val r: Int) : Shape(), Named` are declared and `fun f(s: Shape, n: Named, a: Any): Int { val c: Circle = s as Circle; val d: Circle? = n as? Circle; val e: Named = a as Named; val up: Shape = c as Shape; return c.r }` is checked
- **THEN** the file typechecks, and `c as Shape` is the conversion of `c` to `Shape`

### Requirement: Tests and Casts That Cannot Be Checked Are Rejected
A type test, or a cast that is not a plain conversion, MUST be rejected with `InvalidTypeTest` (`E4039`) when its operand is neither an `Any`, a value of a class or interface type nor the nullable of one, or when its type has no word form or is a type parameter. The help MUST say which, and for a type without a word form that its values are not objects yet.

#### Scenario: An operand that is not a word rejected
- **WHEN** `fun f(n: Int, s: String) { val a = n is Int; val b = s as? Char; val c = n as Double }` is checked
- **THEN** the type checker emits `E4039` three times, each naming the operand's type and saying that only an `Any`, an object or the nullable of one is tested or cast

#### Scenario: A type without a word form rejected
- **WHEN** `struct P { val x: Int }` is declared and `fun f(x: Any) { val a = x is String; val b = x as? P; val c = x as List<Any> }` and `fun <T> g(x: Any): Boolean = x is T` are checked
- **THEN** the type checker emits `E4039` four times, the first three with help saying that the type's values are not objects yet, and the fourth saying that a type parameter cannot be tested
