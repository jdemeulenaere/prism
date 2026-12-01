# Spec Delta: syntax

## ADDED Requirements

### Requirement: Inline Modifiers
`inline` MUST be accepted before `fun` on a top-level function, an extension and a member, and `noinline` and `crossinline` before a parameter of function type of an `inline fun`, as in Kotlin. `noinline` or `crossinline` anywhere else, and `reified`, MUST be `E2001`. `prism fmt` MUST print them in Kotlin's order.

#### Scenario: Inline functions and their parameter modifiers
- **WHEN** parsing `inline fun <T> T.also(block: (T) -> Unit): T { block(this); return this }` and `inline fun each(noinline log: () -> Unit, crossinline body: () -> Unit) {}`
- **THEN** both parse, `also` and `each` are inline functions, `log` is `noinline` and `body` is `crossinline`

#### Scenario: Parameter modifiers outside an inline function rejected
- **WHEN** parsing `fun f(noinline g: () -> Unit) {}`, `inline fun h(crossinline n: Int) {}` or `inline fun <reified T> k() {}`
- **THEN** the parser reports `E2001` for each, naming the modifier and, for `reified`, saying it is not supported yet

### Requirement: A Reference to a Function Type Is Rejected
`&` before a function type, with or without a receiver, parenthesized or not, MUST be rejected with `E2001`, with a message saying that a function value is shared and is written without `&`.

#### Scenario: A function reference type rejected
- **WHEN** parsing `fun f(onClick: &() -> Unit) {}` or `fun g(p: &(Scope.(Int) -> Int)) {}`
- **THEN** the parser reports `E2001` at `&` for each, saying to write the function type alone

## MODIFIED Requirements

### Requirement: Class Forms That Are Not Supported Yet Are Rejected
The parser MUST reject with `E2001`, naming the form as not supported yet: type parameters on a member function; `value`, `inner`, `annotation`, `lateinit`, `infix` and `suspend`; class delegation (`by` after a supertype); delegated top-level, extension, constructor or interface properties; a member with a receiver; a class or object in a function body; a labelled `this@`; a top-level `typealias`; and the forms of "Enum Class Bodies". The last two say what to write instead.

#### Scenario: Forms of later packets
- **WHEN** parsing `class K { fun <T> id(x: T): T = x }`, `value class Dp(val value: Float)`, `val x by lazy { 1 }` at top level, `class F(l: Listener) : Listener by l`, `class E { fun Int.twice(): Int = this * 2 }`, `fun f() { class Local }`, `fun g() { object Local }` or `typealias Handler = (Int) -> Unit`
- **THEN** the parser reports `E2001` for each, naming type parameters on a member function, `value`, top-level property delegation, delegation to an object (`by`), a member with a receiver, a class in a function body, an object in a function body and type aliases

#### Scenario: Forms of enum class bodies
- **WHEN** parsing `enum class Op { Plus { override fun apply(a: Int, b: Int): Int = a + b }; abstract fun apply(a: Int, b: Int): Int }`, `enum class Size : Labelled { Big }`, `class Card { enum class Suit { Hearts } }`, `enum class S(val w: Int) { A(1); val doubled = w * 2 }` or `enum class T { A; override fun toString(): String = "t" }`
- **THEN** the parser reports `E2001` for each, naming the form and saying what to write instead: one member with a `when (this)` over the entries, the members without the interface, the enum class at the top level, the property's type, and a final member

#### Scenario: Forms that are supported now
- **WHEN** parsing `class Vm : ViewModel()`, `open class A`, `class B : A() { override fun toString(): String = "b" }`, `abstract class S { protected abstract fun f(): Int }`, `class Box<T>(val value: T)`, `interface Source<out T> { fun next(): T }`, `data class P(val x: Int)`, `sealed interface Expr`, `class C { companion object { } }`, `object Registry`, `class D { val x by lazy { 1 } }` and `class L { inline fun each(f: (Int) -> Unit) {} }`
- **THEN** each parses

## REMOVED Requirements

### Requirement: Escaping Parameter Modifier
**Reason**: `escaping` leaves the language (D-025): every function parameter that is not an inline parameter may be kept, as in Kotlin.
**Migration**: Remove `escaping`; it becomes an ordinary identifier again.
