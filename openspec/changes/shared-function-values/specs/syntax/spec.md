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

### Requirement: Contextual Keyword Identifier Permissibility
`compose`, `consuming`, `context`, `external`, `inline`, `intrinsic`, `noinline`, `crossinline` and `vararg` MUST be contextual modifiers: `consuming` and `inline` only directly before `fun`; `context`, `external` and `intrinsic` only at a top-level declaration's start; `noinline`, `crossinline` and `vararg` only before a parameter's name. Elsewhere each is a plain name. `attached`, `capture` and `escaping` MUST be plain names everywhere.

#### Scenario: Member access on compose identifier
- **WHEN** code accesses a property or method named compose (`pipeline.compose(step)`)
- **THEN** `compose` is parsed as a valid identifier expression rather than a modifier keyword

#### Scenario: Named argument called compose
- **WHEN** a call passes a named argument called `compose` (`g(compose = 1)`) or a closure declares a parameter called `compose` (`{ compose -> compose }`)
- **THEN** `compose` is parsed as the argument name or parameter name, not as a modifier or an assignment

#### Scenario: consuming as an identifier
- **WHEN** parsing `fun consuming(consuming: Int): Int = consuming`, `fun f() { val consuming = 1; g(consuming = consuming) }` and `x.consuming()`
- **THEN** each `consuming` parses as a function, parameter, variable, argument or member name, not as a modifier

#### Scenario: escaping as an identifier
- **WHEN** parsing `fun escaping(escaping: Int): Int = escaping`, `fun f(x: escaping, y: escaping?) {}`, `fun g() { val escaping = 1; h(escaping = escaping) }` and `x.escaping()`
- **THEN** each `escaping` parses as a function, parameter, variable, argument, member or type name, and `fun f(g: escaping () -> Unit)` is `E2001`, since `escaping` is no longer a modifier

#### Scenario: external and intrinsic as identifiers
- **WHEN** parsing `fun external(intrinsic: Int): Int = intrinsic`, `fun f() { val external = 1; g(intrinsic = external) }` and `x.intrinsic()`
- **THEN** each `external` and `intrinsic` parses as a function, parameter, variable, argument or member name, not as a modifier

#### Scenario: context as an identifier
- **WHEN** parsing `fun context(context: Int): Int = context`, `fun f() { val context = 1; g(context = context); context(context) }`, `struct context { val x: Int }` and `x.context()`
- **THEN** each `context` parses as a function, parameter, variable, argument, callee, type or member name, not as a modifier

#### Scenario: attached and capture as identifiers
- **WHEN** parsing `fun attached(attached: Int): Int = attached`, `fun f(x: attached, capture: Int) {}`, `fun g() { val capture = 1; h(attached = capture) }` and `x.capture()`
- **THEN** each `attached` and `capture` parses as a function, parameter, variable, argument, member or type name, and `fun f(g: attached () -> Unit)` and `capture fun g()` are `E2001`, since neither is a modifier any more

#### Scenario: vararg as an identifier
- **WHEN** parsing `fun vararg(vararg: Int): Int = vararg`, `fun f(vararg vararg: Int) {}`, `fun g(x: vararg) {}`, `fun h() { val vararg = 1; k(vararg = vararg) }` and `x.vararg()`
- **THEN** each `vararg` parses as a function, parameter, variable, argument, member or type name, except the first `vararg` of `f`, which is the modifier of the parameter `vararg`

### Requirement: Vararg Parameter Modifier
A parameter of a `fun` declaration MAY be written with `vararg` before its name (`vararg elements: T`), the written type being the element type. A second `vararg` parameter in one declaration, a default value on one, and `vararg` on a struct's constructor field, a closure parameter, a context parameter or a parameter in a function type MUST each be rejected with `E2001`.

#### Scenario: Vararg parameters
- **WHEN** parsing `fun sum(vararg xs: Int): Int = 0`, `public fun <T> listOf(vararg elements: T): List<T> = elements`, `fun Builder.items(vararg names: String, separator: String = ", ") {}` and `compose fun Row(vararg labels: String) {}`
- **THEN** `xs`, `elements`, `names` and `labels` are vararg parameters with the element types `Int`, `T`, `String` and `String`, and `separator` is an ordinary parameter after the vararg

#### Scenario: Misplaced vararg rejected
- **WHEN** parsing `fun a(vararg x: Int, vararg y: Int) {}`, `fun b(vararg x: Int = 1) {}`, `struct S(vararg xs: Int)`, `fun d(f: (vararg Int) -> Unit) {}` or `fun e() { val g = { vararg x -> x } }`
- **THEN** the parser reports `E2001` for each, the first saying that a function has at most one vararg parameter and the second that a vararg's default is the empty list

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
