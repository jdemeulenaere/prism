# Spec Delta: syntax

## ADDED Requirements

### Requirement: Class Declarations
A class declaration MUST be: optional annotations, an optional visibility, the word `class`, a name, an optional primary constructor, and an optional body in braces. The primary constructor MUST be a parameter list in parentheses, optionally preceded by a visibility and the word `constructor`. A class declaration MUST be accepted wherever a top-level declaration is, and in a class body.

#### Scenario: Class headers parse
- **WHEN** parsing `class Empty`, `class Counter { var count: Int = 0 }`, `public class Todo(val id: Int, var title: String, initialDone: Boolean = false,)`, `internal class Token private constructor(private val text: String)` and `@Stable class Model()`
- **THEN** each parses as a class with its visibility, name, constructor visibility, constructor parameters (each plain, `val` or `var`, with its own visibility and default) and members

### Requirement: Constructor Parameters
A constructor parameter MUST be a function parameter (a name, `:`, a type and an optional default), optionally preceded by a visibility and `val` or `var`, which make it a property. A trailing comma MUST be accepted. `val` and `var` MUST stay rejected before the parameters of functions.

#### Scenario: Constructor parameters parse
- **WHEN** parsing `class Todo(private val id: Int, var title: String = "", count: Int,)`
- **THEN** the constructor has three parameters: a private `val` property, a `var` property with a default, and a plain parameter


#### Scenario: A property modifier on a function parameter is still rejected
- **WHEN** parsing `fun f(val x: Int) { }`
- **THEN** the parser reports `E2001`

### Requirement: Properties Cannot Store Borrowed References
A property of a class, declared in its body or as a `val` or `var` constructor parameter, MUST NOT have a type that stores a borrowed reference (`&T` or `&mut T`), including one nested in `?` or a type argument, as a struct field must not: an object lives as long as its last reference, longer than anything a borrow refers to. The parser MUST reject it with `E2001`. A plain constructor parameter MAY be a reference, since it lives for the construction only, and a borrow inside a function type MUST be accepted, because it exists only for the duration of a call.

#### Scenario: A property declaring a borrowed reference is rejected
- **WHEN** parsing `class Holder(val text: &String)`, `class Holder(private var items: &mut List<Int>)`, `class Callback(val onClick: &() -> Unit)`, `class Holder(var text: (&String)?)` and `class Holder { var text: &String? = null }`
- **THEN** the parser reports `E2001` for each, saying that properties cannot have borrowed reference types

#### Scenario: A plain parameter may be a reference
- **WHEN** `class Label(text: &String, val measure: escaping (&String) -> Int) { val size: Int = measure(text) }` is declared and `fun main() { val text = "hello" + "!"; val label = Label(text, { it.length }); println(label.size); println(label.measure(text)) }` runs with `--check-allocations`
- **THEN** stdout is `6` and `6`, one per line, and the exit status is 0

### Requirement: Class Members
A class body MUST hold members separated by newlines or `;`, each optionally preceded by annotations and a visibility: a property; an initializer block (`init` and a block); a function, written as a top-level function without a receiver; a secondary constructor (`constructor`, a parameter list, an optional `:` with `this` and an argument list, and an optional block); or a class.

#### Scenario: Members parse
- **WHEN** parsing a class body holding, each on its own line, `private val items: List<Int> = listOf()`, `init { total = 1 }`, `fun add(n: Int) { total += n }`, `@Composable fun Show() { }`, `operator fun plus(other: Vec): Vec = this`, `constructor(n: Int) : this(n, n) { }` and `class Inner(val x: Int)`
- **THEN** it parses as a property, an initializer block, three functions, a secondary constructor delegating with two arguments, and a nested class


#### Scenario: Members on one line need a separator
- **WHEN** parsing `class P { val x: Int = 1 val y: Int = 2 }`
- **THEN** the parser reports `E2001`, while `class P { val x: Int = 1; val y: Int = 2 }` parses

### Requirement: Member Properties and Their Accessors
A member property MUST be `val` or `var`, a name, an optional `:` and type, an optional `=` and initializer, then optional accessors: `get()` with an expression or block body and, for a `var`, `set(` a parameter name `)` with a body, or `set` alone after a visibility, in either order. An accessor MAY follow the property's type on the same line, and MUST start on a following line after an initializer.

#### Scenario: Accessors parse
- **WHEN** parsing a class body holding, each on its own line, `var filter: Int = 0`, `private set`, `val left: Int get() = total - done`, `var name: String = ""`, `get() = field` and `set(value) { field = value }`
- **THEN** it parses as three properties: the first with a private default setter, the second with a getter on its line, the third with a getter and a setter after its initializer


### Requirement: The Words of a Class Stay Identifiers
`class` MUST be a declaration word only where a declaration may start; `init` and `constructor` only where a member of a class may start, or, for `constructor`, before a primary constructor's parameter list; and `field` MUST be an ordinary name outside the accessors of a property. Everywhere else each MUST be an identifier, so that no program without classes changes its meaning.

#### Scenario: The words as names
- **WHEN** parsing `fun init(field: Int): Int = field`, `fun f() { val constructor = 1; val init = constructor }` and `struct S { val field: Int, val init: Int }`
- **THEN** each parses, with `init`, `field` and `constructor` as function, parameter, variable and field names

#### Scenario: class is not a name where a declaration starts
- **WHEN** parsing `class` followed by `= 1` at top level
- **THEN** the parser reports `E2001`, saying that a class needs a name

### Requirement: Identity Operators
`===` and `!==` MUST be binary operators with the precedence and associativity of `==`, each lexed as one token.

#### Scenario: Identity operators parse
- **WHEN** parsing `a === b && c !== d`
- **THEN** it parses as `(a === b) && (c !== d)`

### Requirement: Class Forms That Are Not Supported Yet Are Rejected
The parser MUST reject with `E2001`, naming the form as not supported yet: a type parameter list on a class or a member function; a supertype list; the modifiers `open`, `abstract`, `sealed`, `data`, `enum`, `value`, `inner`, `annotation`, `override`, `protected`, `lateinit`, `inline`, `infix` and `suspend` on a class or member; `object` and `companion object`; a property delegate (`by`); a member with a receiver; a class in a function body; and `this@` with a label.

#### Scenario: Forms of later packets
- **WHEN** parsing `class Box<T>(val value: T)`, `class Vm : ViewModel()`, `data class P(val x: Int)`, `open class A`, `class B { override fun f() { } }`, `class C { companion object { } }`, `class D { val x by lazy { 1 } }`, `class E { fun Int.twice(): Int = this * 2 }` or `fun f() { class Local }`
- **THEN** the parser reports `E2001` for each, naming type parameters on a class, supertypes, `data`, `open`, `override`, `companion object`, `by`, a member with a receiver and a class in a function body
