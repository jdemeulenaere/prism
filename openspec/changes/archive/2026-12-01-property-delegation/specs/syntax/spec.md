## MODIFIED Requirements

### Requirement: Member Properties and Their Accessors
A member property MUST be `val` or `var`, a name, an optional `:` and type, then either `by` and a delegate expression (with no initializer or custom accessor body, and an optional visibility-only `set` on a `var`), or an optional `=` and initializer and optional accessors: `get()` with an expression or block body and, for a `var`, `set(` a parameter name `)` with a body or `set` alone after a visibility, in either order. An accessor MAY follow the property's type on the same line, and MUST start on a following line after an initializer or delegate.

#### Scenario: Accessors parse
- **WHEN** parsing a class body holding, each on its own line, `var filter: Int = 0`, `private set`, `val left: Int get() = total - done`, `var name: String = ""`, `get() = field` and `set(value) { field = value }`
- **THEN** it parses as three properties: the first with a private default setter, the second with a getter on its line, the third with a getter and a setter after its initializer

#### Scenario: Delegated member properties parse
- **WHEN** parsing a class body holding `val title by lazy { "hi" }`, `var count: Int by mutableStateOf(0)` followed on the next line by `private set`, and `override val label: String by provider`
- **THEN** each parses as a delegated property with its visibility, modifiers, optional type, delegate expression and optional visibility-only setter

### Requirement: Class Forms That Are Not Supported Yet Are Rejected
The parser MUST reject with `E2001`, naming the form as not supported yet: type parameters on a member function; `value`, `inner`, `annotation`, `lateinit`, `infix` and `suspend`; class delegation (`by` after a supertype); delegated top-level, extension, constructor or interface properties; a member with a receiver; a class or object in a function body; a labelled `this@`; a top-level `typealias`; and the forms of "Enum Class Bodies". The last two say what to write instead.

#### Scenario: Forms of later packets
- **WHEN** parsing `class K { fun <T> id(x: T): T = x }`, `value class Dp(val value: Float)`, `val x by lazy { 1 }` at top level, `class F(l: Listener) : Listener by l`, `class E { fun Int.twice(): Int = this * 2 }`, `fun f() { class Local }`, `fun g() { object Local }` or `typealias Handler = (Int) -> Unit`
- **THEN** the parser reports `E2001` for each, naming type parameters on a member function, `value`, top-level property delegation, delegation to an object (`by`), a member with a receiver, a class in a function body, an object in a function body and type aliases

#### Scenario: Forms of enum class bodies
- **WHEN** parsing `enum class Op { Plus { override fun apply(a: Int, b: Int): Int = a + b }; abstract fun apply(a: Int, b: Int): Int }`, `enum class Size : Labelled { Big }`, `class Card { enum class Suit { Hearts } }`, `enum class S(val w: Int) { A(1); val doubled = w * 2 }` or `enum class T { A; override fun toString(): String = "t" }`
- **THEN** the parser reports `E2001` for each, naming the form and saying what to write instead: one member with a `when (this)` over the entries, the members without the interface, the enum class at the top level, the property's type, and a final member

#### Scenario: Forms that are supported now
- **WHEN** parsing `class Vm : ViewModel()`, `open class A`, `class B : A() { override fun toString(): String = "b" }`, `abstract class S { protected abstract fun f(): Int }`, `class Box<T>(val value: T)`, `interface Source<out T> { fun next(): T }`, `data class P(val x: Int)`, `sealed interface Expr`, `class C { companion object { } }`, `object Registry` and `class D { val x by lazy { 1 } }`
- **THEN** each parses

## ADDED Requirements

### Requirement: Delegated Locals and Properties
`val name[: Type] by expr` and `var name[: Type] by expr` MUST parse as delegated declarations in block statement position and in a class body (not in an interface). Combining `by` with `=` or custom `get()`/`set(...)` bodies, or using `by` on top-level `val`, extension properties, constructor parameters or supertypes, MUST be `E2001` naming the unsupported form. `by` MUST stay an ordinary identifier everywhere else.

#### Scenario: Delegated locals parse and by stays an identifier
- **WHEN** parsing `fun f(by: Int): Int { var count by mutableStateOf(by); val lazyVal: Int by lazy { count }; return lazyVal }`
- **THEN** `by` in the parameter and expression parses as an identifier, and both local declarations parse as delegated bindings

#### Scenario: Unsupported delegation forms rejected
- **WHEN** parsing `val x by e` at top level, `val Int.x by e`, `class A(val x by e)`, `interface I { val x by e }`, `class B { val x = 1 by e }`, `class C { val x by e\n get() = 1 }` or `class D : I by d`
- **THEN** the parser reports `E2001` for each, naming the unsupported form
