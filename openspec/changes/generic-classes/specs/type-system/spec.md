## ADDED Requirements

### Requirement: A Value of a Type Parameter That Is a Word
A value of a type parameter that is a word (a class's or interface's, or a function's that `generics` makes one) MUST be assignable to `Any?`, and to `Any` when its bound is not nullable. It MUST accept `==`, `!=`, `===`, `hashCode()`, `toString()`, a template, `print`, `println`, `?:`, `!!` and type tests, as a word does; `null` MUST print `null`.

#### Scenario: Comparing, printing and testing the value of a box
- **WHEN** `class Box<T>(val value: T) { fun same(other: T): Boolean = value == other; fun text(): String = "<$value>"; fun isNumber(): Boolean = value is Int; fun orZero(): Any = value ?: 0 }` is declared and `fun main() { val b = Box(3); println(b.same(3)); println(b.text()); println(b.isNumber()); val n: Box<Int?> = Box(null); println(n.text()); println(n.orZero()); println(Box("s").same("s")) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `<3>`, `true`, `<null>`, `0` and `true`, one per line, and the exit status is 0

## MODIFIED Requirements

### Requirement: Types Without a Word Form Do Not Convert to Any
A struct, an enum, a `List<T>`, a `Heap<T>`, a function type, `Unit`, a reference or a type parameter that is not a word MUST NOT be assignable to `Any` or `Any?`: the mismatch code of its site (`E4002`, `E4004`, `E4005`) MUST be reported, with help saying that a value of the type is not an object yet and can be shared with `Rc(...)`, or, for a reference or a type parameter, that it has no such form.

#### Scenario: A string given for Any rejected
- **WHEN** `struct P { val x: Int }` and `fun show(x: Any) {}` are declared and `fun f(s: String, p: P) { val a: Any = s; show(p) }` is checked
- **THEN** the type checker accepts `val a: Any = s`, a string being an object, and emits `E4004` at `p`, with help saying that a `P` is not an object yet and suggesting `Rc(p)`

#### Scenario: A type parameter given for Any rejected
- **WHEN** `fun <T> f(x: T): Any = x` is checked
- **THEN** the type checker emits `E4005`, with help saying that a `T` is not known to have a word form, and no suggestion of `Rc(...)`

#### Scenario: A class's type parameter given for Any
- **WHEN** `class Box<T>(val value: T) { fun word(): Any? = value }` and `fun <T : Any?> g(x: T): Any? = x` are checked
- **THEN** the file typechecks: both type parameters are words

### Requirement: Type Tests Have Type Boolean
`e is T` and `e !is T` MUST have the type `Boolean`. `e` MUST be an `Any`, a value of a class or interface type or of a type parameter that is a word, the nullable of one, or a shared reference to one, and is read in place, never moved. `T` MUST be `Boolean`, `Char`, a number type, `String`, an `Rc` type, a class or interface (arguments `*` or implied by `e`'s type) or `Any`, or the nullable of one, for which `null` passes. What a test proves is in "Type Tests Give Facts".

#### Scenario: Type tests typecheck
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any, y: &Any?): Boolean = x is Double || x !is Rc<Todo> || y is Char? || y is Any` is checked
- **THEN** the file typechecks, and `x` is still usable after the tests

#### Scenario: A test does not change the operand's type
- **WHEN** `fun f(x: Any): Double = if (x is Double) x else 0.0` and `fun g(x: Any): Double { val t = x is Double; return x }` are checked
- **THEN** `f` typechecks, `x` being a `Double` in the branch the test guards, and the type checker emits `E4005` at `x` in `g`: outside such a branch it is still an `Any`

#### Scenario: Tests between classes and interfaces
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named` and `class Other` are declared and `fun f(s: Shape, n: Named?, c: Circle): Boolean = s is Circle || s is Named || n is Shape || n !is Named? || c is Shape || s is Other` is checked
- **THEN** the file typechecks: `c is Shape` is always true and `s is Other` always false, and neither is an error

#### Scenario: Testing and casting a string
- **WHEN** `fun text(x: &Any): String = if (x is String) x as String else "other"` is declared and `fun main() { val a: Any = "abc"; val n: Any = 7; println(text(a).length); println(text(n)); println((n as? String) == null); println(a as String) }` runs with `--check-allocations`
- **THEN** it prints `3`, `other`, `true` and `abc`, and the exit status is 0

#### Scenario: Tests of generic types
- **WHEN** `interface Source<out T> { fun next(): T }`, `open class Cell<T>(val value: T) : Source<T> { override fun next(): T = value }` and `class IntCell(v: Int) : Cell<Int>(v)` are declared and `fun f(x: Any, s: Source<Int>): Int = if (x is Cell<*> && s is Cell<Int>) s.value else if (s is IntCell) s.value + 1 else 0` and `fun main() { println(f(Cell(1), Cell(4))); println(f(2, IntCell(5))) }` run with `--check-allocations`
- **THEN** stdout is `4` and `6`, one per line: `s is Cell<Int>` is accepted, since `Source<Int>` implies `Cell`'s argument, and narrows `s` to `Cell<Int>`

### Requirement: Tests and Casts That Cannot Be Checked Are Rejected
A test, or a cast that is not a plain conversion, MUST be `InvalidTypeTest` (`E4039`) when its operand is not one a type test accepts, or when its type has no word form or is a type parameter; and a test MUST be when its type's arguments are neither `*` nor implied by its operand's type. The help MUST say which, for a type without a word form that its values are not objects yet, and for arguments to write `*`.

#### Scenario: An operand that is not a word rejected
- **WHEN** `fun f(n: Int, s: String) { val a = n is Int; val b = s as? Char; val c = n as Double }` is checked
- **THEN** the type checker emits `E4039` three times, each naming the operand's type and saying that only an `Any`, an object or the nullable of one is tested or cast

#### Scenario: A type without a word form rejected
- **WHEN** `struct P { val x: Int }` is declared and `fun f(x: Any) { val a = x is Heap<Int>; val b = x as? P; val c = x as List<Any> }` and `fun <T> g(x: Any): Boolean = x is T` are checked
- **THEN** the type checker emits `E4039` four times, the first three with help saying that the type's values are not objects yet, and the fourth saying that a type parameter cannot be tested

#### Scenario: A test of an erased argument rejected, a cast of one accepted
- **WHEN** `class Box<T>(val value: T)` is declared and `fun f(x: Any): Boolean = x is Box<Int>` and `fun g(x: Any): Int = (x as Box<Int>).value` are checked
- **THEN** the type checker emits `E4039` in `f`, saying that the argument `Int` cannot be checked and suggesting `Box<*>`, and accepts `g`

### Requirement: Parts Without a Text Form Are Rejected
A template part MUST be rejected with `E4026` at the part (the name of a name part, the expression of an expression part) when it is nullable (any `T?`, including `String?` and `null`), `Unit`, a function value or a type parameter that is not a word, or when it has no `toString()` member usable by "Other Template Parts Call toString". The diagnostic MUST name the type and the reason.

#### Scenario: A nullable part rejected
- **WHEN** `fun f(name: String?, n: Int?): String = "Hello $name, ${n}"` is checked
- **THEN** the type checker emits `E4026` at `name` and at `n`, and accepts `fun g(name: String?): String = "Hello ${name ?: "guest"}"`

#### Scenario: Unit and function parts rejected
- **WHEN** `fun log() {}`, `fun f(): String = "${log()}"`, `fun g(h: () -> Int): String = "$h"` and `fun <T> k(t: T): String = "$t"` are checked
- **THEN** the type checker emits `E4026` in each of `f`, `g` and `k`

### Requirement: Output Built-In Arguments
`print` and `println` (`/prism/core`) MUST take one positional argument, `println` also none, with a text form by the rule of template parts ("Built-In Text Forms of Template Parts", "Other Template Parts Call toString"). An argument without one (a nullable, `Unit`, a function value, a type parameter that is not a word, or a struct or enum without a usable `toString()`) MUST be `E4026`, with a template part's help. Another count or a named argument MUST be `E4004`. A call MUST have type `Unit`.

#### Scenario: Printing an unsupported value
- **WHEN** `struct P { val x: Int }` is declared without a `toString()` and `fun f(n: Int?) { println(P(1)); println(n); println({ 1 }) }` is checked
- **THEN** the type checker emits `E4026` for each of the three arguments, the first with help suggesting `fun P.toString(): String` and the second with help suggesting `?:`

#### Scenario: Wrong argument count or form
- **WHEN** `fun f() { print(); println(1, 2); println(value = 1) }` is checked
- **THEN** the type checker emits `E4004` for each of the three calls

### Requirement: Classes and Interfaces Are Subtypes of Their Supertypes
A value of a class type MUST be assignable to each class it extends and each interface it implements, directly or through others, with the arguments its supertypes are given substituted and compared by their variance; an interface's to each interface it extends; both to `Any`, their nullables to the nullables. The conversion MUST keep the object, and nothing MUST convert the other way without a cast. Two branches of class types MUST join to their nearest common superclass, or `Any`.

#### Scenario: Up, never down
- **WHEN** `interface Named`, `open class Shape : Named`, `class Circle : Shape()` and `class Square : Shape()` are declared and `fun a(c: Circle): Shape = c`, `fun b(c: Circle?): Named? = c`, `fun d(c: Circle): Any = c`, `fun e(s: Shape): Circle = s` and `fun f(n: Named): Shape = n` are checked
- **THEN** `a`, `b` and `d` typecheck, and the type checker emits `E4005` in `e` and in `f`, each with help suggesting `as`

#### Scenario: The join of two branches
- **WHEN** with those declarations and `class Other`, `fun g(flag: Boolean): Shape { val s = if (flag) Circle() else Square(); return s }` and `fun h(flag: Boolean): Shape { val s = if (flag) Circle() else Other(); return s }` are checked
- **THEN** `g` typechecks, `s` having the type `Shape`, and the type checker emits `E4005` in `h`, where `s` is an `Any`

#### Scenario: Supertypes with arguments
- **WHEN** `interface Source<T> { fun next(): T }`, `open class Cell<T>(val value: T) : Source<T> { override fun next(): T = value }` and `class Ints : Cell<Int>(1)` are declared and `fun a(i: Ints): Source<Int> = i`, `fun b(c: Cell<Long>): Source<Long> = c` and `fun c(i: Ints): Source<Any> = i` are checked
- **THEN** `a` and `b` typecheck, and the type checker emits `E4005` in `c`: `Source`'s parameter is invariant
