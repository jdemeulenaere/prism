## ADDED Requirements

### Requirement: A Type Argument May Be a Star
A type argument MAY be written `*`, a star projection, wherever a type with arguments is written. A type argument written `out T` or `in T`, a use-site projection, MUST be rejected with `E2001`, saying that variance is declared on the type parameter and suggesting `*` or a type parameter.

#### Scenario: Stars and use-site projections
- **WHEN** parsing `fun f(b: Box<*>, p: Pair<Int, *>?): Boolean = b is Box<*>`, and then `fun g(xs: MutableList<out Number>) {}` and `fun h(c: Comparator<in Int>) {}`
- **THEN** the first parses with two star projections in its parameter types and one in its test, and the parser reports `E2001` for `out Number` and for `in Int`, each saying that variance is declared on the type parameter

## MODIFIED Requirements

### Requirement: Type Parameter Lists
A function MUST declare its type parameters between `fun` and its name or receiver (`fun <T> id(x: T)`), and a struct, enum, class or interface after its name. A list MUST hold one or more names, optionally with a trailing comma. A class's or interface's MAY be marked `out` or `in`; a function's, class's or interface's MAY have one bound, a type. Type parameters after a function's name, an empty list, a second bound, variance on a function's, and a bound in a struct or enum MUST be `E2001`.

#### Scenario: Type parameter lists
- **WHEN** parsing `fun <T> id(x: T): T = x`, `public compose fun <T : Copy, U : Clone,> show(a: T, b: U) {}`, `mut fun <T> Box<T>.put(v: T) {}`, `struct Pair<A, B>(val a: A, val b: B)` and `enum Option<T> : Copy { Some(T), None }`
- **THEN** each declaration parses with its type parameters in order, `T` bounded by `Copy` and `U` by `Clone` in `show`

#### Scenario: Variance and bounds on classes, interfaces and functions
- **WHEN** parsing `class Box<out T : Any>(val value: T)`, `fun interface Comparator<in T> { fun compare(a: T, b: T): Int }`, `abstract class ViewModel<S>` and `fun <T : Comparable<T>> larger(a: T, b: T): T = a`
- **THEN** `Box` has the `out` type parameter `T` bounded by `Any`, `Comparator` the `in` type parameter `T`, `ViewModel` the invariant `S`, and `larger` the type parameter `T` bounded by `Comparable<T>`

#### Scenario: Type parameters after the function name rejected
- **WHEN** parsing `fun id<T>(x: T): T = x` or `fun User.f<T>(x: T) {}`
- **THEN** the parser reports `E2001`, saying that type parameters go before the name, as in `fun <T> id(...)`

#### Scenario: Malformed type parameter lists rejected
- **WHEN** parsing `fun <> f() {}`, `fun <T : A : B> f(x: T) {}`, `fun <out T> f(x: T) {}` or `struct Box<T : Copy>(val v: T)`
- **THEN** the parser reports `E2001`: a list needs a type parameter, a type parameter has one bound, variance is declared on a class's or an interface's type parameters, and struct and enum type parameters cannot be bounded yet

### Requirement: Class Forms That Are Not Supported Yet Are Rejected
The parser MUST reject with `E2001`, naming the form as not supported yet: a type parameter list on a member function; the modifiers `sealed`, `data`, `enum`, `value`, `inner`, `annotation`, `lateinit`, `inline`, `infix` and `suspend` on a declaration or a member; `object` and `companion object` declarations; a delegate (`by`), also after a supertype; a member with a receiver; a class in a function body; and a labelled `this@`.

#### Scenario: Forms of later packets
- **WHEN** parsing `class K { fun <T> id(x: T): T = x }`, `data class P(val x: Int)`, `sealed interface Expr`, `class C { companion object { } }`, `object Registry`, `class D { val x by lazy { 1 } }`, `class F(l: Listener) : Listener by l`, `class E { fun Int.twice(): Int = this * 2 }` or `fun f() { class Local }`
- **THEN** the parser reports `E2001` for each, naming type parameters on a member function, `data`, `sealed`, `companion object`, object declarations, `by` twice, a member with a receiver and a class in a function body

#### Scenario: Forms that are supported now
- **WHEN** parsing `class Vm : ViewModel()`, `open class A`, `class B : A() { override fun toString(): String = "b" }`, `abstract class S { protected abstract fun f(): Int }`, `class Box<T>(val value: T)` and `interface Source<out T> { fun next(): T }`
- **THEN** each parses
