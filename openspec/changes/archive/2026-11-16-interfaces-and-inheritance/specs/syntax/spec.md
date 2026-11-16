# Spec Delta: syntax

## ADDED Requirements

### Requirement: Interface Declarations
`[visibility] [fun] interface Name [<T, ...>] [: Supertype, ...] [{ members }]` MUST parse as an interface declaration. Its members are functions and properties, each with the modifiers of a class member and with or without a body or a getter; a property MUST take no initializer. `init` blocks, constructors and nested declarations in an interface MUST be `E2001`. The word `interface` MUST start a declaration only where one may start, alone or after `fun`.

#### Scenario: Parsing an interface
- **WHEN** parsing `public fun interface Mapper<T> : Named, Source<T> { fun apply(value: T): T; val name: Int; val twice: Int get() = name * 2; private fun helper(): Int = 1 }`
- **THEN** the AST holds a public `fun interface` `Mapper` with the type parameter `T`, two supertypes, the abstract function `apply`, the abstract property `name`, the property `twice` with a getter and the private function `helper` with a body

#### Scenario: The word interface as a name
- **WHEN** parsing `fun f(interface: Int): Int { val open = interface + 1; return open }`
- **THEN** the body parses, `interface` and `open` being identifiers

### Requirement: Supertype Lists
After a class's name and primary constructor, and after an interface's name and type parameters, `:` MUST start a list of supertypes separated by commas: a type, or a type followed by a parenthesized argument list, which may be empty and takes named arguments as a call does. The list MAY continue on the next lines after a comma.

#### Scenario: Parsing supertypes
- **WHEN** parsing `class ChatViewModel(private val repository: ChatRepository) : ViewModel(), Listener, Source<Int>` and `class ParseException(message: String, val position: Int) : Exception(message)`
- **THEN** the first class has the supertypes `ViewModel` with an empty argument list, `Listener` and `Source<Int>` without one, and the second `Exception` with the argument `message`

### Requirement: Inheritance Modifiers
`open`, `abstract`, `override` and `final` MUST be read as modifiers before `class`, `fun`, `val` and `var` in a class or interface body, before a top-level `class`, and, except `abstract`, before `val` or `var` in a constructor parameter. `protected` MUST be read as a visibility of a member and of a constructor. Modifiers MAY come in any order after annotations; one repeated, and `open` or `abstract` before `interface`, MUST be `E2001`. Each word MUST stay an identifier elsewhere.

#### Scenario: Parsing modifiers
- **WHEN** parsing `abstract class Screen(open val id: Int) { protected abstract fun title(): Int; final override fun toString(): String = "s"; open var depth: Int = 0 }` and `class Home(override val id: Int) : Screen(id) { override fun title(): Int = 1 }`
- **THEN** the AST holds `Screen` as abstract with an open constructor property, a protected abstract function, a final override and an open property, and `Home` with an overriding constructor property and an override

#### Scenario: A repeated modifier
- **WHEN** parsing `open open class A`
- **THEN** the parser reports `E2001`, saying that `open` is written twice

### Requirement: Super Expressions
In the body of a class, an interface or an object expression, `super` followed by `.` and a name, and `super<Type>` followed by `.` and a name, MUST parse as a super expression, which is called, read or assigned like a member access. A binding named `super` MUST NOT be declared there (`E2001`); elsewhere `super` MUST stay an identifier.

#### Scenario: Parsing super
- **WHEN** parsing `class A : B(), I { override fun f(): Int = super.f() + super<I>.g(); override var n: Int get() = super.n; set(value) { super.n = value } }`
- **THEN** the body of `f` adds a call of `f` on `super` and a call of `g` on `super` qualified with `I`, and the accessors read and assign `n` on `super`

### Requirement: Object Expressions
The word `object` followed by `:` and a supertype list, or directly by `{`, MUST parse as an object expression where an expression may start: the supertype list of a class and a class body without constructors. The word MUST stay an identifier in any other position, and `object` followed by a name MUST be `E2001`, naming object declarations as not supported yet.

#### Scenario: Parsing an object expression
- **WHEN** parsing `val l = object : Listener, Base(1) { val seen: Int = 0; override fun onEvent(id: Int): Int = id }` and `val o = object { val x: Int = 1 }`
- **THEN** the first initializer is an object expression with two supertypes, a property and a function, and the second one with no supertype and one property

#### Scenario: The word object as a name
- **WHEN** parsing `fun f(object: Int): Int = object + 1` and then `object Registry { }`
- **THEN** the first parses with `object` as a parameter, and the second reports `E2001`

### Requirement: SAM Constructor Calls
A call of a name with a trailing lambda and no parenthesized arguments, or with one argument, MUST parse as any call does: whether the name is a `fun interface` is decided by the type checker.

#### Scenario: Parsing a SAM constructor
- **WHEN** parsing `val t = Transform { it + 1 }` and `val u = Transform(f)`
- **THEN** both initializers are calls of `Transform`, the first with a trailing lambda and the second with one argument

## MODIFIED Requirements

### Requirement: Class Forms That Are Not Supported Yet Are Rejected
The parser MUST reject with `E2001`, naming the form as not supported yet: a type parameter list on a class or a member function; `out` or `in` on a type parameter of an interface; the modifiers `sealed`, `data`, `enum`, `value`, `inner`, `annotation`, `lateinit`, `inline`, `infix` and `suspend` on a class, an interface or a member; `object` and `companion object` declarations; a property delegate (`by`), also after a supertype; a member with a receiver; a class in a function body; and `this@` with a label.

#### Scenario: Forms of later packets
- **WHEN** parsing `class Box<T>(val value: T)`, `interface Source<out T>`, `data class P(val x: Int)`, `sealed interface Expr`, `class C { companion object { } }`, `object Registry`, `class D { val x by lazy { 1 } }`, `class F(l: Listener) : Listener by l`, `class E { fun Int.twice(): Int = this * 2 }` or `fun f() { class Local }`
- **THEN** the parser reports `E2001` for each, naming type parameters on a class, variance, `data`, `sealed`, `companion object`, object declarations, `by` twice, a member with a receiver and a class in a function body

#### Scenario: Forms that are supported now
- **WHEN** parsing `class Vm : ViewModel()`, `open class A`, `class B : A() { override fun toString(): String = "b" }` and `abstract class S { protected abstract fun f(): Int }`
- **THEN** each parses
