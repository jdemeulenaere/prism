# Classes Specification

## Purpose
Classes are Kotlin's: a declaration with constructors, properties, initializer blocks and member functions, whose instances are objects that every holder shares. This spec defines what a class declares, how an object is constructed and initialized, what a class value is and how it is shared, compared and printed, and what a class does not have yet. How the ownership rules treat class values during the migration to automatic sharing is in `ownership` and `references`.

## Requirements

### Requirement: A Class Declares a Type and Its Constructor
A `class` declaration MUST declare a type named like the class and, from its primary constructor, a function of that name that constructs an instance. Constructor parameters MUST take default values, named arguments and trailing lambdas as function parameters do, and a class without a parameter list MUST have a constructor without parameters.

#### Scenario: Constructing an object and reading its properties
- **WHEN** `class Todo(val id: Int, var title: String, initialDone: Boolean = false) { var done: Boolean = initialDone }` is declared and `fun main() { val t = Todo(1, "write"); val u = Todo(id = 2, title = "read", initialDone = true); println(t.id); println(t.done); println(u.title); println(u.done) }` runs with `--check-allocations`
- **THEN** stdout is `1`, `false`, `read` and `true`, one per line, and the exit status is 0

#### Scenario: A class without a parameter list
- **WHEN** `class Counter { var count: Int = 0 }` is declared and `fun main() { val c = Counter(); c.count += 1; println(c.count) }` runs with `--check-allocations`
- **THEN** stdout is `1`, and the exit status is 0

#### Scenario: A function named like a class of its file
- **WHEN** `class Node(val id: Int)` and `fun Node(a: Int, b: Int): Node = Node(a + b)` are declared in one file and checked
- **THEN** the type checker emits `E4010` for the function: the class's constructors are its name's overload set (secondary constructors add to it), and a function of that name would share the constructor's symbol

### Requirement: Constructor Parameters Declare Properties
A constructor parameter written with `val` or `var` MUST also declare a property of that name and type, initialized from the argument. A plain parameter MUST be in scope only in property initializers and `init` blocks. There the name of a `val` or `var` parameter MUST denote its property.

#### Scenario: A plain parameter is not a property
- **WHEN** `class Todo(val id: Int, initialDone: Boolean) { var done: Boolean = initialDone }` is declared and `fun f(t: Todo): Boolean = t.initialDone` is checked
- **THEN** the type checker emits `E4006` for `initialDone`

#### Scenario: A parameter's name reads its property
- **WHEN** `class Label(val text: String) { val size: Int = text.length }` is declared and `fun main() { val l = Label("hello"); println(l.size); println(l.text.length) }` runs with `--check-allocations`
- **THEN** stdout is `5` and `5`, one per line, and the exit status is 0: the argument has one owner, the object, and `text` in the initializer reads the property

### Requirement: A Class Value Is a Reference to a Shared Object
A value of class type MUST be a reference to an object. Initializing a binding from it, assigning it, passing it, returning it, storing it in a property or an element and capturing it MUST make another reference to the same object, with no syntax, and MUST leave the value usable where it was. A `var` property MUST be assignable through any reference to its object, a `val` binding or parameter included, and every reference MUST observe the assignment.

#### Scenario: Two bindings of one object
- **WHEN** `class Counter { var count: Int = 0 }` and `fun bump(c: Counter) { c.count += 1 }` are declared and `fun main() { val a = Counter(); val b = a; bump(a); bump(b); b.count += 10; println(a.count); println(b.count) }` runs with `--check-allocations`
- **THEN** stdout is `12` and `12`, one per line, and the exit status is 0

#### Scenario: An object stored in two holders
- **WHEN** `class Todo(val id: Int) { var done: Boolean = false }` and `class Holder(val first: Todo, var current: Todo)` are declared and `fun main() { val t = Todo(1); val h = Holder(t, t); h.current.done = true; println(h.first.done); h.current = Todo(2); println(h.first.id); println(h.current.id) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `1` and `2`, one per line, and the exit status is 0

#### Scenario: A value used after it was passed, returned and stored
- **WHEN** `class Todo(val id: Int)`, `fun keep(t: Todo): Todo = t` and `fun main() { val t = Todo(7); val list = listOf(t, keep(t)); val again = keep(t); println(t.id + again.id + list[0].id + list[1].id) }` run with `--check-allocations`
- **THEN** stdout is `28`, and the exit status is 0: no use of `t` is rejected as a use after a move

### Requirement: Member Functions Are Called on Their Object
A function declared in a class body MUST be a member of the class, called as `value.name(...)` on a class value. In its body `this` MUST be the object it was called on, a class value like any other, and a bare name MUST resolve to a parameter or local first and then to a member of the class. A member function MAY be composable and MAY be an `operator` function, which operator syntax calls as it calls an operator extension.

#### Scenario: Members reading and writing their object
- **WHEN** `class Counter(val step: Int) { var count: Int = 0; fun inc() { count += step }; fun twice(): Counter { inc(); this.inc(); return this } }` is declared and `fun main() { val c = Counter(2); println(c.twice().count); println(c.twice() == c) }` runs with `--check-allocations`
- **THEN** stdout is `4` and `true`, one per line, and the exit status is 0

#### Scenario: A member passes and captures this
- **WHEN** `class Model { var n: Int = 0; fun later(): () -> Unit = { n += 1 }; fun self(): Model = this }` is declared and `fun main() { val m = Model(); val f = m.later(); f(); f(); println(m.self().n) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0: the closure holds a reference to the object

#### Scenario: An operator member
- **WHEN** `class Vec(val x: Int) { operator fun plus(other: Vec): Vec = Vec(x + other.x) }` is declared and `fun main() { println((Vec(1) + Vec(2)).x) }` runs with `--check-allocations`
- **THEN** stdout is `3`, and the exit status is 0

### Requirement: Properties Are Stored or Computed
A property MUST have a backing field when it is a constructor property, when an accessor is default (without `by`), or when a written accessor uses `field`. A delegated property (`by`) MUST have no backing field of its own, storing its delegate in a hidden stored property in declaration order instead. Any other property MUST be computed, taking no room in the object. In a written accessor, `field` MUST name the backing field.

#### Scenario: A getter that reads other properties
- **WHEN** `class Todos { var done: Int = 0; var total: Int = 0; val left: Int get() = total - done; val isEmpty: Boolean get() { return total == 0 } }` is declared and `fun main() { val t = Todos(); println(t.isEmpty); t.total = 3; t.done = 1; println(t.left) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `2`, one per line, and the exit status is 0

### Requirement: Property Reads and Writes Call Written Accessors
A read of a property MUST call its getter when one is written or synthesized for `by`, and read the backing field otherwise; an assignment to a `var` MUST call its setter when one is written or synthesized for `by`, and write the backing field otherwise. A compound assignment MUST read then write, with the object evaluated once.

#### Scenario: A computed property and a setter with a backing field
- **WHEN** a class `Temperature` declares `var celsius: Int = 0` followed on the next line by `set(value) { field = if (value < -273) -273 else value }`, and `val fahrenheit: Int get() = celsius * 9 / 5 + 32`, and `fun main() { val t = Temperature(); t.celsius = 100; println(t.fahrenheit); t.celsius = -500; println(t.celsius); t.celsius += 273; println(t.celsius) }` runs with `--check-allocations`
- **THEN** stdout is `212`, `-273` and `0`, one per line, and the exit status is 0

### Requirement: A Setter's Visibility Limits Assignment
A visibility written before `set` MUST be the visibility of assignments to the property, which MUST NOT be wider than the property's. An assignment where the setter is not visible MUST be rejected with `E4003`, with a note naming the setter's visibility; reads MUST stay allowed wherever the property is visible.

#### Scenario: A private setter
- **WHEN** a class `Model` declares `var filter: Int = 0` followed on the next line by `private set`, and `fun select(value: Int) { filter = value }`, and `fun main() { val m = Model(); m.select(2); println(m.filter) }` and `fun bad(m: Model) { m.filter = 3 }` are checked
- **THEN** the type checker emits `E4003` at `m.filter = 3`, with a note that the setter of `filter` is private, and nothing for `main`

### Requirement: Property and Member Declarations Are Checked
The type checker MUST reject with `E4044`, at the declaration: an initializer on a property without a backing field; a setter on a `val`; and a setter more visible than its property. Two members of one name MUST be `E4010`, unless overloading tells them apart. A member function named `toString`, `hashCode` or `equals` with the parameters of that member of `Any` is an override like any other (`inheritance`, "Overriding Is Marked").

#### Scenario: An initializer without a backing field
- **WHEN** a class `A` declaring `val size: Int = 0` followed on the next line by `get() = 1`, and `class B { val size: Int get() = 1 }`, are checked
- **THEN** the type checker accepts `B` and emits `E4044` for `size` in `A`, saying that the initializer is not allowed because the property has no backing field

#### Scenario: A member that hides a member of Any
- **WHEN** `class Todo(val id: Int) { fun toString(): String = "todo" }` and `class Done(val id: Int) { override fun toString(): String = "done" }` are checked
- **THEN** the type checker emits `E4046` at `toString` in `Todo`, saying that it hides a member of `Any`, with help suggesting `override fun toString`, and accepts `Done`

#### Scenario: Two properties of one name
- **WHEN** `class Todo(val id: Int) { val id: Int = 2 }` is checked
- **THEN** the type checker emits `E4010` for the second `id`

### Requirement: Members of One Name
Two properties of one name, two member functions of one name and equal parameter types, and a member function beside a property of its name that has a written accessor MUST be `E4010`. Member functions of one name and different parameter types are overloads ("Member Functions Overload on Their Parameter Types"). A member function and a stored property of one name coexist, and a call names the function.

#### Scenario: Two properties of one name
- **WHEN** `class Todo(val id: Int) { val id: Int = 2 }` is checked
- **THEN** the type checker emits `E4010` for the second `id`

### Requirement: Construction Follows Kotlin's Order
Constructing an object MUST, in this order: evaluate the arguments and omitted defaults; make the object; initialize constructor properties in parameter order; run property initializers, delegate expressions and `init` blocks in the order written in the class body; then return the object. `this` MUST be usable in every initializer, delegate expression and `init` block: they MAY call members, pass `this` and capture it.

#### Scenario: Initializers and init blocks run as written
- **WHEN** `class Trace(val name: String) { val a: Int = step("a"); init { println("init 1 " + name) }; val b: Int = step("b"); init { println("init 2") }; fun step(s: String): Int { println(s); return 1 } }` is declared and `fun main() { val t = Trace("x"); println(t.a + t.b) }` runs with `--check-allocations`
- **THEN** stdout is `a`, `init 1 x`, `b`, `init 2` and `2`, one per line, and the exit status is 0

#### Scenario: An object registers itself while it is constructed
- **WHEN** `class Registry { var last: Node? = null }`, `class Node(val id: Int, registry: Registry) { init { registry.last = this } }` are declared and `fun main() { val r = Registry(); val n = Node(4, r); println(r.last == n); println(r.last?.id ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `4`, one per line, and the exit status is 0

#### Scenario: Delegate expressions run in declaration order
- **WHEN** `class Order { init { println("init1") }; val a by make("a"); init { println("init2") }; val b by make("b") }` runs
- **THEN** `init1`, `make a`, `init2` and `make b` run in that exact order, matching Kotlin

### Requirement: Every Stored Property Is Initialized by Construction
A stored property without an initializer MUST be assigned in an `init` block, or in the body of every constructor that does not delegate, on every path through construction, else `E4042` at the property. A `val` property MUST be assigned at most once, during its class's construction, and never in a delegating constructor's body, where every property is initialized: any other assignment is `E4003`. Deciding this MUST take one pass over the class body and one over each constructor body.

#### Scenario: A property assigned in an init block
- **WHEN** `class Label(text: String) { val length: Int; val shout: Boolean; init { length = text.length; if (length > 3) { shout = true } else { shout = false } } }` is declared and `fun main() { val l = Label("hello"); println(l.length); println(l.shout) }` runs with `--check-allocations`
- **THEN** stdout is `5` and `true`, one per line, and the exit status is 0

#### Scenario: A property that a path leaves uninitialized
- **WHEN** `class Label(text: String) { val shout: Boolean; init { if (text.length > 3) { shout = true } } }` is checked
- **THEN** the type checker emits `E4042` at `shout`, saying that the property is not initialized on every path, with the `if` whose branches disagree as a related location

#### Scenario: A val assigned twice
- **WHEN** `class Once { val n: Int = 1; init { n = 2 } }` and `class Later(val n: Int) { fun reset() { n = 0 } }` are checked
- **THEN** the type checker emits `E4003` at each assignment

#### Scenario: Properties assigned by constructor bodies
- **WHEN** `class Q { val a: Int; var b: String; constructor(a: Int) { this.a = a; b = "one" }; constructor(s: String) : this(s.length) { b = s; println(a.toString() + b) } }` is declared and `fun main() { println(Q("ab").b) }` runs with `--check-allocations`, and `class D { val w: Int; constructor(a: Int) { w = a }; constructor(s: String) { } }` and `class F(val w: Int) { constructor(a: Int, b: Int) : this(a) { w = b } }` are checked
- **THEN** the program prints `2ab` and `ab`, one per line, with exit status 0; the type checker emits `E4042` at `w` in `D`, which the constructor of `String` leaves uninitialized, and `E4003` at `w = b` in `F`

#### Scenario: A constructor body that raises between two writes
- **WHEN** `class Child(val k: Int)`, `fun compute(d: Int): Int = 10 / d` and `class Holder { val c: Child; val n: Int; val t: Child; constructor(d: Int) { c = Child(d); n = compute(d); t = Child(d) } }` are declared and a `main` makes and drops `Holder(1)` a thousand times, then makes `Holder(0)`, with `--check-allocations`
- **THEN** stderr holds only `ArithmeticException: / by zero` with its location, and the exit status is 101: the first `Child` was freed with the object and nothing else was released

### Requirement: A Direct Read Before Initialization Is Rejected
A read of a property by its name or through `this`, in an initializer, an `init` block or the body of a constructor that does not delegate, on a path where the property is not yet initialized, MUST be rejected with `E4042` at the read, with a related location at the property.

#### Scenario: A property read before its initializer
- **WHEN** `class Sizes { val double: Int = base * 2; val base: Int = 4 }` is checked
- **THEN** the type checker emits `E4042` at `base` in the initializer of `double`, with a related location at the declaration of `base`

#### Scenario: A property read before a constructor assigns it
- **WHEN** `class E { val w: Int; constructor(a: Int) { println(w); w = a } }` is checked
- **THEN** the type checker emits `E4042` at the read of `w`

### Requirement: A Property Read Before Its Initialization
A read of an uninitialized stored property reached through a member call, lambda or other reference MUST give zero for a number or `Char`, `false` for `Boolean`, `null` for a nullable and the null word for a type parameter. For any other type, and for a delegated property whose hidden delegate is not yet initialized, it MUST raise `UninitializedPropertyAccessException: '<name>' of <class> was read before it was initialized`, located at the read, with status 101.

#### Scenario: A number and a nullable read early
- **WHEN** `class Early(other: Early?) { val seen: Int = peek(); val gap: Boolean = peekNext() == null; val n: Int = 5; val next: Early? = other; fun peek(): Int = n; fun peekNext(): Early? = next }` is declared and `fun main() { val first = Early(null); val e = Early(first); println(e.seen); println(e.gap); println(e.n); println(e.next == first) }` runs with `--check-allocations`
- **THEN** stdout is `0`, `true`, `5` and `true`, one per line, and the exit status is 0: `n` and `next` read as zero and `null` before their initializers ran

#### Scenario: A string read early
- **WHEN** `class Greeting { val length: Int = size(); val text: String = "hello"; fun size(): Int = text.length }` is declared and `fun main() { val g = Greeting(); println(g.length) }` runs
- **THEN** stderr is `UninitializedPropertyAccessException: 'text' of main::Greeting was read before it was initialized` located at `text.length` in `size`, and the exit status is 101

#### Scenario: An object read early
- **WHEN** `class Owner { val first: Int = pet().id; val pet: Pet = Pet(3); fun pet(): Pet = pet }` and `class Pet(val id: Int)` are declared and `fun main() { println(Owner().first) }` runs
- **THEN** stderr is `UninitializedPropertyAccessException: 'pet' of main::Owner was read before it was initialized`, located in `pet()`, and the exit status is 101

#### Scenario: A property of a type parameter read early
- **WHEN** `class Early<T>(v: T) { val wasNull: Boolean = peek() == null; val value: T = v; fun peek(): T = value }` and `class Late<T>(v: T) { val first: T = peek(); val value: T = v; fun peek(): T = value }` are declared and `fun main() { println(Early(5).wasNull); println(Early(5).value); val n: Int = Late(5).first; println(n) }` runs
- **THEN** stdout is `true` and `5`, one per line, stderr is `NullPointerException: null cannot be cast to non-null type Int`, located at `Late(5).first`, and the exit status is 101: the null word met a type that is not nullable

#### Scenario: A delegated property read early
- **WHEN** `class Early { val first: Int = readLate(); val late: Int by lazy { 5 }; fun readLate(): Int = late }` runs
- **THEN** stderr is `UninitializedPropertyAccessException: 'late' of main::Early was read before it was initialized`, and the exit status is 101

### Requirement: Members Are Visible Where Their Modifier Allows
A member and a constructor MUST take the visibility modifiers of declarations. An unmarked member MUST be visible wherever its class is. A `private` member MUST be visible only in the body of its class, the classes nested in it and the lambdas written there. A use of a member or constructor where it is not visible MUST be rejected with `E4007`, naming the member and its visibility, and a member that is not visible MUST NOT take part in resolving a name.

#### Scenario: A private property and a private function
- **WHEN** `class Account(private val id: Int) { private fun check(): Boolean = id > 0; fun valid(): Boolean = check() }`, `fun peek(a: Account): Int = a.id` and `fun run(a: Account): Boolean = a.check()` are declared in one file
- **THEN** the type checker emits `E4007` at `a.id` and at `a.check()`, and accepts `valid`

#### Scenario: A private constructor
- **WHEN** `class Token private constructor(val length: Int) { fun again(): Token = Token(length) }` is declared and `fun b(): Token = Token(1)` is checked
- **THEN** the type checker emits `E4007` at `Token(1)` and accepts the call in `again`

#### Scenario: A hidden member does not shadow an extension
- **WHEN** `class Account(private val id: Int)` and, in the same file, `fun Account.id(): Int = 42` and `fun main() { println(Account(7).id()) }` run with `--check-allocations`
- **THEN** stdout is `42`: the private property is not visible outside the class body, so the call is the extension

### Requirement: An Extension Sees No Private Member
An extension on a class, and a lambda with the class as its receiver, written outside the body of the class, MUST NOT see its private members, through `this` or through a bare name, nor assign through a setter hidden there. A bare name that only a hidden member of a receiver's class has MUST be reported as hidden (`E4007`), not as unknown.

#### Scenario: An extension does not see private members
- **WHEN** a class `Account(private val id: Int)` declaring `var balance: Int = 0` with `private set` and `private fun check(): Boolean = id > 0` is followed, in the same file, by `fun Account.peek(): Int = this.id`, `fun Account.run(): Boolean = this.check()`, `fun Account.fill() { this.balance = 5 }` and `val Account.shown: Int get() = this.id`
- **THEN** the type checker emits `E4007` at each use of `id` and of `check`, and `E4003` at the assignment: an extension is written outside the body of the class, and the same holds when the names are written without `this`

### Requirement: A Member Without a Written Type Is Used in Its File Only
A member's type MUST be taken as written when its declaration gives it: a written property or return type, `Unit` for a function with a block body, or the type of a literal initializer. Any other member MUST be inferred from its initializer or body, MUST be usable in its own file, and MUST be rejected with `E4043` where another file uses it, naming the member and the file that can use it.

#### Scenario: An inferred property read in its file and from another
- **WHEN** `app/model.prism` declares `public class Model { val items = listOf(1, 2); var count = 0; fun total() = items.size + count }` and `public fun size(m: Model): Int = m.items.size`, and `app/main.prism`, importing it, declares `fun main() { val m = Model(); println(size(m)); println(m.count); println(m.items.size); println(m.total()) }`
- **THEN** `prism check` accepts `app/model.prism` and `m.count`, whose type is its literal's, and emits `E4043` in `app/main.prism` at `m.items` and at `m.total()`, each naming the member and `app/model` as the only file that can use it

### Requirement: The Error for an Unwritten Type Quotes the Line to Write
The help of `E4043` MUST quote the first line of the member's declaration with its inferred type written in, where Kotlin writes it: what to write, and where. The type MUST come from a check of the declaring file made when the error is reported, so that no ABI holds it and a program without the error pays nothing.

#### Scenario: The help of an inferred property and of an inferred function
- **WHEN** `app/model.prism` declares `public class Model` with `val items = listOf(1, 2)`, `var count = 0` and `fun total() = items.size + count`, and `app/main.prism`, importing it, reads `m.items` and calls `m.total()`
- **THEN** the two errors carry the help `write its type where 'app/model' declares it:` followed by `'val items: List<Int> = listOf(1, 2)'` for the one and `'fun total(): Int = items.size + count'` for the other

### Requirement: Nested Classes
A class declared in the body of a class MUST be a type of its own, named `Outer.Inner` outside the outer class's body and `Inner` inside it, with no reference to an instance of the outer class. Its members MUST see the private members of the outer class on an instance they hold.

#### Scenario: A nested class constructed inside and outside
- **WHEN** `class Tree(private val seed: Int) { class Node(val value: Int) { fun plus(t: Tree): Int = value + t.seed }; fun root(): Node = Node(seed) }` is declared and `fun main() { val t = Tree(2); val n: Tree.Node = Tree.Node(5); println(t.root().value + n.plus(t)) }` runs with `--check-allocations`
- **THEN** stdout is `9`, and the exit status is 0

### Requirement: Equality of Class Values Calls equals
`==` and `!=` on values of class types related by subtyping, or their nullables, MUST give what the left object's `equals` gives for the right one, `null` equal only to `null`; by default, identity. `===` and `!==` MUST compare references whatever `equals` says, on class, interface and `Any` values but a data class of values ("Identity Is Not Tested on a Data Class of Values"); other operands MUST be `E4002`, with help naming `==`.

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

### Requirement: A Class Value Is an Any
A value of class type MUST be assignable to `Any`, and its nullable to `Any?`, without allocating and as the same reference. `is`, `!is`, `as` and `as?` MUST accept a class type as their target and test whether the operand is an object of that class or of a subclass of it.

#### Scenario: Through Any and back
- **WHEN** `class Todo(val id: Int)` and `class Other` are declared and `fun main() { val t = Todo(3); val a: Any = t; println(a is Todo); println(a is Other); println((a as Todo).id); println((a as? Other) == null); println(a == t); println((a as Todo) === t) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `3`, `true`, `true` and `true`, one per line, and the exit status is 0

#### Scenario: A failed cast to a class
- **WHEN** `class Todo(val id: Int)` and `class Other` are declared and `fun main() { val a: Any = Other(); println((a as Todo).id) }` runs
- **THEN** stderr is `ClassCastException: main::Other cannot be cast to main::Todo` with its location, and the exit status is 101

#### Scenario: An object of a subclass passes
- **WHEN** `open class Shape`, `class Circle(val r: Int) : Shape()` and `class Square : Shape()` are declared and `fun main() { val a: Any = Circle(2); println(a is Shape); println(a is Circle); println(a is Square); println((a as Shape) === a) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false` and `true`, one per line, and the exit status is 0

### Requirement: Class Values Have Default Text and Hash
A class value MUST have the members `toString()`, whose default is the class's qualified name, `@` and the object's hash in hexadecimal, and `hashCode()`, whose default is the same for one object throughout its life. A bare call of either where an object is an implicit receiver MUST be a call on that object, as a bare call of any member is. `print`, `println` and string templates MUST accept a class value.

#### Scenario: The default text and hash
- **WHEN** `class Todo(val id: Int)` is declared and `fun main() { val t = Todo(1); val u = t; val s = t.toString(); println(s.length > 11); println(t.hashCode() == u.hashCode()); println("$t" == s) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true` and `true`, one per line, and the text starts with `main::Todo@`

### Requirement: Class Values Are Held by Structs, Lists, Shares and States
A class type MUST be usable wherever a type is: as a struct field, an enum payload, a list element, the contents of an `Rc` or a `Heap`, a type argument of a generic function or type, and a state's value. A value read out of any of them where a value is expected MUST be another reference to the same object.

#### Scenario: Objects in a list and a state
- **WHEN** `class Todo(val id: Int) { var done: Boolean = false }` is declared and `fun main() { val a = Todo(1); val todos = listOf(a, Todo(2)); val first = todos[0]; first.done = true; val state = mutableStateOf(a); val seen = state.value; println(a.done); println(seen == a); println(todos.size) }` runs with `--check-allocations`, importing the compose runtime
- **THEN** stdout is `true`, `true` and `2`, one per line, and the exit status is 0

#### Scenario: A struct that holds an object
- **WHEN** `class Model { var n: Int = 0 }` and `struct Row { val model: Model, val index: Int }` are declared and `fun main() { val m = Model(); val r = Row(m, 1); r.model.n = 5; println(m.n) }` runs with `--check-allocations`
- **THEN** stdout is `5`, and the exit status is 0

#### Scenario: A struct holding an object is not Copy
- **WHEN** `class Model { var n: Int = 0 }` and `struct Pair : Copy { val model: Model }` are checked
- **THEN** the type checker emits `E4016` for the field `model`: a class value is not `Copy`

### Requirement: Properties of Single-Owner Types Are Lent
Until collections are objects, a property whose type is a `List`, a struct or enum that is not `Copy`, or a function type MUST behave as a field of a struct held in an `Rc` does: readable in place, lent for its statement or loop, called in place. Taking its value where a value is expected MUST be `E4017`, with help naming `.clone()` where the type is `Clone`. A `String` or `String?` property MUST be shared out instead, as any string place (`ownership`, "Consuming a String Takes a Share").

#### Scenario: Reading, cloning and changing a string and a list property
- **WHEN** `class Model(var name: String) { var items: List<Int> = listOf(1) }` is declared and `fun main() { val m = Model("ada"); println(m.name.length); val copy = m.name.clone(); m.name = "grace"; m.items.add(2); println("$copy ${m.name} ${m.items.size}") }` runs with `--check-allocations`
- **THEN** stdout is `3` and `ada grace 2`, one per line, and the exit status is 0

#### Scenario: Taking a string out of an object
- **WHEN** `class Model(var name: String)` is declared and `fun a(m: Model): String = m.name` and `fun b(m: Model) { val n = m.name }` are checked
- **THEN** the file passes `prism check`: `m.name` is shared out in `a` and in `b`, and `m` keeps its property

### Requirement: Mutable Properties of Single-Owner Types Keep the Field Guard
A `mut fun` of a `List` MUST be callable on a `var` property and MUST be `E4003` on a `val` one. A `var` property of a single-owner type that is assigned or changed while a borrow of it is live MUST raise the runtime error `field accessed while borrowed`.

#### Scenario: A list property changed while it is iterated
- **WHEN** `class Model { var items: List<Int> = listOf(1, 2) }` is declared and `fun main() { val m = Model(); for (x in m.items) { m.items.add(x) } }` runs
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` with its location, and the exit status is 101

#### Scenario: A val list property is not changed in place
- **WHEN** `class Model(val tags: List<Int>) { var items: List<Int> = listOf() }` is declared and `fun c(m: Model) { m.tags.add(1) }` and `fun d(m: Model) { m.items.add(1) }` are checked
- **THEN** the type checker emits `E4003` in `c`, with help saying that a list is changed through a `var`, and accepts `d`

### Requirement: The Study Programs' Model Classes Are Expressible
The model classes of the paired study programs (`docs/design/studies/user-code-samples/`) MUST be writable as classes with their Kotlin members, differing from the Kotlin text only in what later packets bring (a supertype, `by` delegation, `enum class`, `data class` and `copy`, the collection operators) and in what strings and lists still require (`classes`, "Properties of Single-Owner Types Are Lent"), and MUST run under `--check-allocations`.

#### Scenario: The counter's model
- **WHEN** `class CounterModel { val count: MutableState<Int> = mutableStateOf(0); fun inc() { count.value += 1 }; fun reset() { count.value = 0 } }` is declared and `fun main() { val model = CounterModel(); val again = model; model.inc(); again.inc(); println(model.count.value); again.reset(); println(model.count.value) }` runs with `--check-allocations`, importing the compose runtime
- **THEN** stdout is `2` and `0`, one per line, and the exit status is 0

#### Scenario: The todo list's model
- **WHEN** a file declares `class TodoItem(val id: Int, val title: String, initialDone: Boolean = false)` with `val done: MutableState<Boolean> = mutableStateOf(initialDone)`, an `enum TodoFilter` with a function `shows(item: TodoItem): Boolean`, and `class TodoViewModel` with `private val _todos = mutableStateListOf<TodoItem>()`, `var filter: TodoFilter = TodoFilter.All` with `private set`, `val itemsLeft: Int get() = _todos.count { !it.done.value }`, `private var nextId = 1` and the functions `add(title: String)`, `toggle(item: TodoItem)`, `remove(item: TodoItem)`, `clearCompleted()` and `select(filter: TodoFilter)` of `todo.kt`, and a `main` that adds three items, toggles the second through a reference read back from the list, removes the first, selects a filter and prints `itemsLeft`, the remaining titles and whether the toggled item is the one it kept, runs with `--check-allocations`
- **THEN** stdout is `1`, the two remaining titles and `true`, and the exit status is 0: items are shared between the list, the caller and the callbacks' arguments with no `Rc` and no `.clone()` of an item

#### Scenario: The settings form's state holder
- **WHEN** a file declares the struct `SettingsUiState` with the five fields of `settings.kt` and `class SettingsViewModel` with `val uiState: MutableState<SettingsUiState>`, `private val saved: MutableState<SettingsUiState>`, `val canSave: Boolean get()` comparing them, and the functions `onDisplayNameChange`, `onNotificationsChange`, `onDarkThemeChange`, `save` and `reset`, each replacing the state's value with a new `SettingsUiState`, and a `main` that changes the name, saves, switches notifications off and prints `canSave` after each step, runs with `--check-allocations`
- **THEN** stdout is `true`, `false` and `true`, one per line, and the exit status is 0

### Requirement: Classes Cost Linear Compile Time
Checking a class MUST take time linear in its members and constructor statements; resolving a member MUST take constant time in the number of members; and a class MUST add no stage to the pipeline.

#### Scenario: Many classes and many members
- **WHEN** the `compile_timing` shapes `class-objects` and `class-members` are compiled at 256, 1,024 and 4,096 classes or members
- **THEN** each of the stages `type`, `mir`, `borrow`, `lower` and `clif` grows at most x4.6 per x4 on average

### Requirement: An Object Whose Construction Raises Is Freed Whole
An object whose construction raises before every one of its stored properties is written MUST be freed once, releasing exactly the properties already written, whatever the memory it was given held before. A property not yet written MUST read as zero to the object's drop, which then releases nothing for it, also when the object escaped during construction and is freed later.

#### Scenario: A property initializer that raises
- **WHEN** `class Child(val k: Int)`, `fun compute(d: Int): Int = 10 / d` and `class Holder(d: Int) { val c: Child = Child(d); val n: Int = compute(d); val s: String = "a" + "b"; val t: Child = Child(d) }` are declared and a `main` makes and drops `Holder(1)` a thousand times, then makes `Holder(0)`, with `--check-allocations`
- **THEN** stderr holds only `ArithmeticException: / by zero` with its location, and the exit status is 101: the `Child` made before the error was freed with the object, and nothing else was released

### Requirement: Member Functions Overload on Their Parameter Types
A class, an interface or an object expression MAY declare several member functions of one name whose parameter types differ, by the rule for functions. A call of such a name MUST choose among them as a call of an overloaded function chooses (`type-system`), `E4004` when none accepts it and `E4041` when none is most specific. On a value of a generic class, the receiver's type arguments MUST be substituted into the members' parameter types before the choice.

#### Scenario: Overloaded members chosen by their arguments
- **WHEN** `class Printer { var log: String = ""; fun add(n: Int) { log += "i" }; fun add(s: String) { log += "s" }; fun add(n: Int, s: String) { log += "b" }; fun add(n: Long) { log += "l" } }` is declared and `fun main() { val p = Printer(); p.add(1); p.add("a"); p.add(2, "b"); p.add(3L); println(p.log) }` runs with `--check-allocations`
- **THEN** stdout is `isbl`, and the exit status is 0: the literal `1` chooses `Int` over `Long`, as in Kotlin

#### Scenario: Two members with one signature, and an ambiguous call
- **WHEN** `class A { fun f(x: Int): Int = 1; fun f(y: Int): String = "a" }`, and `class B { fun mix(a: Int, b: Int?): Int = 1; fun mix(a: Int?, b: Int): Int = 2 }` with `fun g(b: B): Int = b.mix(1, 2)`, are checked
- **THEN** the type checker emits `E4010` for the second `f`, showing `f(Int)` twice, and `E4041` for `b.mix(1, 2)`, listing `mix(Int, Int?)` and `mix(Int?, Int)`

#### Scenario: Overloads of a generic class's member
- **WHEN** `class Bag<E>(var last: E) { fun put(element: E): Int = 1; fun put(index: Int, element: E): Int = 2 }` is declared and `fun main() { val b = Bag<String>("x"); println(b.put("y") + b.put(0, "z")) }` runs with `--check-allocations`
- **THEN** stdout is `3`, and the exit status is 0

#### Scenario: Overloads that a type argument makes equal
- **WHEN** `class Box<E>(var last: E) { fun remove(element: E): String = "element"; fun remove(index: Int): String = "index" }` and `class Slot<E> { constructor(element: E) { }; constructor(index: Int) { } }` are declared and `Box<Int>(1).remove(3)`, `Slot<Int>(3)`, `Box<String>("a").remove(3)`, `Box<Int>(1).remove(element = 3)` and `Slot<String>(3)` are checked
- **THEN** the type checker emits `E4041` for `Box<Int>(1).remove(3)` and for `Slot<Int>(3)`, whose two candidates both take an `Int` there, as Kotlin reports them, and accepts the others: two declarations are never taken for one because a type argument made their parameter types equal

#### Scenario: A fun interface whose function is overloaded
- **WHEN** `fun interface Op { fun apply(x: Int): Int; fun apply(s: String): Int = s.length + apply(10) }` and `fun run(o: Op): Int = o.apply(2) + o.apply("ab")` are declared and `fun main() { val o = Op { it * 3 }; println(o.apply(2)); println(o.apply("x")); println(run { it + 1 }) }` runs with `--check-allocations`
- **THEN** stdout is `6`, `31` and `16`, one per line, and the exit status is 0: the one abstract function is the overload without a body, which the lambda implements

### Requirement: Secondary Constructors Delegate
A `constructor(...)` member MUST declare another constructor of its class. Its `: this(...)` MUST choose among the class's constructors as an overloaded call chooses, and its arguments MUST be evaluated first, with the constructor's parameters in scope and without the object (`E4045` for a use of `this` or of a member there); then the chosen constructor MUST run whole on the object; then the body, in which every property is initialized.

#### Scenario: A secondary constructor delegating to the primary one
- **WHEN** `class Point(val x: Int, val y: Int) { init { println("made") }; constructor(both: Int) : this(both, both) { println("square") } }` is declared and `fun main() { val p = Point(3); println(p.x + p.y) }` runs with `--check-allocations`
- **THEN** stdout is `made`, `square` and `6`, one per line, and the exit status is 0

#### Scenario: A chain of delegations
- **WHEN** `class R(val w: Int) { init { println("primary") }; constructor(x: Int, y: Int) : this(x + y) { println("two") }; constructor(s: String) : this(s.length, 1) { println("text " + w) } }` is declared and `fun main() { println(R("ab").w) }` runs with `--check-allocations`
- **THEN** stdout is `primary`, `two`, `text 3` and `3`, one per line, and the exit status is 0

### Requirement: Delegation Is Required Where a Primary Constructor Exists
In a class with a primary constructor, every secondary constructor MUST delegate to another constructor, directly or through others; one that does not MUST be `E4044`, saying that a call of the primary constructor is expected, and each constructor of a cycle of delegations MUST be `E4044`.

#### Scenario: A secondary constructor that does not delegate
- **WHEN** `class Point(val x: Int) { constructor(a: Int, b: Int) { } }` is checked
- **THEN** the type checker emits `E4044` at the secondary constructor, saying that it must call the primary constructor with `: this(...)`

#### Scenario: A cycle of delegations
- **WHEN** `class C { constructor(a: Int) : this(a, 1); constructor(a: Int, b: Int) : this(a) }` is checked
- **THEN** the type checker emits `E4044` at each of the two constructors, saying that the delegations form a cycle

### Requirement: A Class Without a Primary Constructor
A class without a parameter list that declares secondary constructors MUST have no primary constructor, and its superclass MUST be written without arguments (`E4045` otherwise). A constructor of it that does not delegate MUST evaluate the arguments of its `: super(...)`, or call the superclass's constructor without arguments (`E4044` when there is none); run the superclass's construction; run the property initializers and `init` blocks as written; then its body.

#### Scenario: A class with only secondary constructors
- **WHEN** `class Size { val w: Int; val area: Int = 3; init { println("init") }; constructor(w: Int) { this.w = w; println("body") } }` is declared and `fun main() { val s = Size(2); println(s.w + s.area) }` runs with `--check-allocations`
- **THEN** stdout is `init`, `body` and `5`, one per line, and the exit status is 0

#### Scenario: Constructors calling super
- **WHEN** `open class A(val n: Int) { init { println("A " + n.toString()) } }` and `class B : A { val k: Int = 1; init { println("B init") }; constructor(x: Int) : super(x) { println("B ctor") }; constructor() : this(7) { println("B ctor2") } }` are declared and `fun main() { println(B().n) }` runs with `--check-allocations`
- **THEN** stdout is `A 7`, `B init`, `B ctor`, `B ctor2` and `7`, one per line, and the exit status is 0

#### Scenario: An implied super call and a missing one
- **WHEN** `open class A(val n: Int = 0)`, `open class N(val n: Int)`, `class B : A { constructor() { } }`, `class H : N { constructor() { } }` and `class I : N(1) { constructor(x: Int) : super(x) }` are checked
- **THEN** the type checker accepts `B`, emits `E4044` at the constructor of `H`, saying that `N` has no constructor without arguments, and `E4045` at `N(1)` in `I`

#### Scenario: A class without a primary constructor in another file
- **WHEN** `lib/base.prism` declares `public class Child(val k: Int)` and `public open class A { val tag: Int; var child: Child = Child(1); constructor(n: Int) { tag = n }; public open fun describe(): String = "A " + tag.toString() }`, `lib/mid.prism`, importing it, declares `public open class B : A { var extra: Child = Child(2); constructor(k: Int) : super(k * 10) { }; constructor() : this(4) { }; override fun describe(): String = "B " + tag.toString() + " " + extra.k.toString() }`, and `app/main.prism`, importing both, declares `class D : B { var own: Child = Child(3); constructor() : super(7) { own = Child(tag + extra.k + child.k) }; override fun describe(): String = "D " + own.k.toString() }`, `class E : B(5) { val mine: Child = Child(6) }` and a `main` that prints `B().tag`, `describe()` through `A` of a `B`, of a `D` with `d.tag` and `d.extra.k`, and of an `E` with its `child.k`, then assigns `d.extra = Child(9)` and prints `d.extra.k + d.own.k`, with `--check-allocations`
- **THEN** stdout is `40`, `B 40 2`, `D 73 70 2`, `B 50 2 1` and `82`, one per line, and the exit status is 0: the ABI entry of `B` names `A` as its superclass, the supertype that binds to a class, so its importers lay out and dispatch through `A` as `B`'s own file does

#### Scenario: Initializers do not see a constructor's parameters
- **WHEN** `class Single { val a: Int = x; constructor(x: Int) { } }` and `class Two { val a: String = x; init { val y: Int = x }; constructor(x: String) { }; constructor(x: Int) { } }` are checked
- **THEN** the type checker emits `E4001` for each `x` in an initializer or an `init` block, as Kotlin does: a constructor's parameters are in scope in its own `super(...)` arguments and body only

### Requirement: Constructors Overload
A call `C(...)`, a `this(...)` delegation, a supertype call and a `super(...)` call MUST choose among the constructors of the class they name as a call of an overloaded function chooses: by shape, then by types, the fewest defaults used breaking a tie. A private constructor MUST be a candidate only inside its class.

#### Scenario: Choosing a constructor
- **WHEN** `class P(val x: Int = 0) { constructor() : this(5) { println("secondary") }; constructor(s: String) : this(s.length) }` and `open class A1 { constructor(x: Int) { println("int") }; constructor(s: String) { println("str") } }` and `class B1 : A1("s")` are declared and `fun main() { println(P().x); println(P("abc").x); println(P(x = 2).x); B1() }` runs with `--check-allocations`
- **THEN** stdout is `secondary`, `5`, `3`, `2` and `str`, one per line, and the exit status is 0

#### Scenario: No constructor accepts the call
- **WHEN** `class P(val x: Int) { constructor(s: String) : this(s.length) }` is declared and `fun f(): P = P(1.5)` is checked
- **THEN** the type checker emits `E4004`, listing `P(Int)` and `P(String)`

#### Scenario: A private primary constructor beside a public one
- **WHEN** `class Code private constructor(val n: Int) { constructor(s: String) : this(s.length) { }; fun twice(): Code = Code(n * 2) }` is declared and `fun main() { val c = Code("abc"); println(c.n); println(c.twice().n) }` runs with `--check-allocations`
- **THEN** stdout is `3` and `6`, one per line, and the exit status is 0: outside the class the one visible constructor is chosen, and inside it both are candidates

#### Scenario: A data class with secondary constructors and overloads of its generated members
- **WHEN** `data class P(val x: Int, val y: String) { constructor(s: String) : this(s.length, s); constructor() : this("dflt"); fun copy(x: Long): P = P(x.toInt() * 10, y); fun component1(s: String): String = s + y }` is declared and a `main` prints `P("abc")`, `P()`, `p.copy(y = "q")`, `p.copy(5L)`, `p.copy()`, `p.component1()`, `p.component1("z")` and `p == P(3, "abc")` for `p = P("abc")`, then destructures `P()`, with `--check-allocations`
- **THEN** stdout is `P(x=3, y=abc)`, `P(x=4, y=dflt)`, `P(x=3, y=q)`, `P(x=50, y=abc)`, `P(x=3, y=abc)`, `3`, `zabc`, `true` and `4dflt`, one per line, as Kotlin prints, and the exit status is 0: the generated members follow the primary constructor, and a written member of another signature overloads them

#### Scenario: Two constructors of one signature
- **WHEN** `class C(val a: String) { constructor(x: Int) : this(x.toString()) { }; constructor(y: Int) : this("b") { } }` and `class D { constructor(a: Int) { }; constructor(b: Int) { } }` are checked
- **THEN** the type checker emits `E4010` at the second constructor of each, showing `C(Int)` and `D(Int)`, as two functions of one signature are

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

### Requirement: Reading a Var Property of Class Type Holds No Access
A read of a `var` property of class or interface type that shares its value out MUST take no run-time access of the field guard: the share is its own reference, which no later write invalidates. A write of such a property, a borrow of it (`&h.child`) and a `mut fun` receiver reached through it MUST keep their accesses.

#### Scenario: A read during a write elsewhere
- **WHEN** `class Child(val id: Int)`, `class Holder(var child: Child)` and `fun swap(h: Holder, k: Holder): Int { val a = h.child; h.child = k.child; k.child = a; return h.child.id * 10 + k.child.id }` are declared and `fun main() { val h = Holder(Child(1)); println(swap(h, h)); val k = Holder(Child(2)); println(swap(h, k)) }` runs with `--check-allocations`
- **THEN** stdout is `11` and `21`, one per line, and the exit status is 0

#### Scenario: No access in the MIR of a read
- **WHEN** `class Child(val id: Int)` and `class Holder(var child: Child)` are declared and `prism dump-mir` runs on `fun f(h: Holder): Int = h.child.id`
- **THEN** the body shares `child` into a temporary with no `access begin` or `access end` statement

### Requirement: Delegated Class Properties
A delegated property in a class body MUST keep its delegate in a hidden stored property (affecting layout and hot-reload layout fingerprints), pass `this` as `thisRef` to `getValue`/`setValue`, support visibility, `private set`, `open`/`override` and `E4043` when exported without a written type, and reject direct reads before its declaration with `E4042`.

#### Scenario: Delegated class property with thisRef and override
- **WHEN** `open class Base(val factor: Int) { open val scaled: Int by Scale() }` and `class Sub : Base(3) { override val scaled: Int by lazy { 99 } }` run where `Scale.getValue` multiplies `thisRef.factor` by 10
- **THEN** `Base(3).scaled` is `30` and `(Sub() as Base).scaled` is `99`

#### Scenario: Direct early read of delegated property rejected
- **WHEN** `class Bad { val first: Int = late; val late: Int by lazy { 5 } }` is checked
- **THEN** the type checker emits `E4042` at `late` in the initializer of `first`, with `late` as a related location

#### Scenario: Hot reload when a class gains a delegated property
- **WHEN** `prism run --watch` runs a program holding a class instance and an edit adds a delegated property to that class
- **THEN** the layout fingerprint changes and `watch` restarts `main` cleanly
