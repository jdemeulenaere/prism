## ADDED Requirements

### Requirement: Data Classes Generate Members From the Primary Constructor
A `data class` MUST be a final class whose primary constructor's properties, in order and whatever their visibility, give it `equals`, `hashCode`, `toString`, `copy` and one `operator fun componentK()` per property, with Kotlin's results. A property declared in the body MUST take no part. `equals`, `hashCode` or `toString` declared in the body, or `final` in a superclass, MUST NOT be generated, each independently.

#### Scenario: The generated members
- **WHEN** `data class Todo(val id: Int, val title: String, val done: Boolean)` is declared and a `main` prints `Todo(1, "a", false)`, its `hashCode()`, `Todo(1, "a", false) == Todo(1, "a", false)`, `Todo(1, "a", false).copy(done = true)` and its `component2()`, with `--check-allocations`
- **THEN** stdout is `Todo(id=1, title=a, done=false)`, `5205`, `true`, `Todo(id=1, title=a, done=true)` and `a`, one per line, as Kotlin 2.1 prints them, and the exit status is 0

#### Scenario: A body property and the members a class declares
- **WHEN** `data class WithBody(val a: Int) { var extra: Int = 5 }`, `data class B(val x: Int) { override fun toString(): String = "custom" }`, `open class Base { final override fun toString(): String = "base" }` and `data class C(val x: Int) : Base()` are declared and a `main` sets `extra` of `WithBody(1)` to 9 and prints it, whether it equals `WithBody(1)`, `B(1)` and `C(1)`
- **THEN** stdout is `WithBody(a=1)`, `true`, `custom` and `base`

#### Scenario: A private property is printed and compared
- **WHEN** `data class A(private val x: Int, val y: Int)` is declared and a `main` prints `A(1, 2)` and `A(1, 2) == A(2, 2)`
- **THEN** stdout is `A(x=1, y=2)` and `false`

### Requirement: A Data Class's Equality, Hash and Text Are Kotlin's
A generated `equals` MUST be true for the same object, false for an object of another class, and otherwise compare each property by its type: numbers, `Char` and `Boolean` by value, `Float` and `Double` as Kotlin's `compare` (NaN equals NaN, `0.0` differs from `-0.0`), strings by content, words and objects by `==`. The hash MUST be `31 * h + hash(p)` from the first property's hash, with Kotlin's hash of each type and 0 for `null`.

#### Scenario: Floating-point properties
- **WHEN** `data class D(val v: Double)` is declared and a `main` prints `D(0.0 / 0.0) == D(0.0 / 0.0)`, `D(0.0) == D(-0.0)`, `D(0.0 / 0.0).hashCode()` and `D(-0.0).hashCode()`
- **THEN** stdout is `true`, `false`, `2146959360` and `-2147483648`, as Kotlin 2.1 prints them

#### Scenario: Every kind of property
- **WHEN** `data class N(val i: Int, val l: Long, val f: Float, val d: Double, val c: Char, val b: Byte, val s: Short, val z: Boolean, val n: String?)` is declared and a `main` prints `N(1, 2L, 1.5f, 2.5, 'x', 3, 4, true, null)` and its hash
- **THEN** stdout is `N(i=1, l=2, f=1.5, d=2.5, c=x, b=3, s=4, z=true, n=null)` and `-52441495`, as Kotlin 2.1 prints them

#### Scenario: An equals that raises inside a data class's equals
- **WHEN** `class Bad { override fun equals(other: Any?): Boolean = 1 / 0 == 0; override fun hashCode(): Int = 0 }` and `data class Holder(val b: Bad)` are declared, and a headless app's click handler compares two `Holder`s holding two `Bad`s
- **THEN** the division error is reported as uncaught in an event handler and the app goes on, as for an error raised in the handler itself, and so for `hashCode()` and `toString()` raising inside a data class's, through its table or its glue, with nothing left allocated

#### Scenario: A data class holding itself
- **WHEN** `data class Node(val v: Int, var next: Node?)` is declared and a `main` sets `n.next = n` and prints `n`, or compares two such nodes with `==`, or hashes a data class holding an enum class entry and itself
- **THEN** the generated member recurses until the stack runs out, which ends the program with `panic: stack overflow` and no location, as an overflow inside glue does (`execution`, "Stack Overflow Is a Runtime Error"), never with the process's own stack overflow

### Requirement: A Data Class Is Copied With copy
`copy` MUST take one parameter per constructor property, named like it and defaulting to the receiver's value, and MUST construct a new object, sharing or copying each property. It MUST have the primary constructor's visibility. It and each `componentK` MUST be callable from another file through the class's ABI entry, with named and default arguments, without reading the class's body.

#### Scenario: Copying with named arguments from another file
- **WHEN** `model/state.prism` declares `public data class SettingsUiState(val displayName: String = "", val notifications: Boolean = true, val weeklyDigest: Boolean = false)` and `app/main.prism` imports it and prints `SettingsUiState().copy(notifications = false, weeklyDigest = true)` and whether it equals the original
- **THEN** stdout is `SettingsUiState(displayName=, notifications=false, weeklyDigest=true)` and `false`

#### Scenario: copy of a private constructor
- **WHEN** `lib/money.prism` declares `public data class Cents private constructor(val n: Int) { companion object { fun of(n: Int): Cents = Cents(n) } }` and a file importing it calls `Cents.of(1).copy(n = 2)`
- **THEN** the type checker emits `E4007` at `copy`, which is private like the constructor

### Requirement: Data Class Declarations Follow Kotlin's Rules
A data class MUST have at least one primary constructor parameter, each `val` or `var` and none `vararg`, and MUST NOT be `open`, `abstract`, `sealed` or `inner` (`E4044`). A body function with the signature of `copy` or of a `componentK` MUST be `E4010`. A data class MAY extend an open class and implement interfaces; the superclass's state takes no part in the generated members.

#### Scenario: Data class rules
- **WHEN** `data class V(vararg val xs: Int)`, `data class P(x: Int)`, `open data class O(val x: Int)`, `data class E()` and `data class C(val a: Int) { fun component1(): Int = 1 }` are checked
- **THEN** the type checker emits `E4044` for the first four and `E4010` for the last

#### Scenario: A superclass's state is not compared
- **WHEN** `open class Base(val tag: Int)`, `data class Derived(val y: Int) : Base(7)` and a `main` printing `Derived(2) == Derived(2)` and `Derived(2)` are run
- **THEN** stdout is `true` and `Derived(y=2)`

### Requirement: A Data Class's Properties Are Objects or Values
A data class's constructor property MUST have a word form (a number, `Char`, `Boolean`, `String`, a class, an interface, an enum class, `Any`, a type parameter that is a word, `Rc<T>`, or the nullable of one) or be a `Copy` struct or enum. Any other type MUST be `E4044`, with help naming what makes it one: the collections for a `List`, shared function values for a function type, `data class` for a struct that is not `Copy`.

#### Scenario: Properties that are not objects yet
- **WHEN** `struct Address { val street: String }` is declared and `data class A(val tags: List<Int>)`, `data class B(val onClick: () -> Unit)` and `data class C(val address: Address)` are checked
- **THEN** the type checker emits `E4044` for each, with help naming `kotlin-collections`, shared function values and `data class Address` respectively

### Requirement: Identity Is Not Tested on a Data Class of Values
`===` and `!==` with an operand whose type is a data class all of whose constructor properties are `val` MUST be `E4002`, with help naming `==`. A data class with a `var` property, a data object, and a data class reached as `Any`, an interface or a type parameter MUST keep `===` as identity.

#### Scenario: Identity of data classes
- **WHEN** `data class P(val x: Int)` and `data class Q(var x: Int)` are declared and `fun a(p: P, r: P): Boolean = p === r`, `fun b(q: Q, s: Q): Boolean = q === s` and `fun c(p: Any, r: Any): Boolean = p === r` are checked
- **THEN** the type checker emits `E4002` in `a`, with help suggesting `p == r`, and accepts `b` and `c`

### Requirement: Generic Data Classes Are Compiled Once
A generic data class MUST be a generic class: one body for every argument, its generated members over words, comparing, hashing and printing its type-parameter properties as words. `copy` MUST keep the receiver's type arguments.

#### Scenario: A pair of anything
- **WHEN** `data class Duo<out A, out B>(val first: A, val second: B)` is declared and a `main` prints `Duo(1, "x")`, its hash, `Duo<Int?, String?>(null, null).hashCode()`, `Duo(1, "x") == Duo(1, "x")` and `Duo(1, "x").copy(second = "y")`, with `--check-allocations`
- **THEN** stdout is `Duo(first=1, second=x)`, `151`, `0`, `true` and `Duo(first=1, second=y)`, as Kotlin 2.1 prints them for the same class

### Requirement: Object Declarations Have One Instance Made on First Access
`object Name [: Supertypes] { members }`, at top level or in a class, MUST declare a final class without constructors and its one instance, made on the first access to `Name`, as a top-level value is initialized on its first read, with its property initializers and `init` blocks in order. An access during its own initialization MUST raise the top-level value's error. An initializer that raises MUST leave it uninitialized.

#### Scenario: Made once, on first access
- **WHEN** `object Counter { var n: Int = 0; init { println("init") } }` and `fun main() { println("before"); Counter.n += 1; Counter.n += 1; println(Counter.n) }` run with `--check-allocations`
- **THEN** stdout is `before`, `init` and `2`, one per line, and the exit status is 0

#### Scenario: An object as a value of its supertypes
- **WHEN** `interface Named { fun name(): String }` and `object Loading : Named { override fun name(): String = "loading" }` are declared and a `main` passes `Loading` to `fun show(n: Named) { println(n.name()) }` and prints `Loading === Loading`
- **THEN** stdout is `loading` and `true`

#### Scenario: An object is not constructed
- **WHEN** with that `Loading`, `fun f(): Loading = Loading()` is checked
- **THEN** the type checker emits `E4047`, saying that an object has no constructor

### Requirement: Data Objects Print Their Name
A `data object` MUST be an object whose `toString()` is its simple name and whose `hashCode()` is the hash of the text of its package, a dot and its qualified name; `equals` MUST be identity.

#### Scenario: A data object's text and hash
- **WHEN** a file of `package probe` declares `sealed interface UiState { data object Loading : UiState }` and a `main` prints `UiState.Loading`, its hash and `UiState.Loading == UiState.Loading`
- **THEN** stdout is `Loading`, `2020252717` and `true`, as Kotlin 2.1 prints them

### Requirement: Companion Objects
`companion object [Name] [: Supertypes] { members }` in a class or an interface MUST declare a nested object named `Companion` unless named, made on its own first access. `C.member` MUST find a companion member when `C` has no nested class, object or entry of that name, and `C` alone in a value position MUST be the companion. Companion members MUST see the class's private members.

#### Scenario: A factory and a constant
- **WHEN** `class Todo private constructor(val id: Int) { companion object { const val MAX: Int = 10; fun create(id: Int): Todo = Todo(minOf(id, MAX)) } }` is declared and a `main` prints `Todo.create(12).id` and `Todo.MAX`
- **THEN** stdout is `10` and `10`

#### Scenario: A companion as a value
- **WHEN** `interface Modifier { fun then(): Int = 0; companion object : Modifier }` and `fun pad(modifier: Modifier = Modifier): Int = modifier.then()` are declared and a `main` prints `pad()`
- **THEN** stdout is `0`

### Requirement: The Study Programs' Data Classes Are Expressible
The data classes of the study programs (`Message`, `Post`, `SettingsUiState`, the leaves of `FeedUiState` and `Expr`) MUST be writable as their Kotlin text, with their `copy` and `==` uses, differing only in what other packets bring (collections, delegation, coroutines, exceptions), and MUST run under `--check-allocations`.

#### Scenario: The settings form's state holder
- **WHEN** a file declares `data class SettingsUiState` with the five properties, defaults and computed properties of `settings.kt` (with `isValid` not using `Regex`) and `class SettingsViewModel` with `val uiState: MutableState<SettingsUiState>`, `private val saved: MutableState<SettingsUiState>`, `val canSave: Boolean get() = uiState.value.isValid && uiState.value != saved.value` and `onDisplayNameChange`, `onNotificationsChange`, `save` and `reset` written with `copy`, and a `main` changes the name, saves, switches notifications off and prints `canSave` after each step
- **THEN** stdout is `true`, `false` and `true`, one per line, and the exit status is 0

## MODIFIED Requirements

### Requirement: Equality of Class Values Calls equals
`==` and `!=` on two values of class types related by subtyping, or of their nullables, MUST give what `equals` of the left object gives for the right one, `null` being equal only to `null`; unless a class overrides it, that is identity. `===` and `!==` MUST compare the references whatever `equals` says, and MUST be accepted on class and interface values and on values of type `Any`, except a data class of values ("Identity Is Not Tested on a Data Class of Values"); on any other operands they MUST be rejected with `E4002`, with help naming `==`.

#### Scenario: Equal contents are not the same object
- **WHEN** `class Point(val x: Int)` is declared and `fun main() { val a = Point(1); val b = Point(1); val c = a; val n: Point? = null; println(a == b); println(a == c); println(a === c); println(a !== b); println(n == null); println(n == a) }` runs with `--check-allocations`
- **THEN** stdout is `false`, `true`, `true`, `true`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: Identity on numbers rejected
- **WHEN** `fun f(a: Int, b: Int): Boolean = a === b` is checked
- **THEN** the type checker emits `E4002` with Kotlin's headline, `identity equality '===' for arguments of types 'Int' and 'Int' is prohibited`, and help suggesting `a == b`

#### Scenario: An override decides equality and leaves identity alone
- **WHEN** `open class Money(val cents: Int) { override fun equals(other: Any?): Boolean = other is Money && other.cents == cents; override fun hashCode(): Int = cents }` and `class Price(cents: Int) : Money(cents)` are declared and `fun main() { val a: Money = Price(5); val b = Money(5); val n: Money? = null; println(a == b); println(a != b); println(a === b); println(n == a); println(a == n) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `false`, `false` and `false`, one per line, and the exit status is 0

#### Scenario: Unrelated classes are not compared
- **WHEN** `class A` and `class B` are declared and `fun f(a: A, b: B): Boolean = a == b` is checked
- **THEN** the type checker emits `E4002`, since neither class is a supertype of the other
