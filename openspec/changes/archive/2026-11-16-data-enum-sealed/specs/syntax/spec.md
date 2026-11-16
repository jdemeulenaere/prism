## ADDED Requirements

### Requirement: Data, Sealed and Enum Class Declarations
`data` before `class`, `sealed` before `class` or `interface`, and `enum` before `class` MUST be read as modifiers of the declaration, after its annotations and visibility and with the inheritance modifiers, at top level and in a class body. The words MUST stay identifiers everywhere else, and `enum` alone MUST still start a Prism enum.

#### Scenario: Parsing the modifiers
- **WHEN** parsing `public data class Post(val id: Int, val title: String,)`, `sealed interface Expr { data class Num(val value: Double) : Expr }`, `sealed class Shape`, `enum class Color(val rgb: Int) { Red(0xFF0000), Green(0x00FF00); fun hex(): String = "" }`, `enum Old { A, B }` and `fun f(data: Int, sealed: Int): Int = data + sealed`
- **THEN** each parses: a data class, a sealed interface holding a nested data class, a sealed class, an enum class with two entries and a member, a Prism enum, and a function whose parameters are named `data` and `sealed`

### Requirement: Enum Class Bodies
An enum class's body MUST start with its entries, separated by commas with an optional trailing comma, each a name with an optional argument list; a `;` MUST end the entries when members follow, and MAY end them otherwise. A member before the entries, or members without the `;`, MUST be `E2001`.

#### Scenario: Entries with arguments and a trailing comma
- **WHEN** parsing `enum class Color(val rgb: Int) { Red(0xFF0000), Green(0x00FF00); fun hex(): String = "" }` and `enum class E { A, B, }`
- **THEN** the first has two entries with arguments and one member, and the second two entries

#### Scenario: Members without the semicolon
- **WHEN** parsing `enum class E { A, B fun f(): Int = 1 }`
- **THEN** the parser reports `E2001`, saying that a `;` ends the entries before members

### Requirement: Object Declarations
`object Name [: Supertypes] [{ members }]` and `data object Name …` MUST parse as object declarations at top level and in a class body, and `companion object [Name] [: Supertypes] [{ members }]` in a class or interface body. The body MUST be a class body without constructors. `companion` MUST stay an identifier elsewhere.

#### Scenario: Parsing objects
- **WHEN** parsing `object Registry { val items: Int = 0 }`, `data object Loading : FeedUiState`, `class Todo { companion object Factory : Maker { fun create(): Todo = Todo() } }` and `fun f(companion: Int): Int = companion`
- **THEN** each parses: an object with a property, a data object with a supertype, a class with a companion named `Factory`, and a function with a parameter named `companion`

### Requirement: When Conditions
A branch of a `when` with a subject MUST accept, among its comma-separated conditions, `is` and `!is` followed by a type, and `in` and `!in` followed by an expression, as in Kotlin, before an optional guard. In a branch of a `when` without a subject they MUST be `E2001`, as patterns are there.

#### Scenario: Parsing conditions
- **WHEN** parsing `when (x) { is Circle, is Square -> 1; !is Shape -> 2; in odd -> 3; !in 0..9 -> 4; is Success if x.ok -> 5; else -> 6 }`
- **THEN** the branches hold two type tests, a negated type test, a membership, a negated membership of a range, and a type test with a guard

### Requirement: Destructuring Lambda Parameters
A lambda's parameter MUST be accepted as a parenthesized list of destructuring entries, `{ (a, b) -> }` and `{ i, (k, _) -> }`, each entry as in a destructuring declaration's list.

#### Scenario: Parsing a destructuring lambda
- **WHEN** parsing `xs.forEach { (author, count) -> println(author) }` and `ys.forEachIndexed { i, (k, _) -> println(k) }`
- **THEN** the first lambda has one destructuring parameter of two entries, and the second a plain parameter `i` and a destructuring one of two entries, the second skipped

## MODIFIED Requirements

### Requirement: Class Forms That Are Not Supported Yet Are Rejected
The parser MUST reject with `E2001`, naming the form as not supported yet: a type parameter list on a member function; the modifiers `value`, `inner`, `annotation`, `lateinit`, `inline`, `infix` and `suspend` on a declaration or a member; a delegate (`by`), also after a supertype; a member with a receiver; a class or an object in a function body; a labelled `this@`; a top-level `typealias`, which says to write the type it stands for; and, saying what to write instead, an enum class entry with a body, an enum class with a supertype, an enum class in a class, and an open, abstract or overriding member or an untyped property of an enum class.

#### Scenario: Forms of later packets
- **WHEN** parsing `class K { fun <T> id(x: T): T = x }`, `value class Dp(val value: Float)`, `class D { val x by lazy { 1 } }`, `class F(l: Listener) : Listener by l`, `class E { fun Int.twice(): Int = this * 2 }`, `fun f() { class Local }`, `fun g() { object Local }` or `typealias Handler = (Int) -> Unit`
- **THEN** the parser reports `E2001` for each, naming type parameters on a member function, `value`, `by` twice, a member with a receiver, a class in a function body, an object in a function body and type aliases

#### Scenario: Forms of enum class bodies
- **WHEN** parsing `enum class Op { Plus { override fun apply(a: Int, b: Int): Int = a + b }; abstract fun apply(a: Int, b: Int): Int }`, `enum class Size : Labelled { Big }`, `class Card { enum class Suit { Hearts } }`, `enum class S(val w: Int) { A(1); val doubled = w * 2 }` or `enum class T { A; override fun toString(): String = "t" }`
- **THEN** the parser reports `E2001` for each, naming the form and saying what to write instead: one member with a `when (this)` over the entries, the members without the interface, the enum class at the top level, the property's type, and a final member

#### Scenario: Forms that are supported now
- **WHEN** parsing `class Vm : ViewModel()`, `open class A`, `class B : A() { override fun toString(): String = "b" }`, `abstract class S { protected abstract fun f(): Int }`, `class Box<T>(val value: T)`, `interface Source<out T> { fun next(): T }`, `data class P(val x: Int)`, `sealed interface Expr`, `class C { companion object { } }` and `object Registry`
- **THEN** each parses

### Requirement: Object Expressions
The word `object` followed by `:` and a supertype list, or directly by `{`, MUST parse as an object expression where an expression may start: the supertype list of a class and a class body without constructors. Where a declaration may start, `object` followed by a name MUST be an object declaration. The word MUST stay an identifier in any other position.

#### Scenario: Parsing an object expression
- **WHEN** parsing `val l = object : Listener, Base(1) { val seen: Int = 0; override fun onEvent(id: Int): Int = id }` and `val o = object { val x: Int = 1 }`
- **THEN** the first initializer is an object expression with two supertypes, a property and a function, and the second one with no supertype and one property

#### Scenario: The word object as a name
- **WHEN** parsing `fun f(object: Int): Int = object + 1` and then `object Registry { }`
- **THEN** the first parses with `object` as a parameter, and the second as an object declaration
