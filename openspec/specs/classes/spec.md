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
A property MUST have a backing field when it is a constructor property, when one of its accessors is the default one (a `val` without a written getter, a `var` without a written getter or without a written setter), or when a written accessor uses `field`; otherwise it MUST be computed, and take no room in the object. In an accessor, `field` MUST name the backing field.

#### Scenario: A getter that reads other properties
- **WHEN** `class Todos { var done: Int = 0; var total: Int = 0; val left: Int get() = total - done; val isEmpty: Boolean get() { return total == 0 } }` is declared and `fun main() { val t = Todos(); println(t.isEmpty); t.total = 3; t.done = 1; println(t.left) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `2`, one per line, and the exit status is 0

### Requirement: Property Reads and Writes Call Written Accessors
A read of a property MUST call its getter when one is written and read the backing field otherwise; an assignment to a `var` MUST call its setter when one is written and write the backing field otherwise. A compound assignment MUST read then write, with the object evaluated once.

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
Two properties of one name, two member functions of one name, and a member function beside a property of its name that has a written accessor MUST be `E4010`. A member function and a stored property of one name coexist, and a call names the function.

#### Scenario: Two properties of one name
- **WHEN** `class Todo(val id: Int) { val id: Int = 2 }` is checked
- **THEN** the type checker emits `E4010` for the second `id`

### Requirement: Construction Follows Kotlin's Order
Constructing an object MUST, in this order: evaluate the arguments and the defaults of omitted parameters; make the object; initialize the constructor properties from their parameters, in parameter order; run the property initializers and `init` blocks in the order they are written in the class body; then give the object to the caller. `this` MUST be usable in every initializer and `init` block: they MAY call members, pass `this` and capture it.

#### Scenario: Initializers and init blocks run as written
- **WHEN** `class Trace(val name: String) { val a: Int = step("a"); init { println("init 1 " + name) }; val b: Int = step("b"); init { println("init 2") }; fun step(s: String): Int { println(s); return 1 } }` is declared and `fun main() { val t = Trace("x"); println(t.a + t.b) }` runs with `--check-allocations`
- **THEN** stdout is `a`, `init 1 x`, `b`, `init 2` and `2`, one per line, and the exit status is 0

#### Scenario: An object registers itself while it is constructed
- **WHEN** `class Registry { var last: Node? = null }`, `class Node(val id: Int, registry: Registry) { init { registry.last = this } }` are declared and `fun main() { val r = Registry(); val n = Node(4, r); println(r.last == n); println(r.last?.id ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `4`, one per line, and the exit status is 0

### Requirement: Secondary Constructors Are Not Supported Yet
A `constructor(...)` member MUST parse and be formatted, and MUST be rejected by the type checker with `E4044`, saying that secondary constructors are not supported yet, with help to give the primary constructor default values or to declare a function that constructs the object.

#### Scenario: A secondary constructor is rejected
- **WHEN** `class Point(val x: Int, val y: Int) { constructor(both: Int) : this(both, both) }` is checked
- **THEN** the type checker emits `E4044` at the secondary constructor, saying that secondary constructors are not supported yet

### Requirement: Every Stored Property Is Initialized by Construction
A stored property without an initializer MUST be assigned in an `init` block on every path through construction; one that is not MUST be rejected with `E4042` at the property. A `val` property MUST be assigned at most once, during the construction of its class: any other assignment MUST be `E4003`. Deciding this MUST take one pass over the class body.

#### Scenario: A property assigned in an init block
- **WHEN** `class Label(text: String) { val length: Int; val shout: Boolean; init { length = text.length; if (length > 3) { shout = true } else { shout = false } } }` is declared and `fun main() { val l = Label("hello"); println(l.length); println(l.shout) }` runs with `--check-allocations`
- **THEN** stdout is `5` and `true`, one per line, and the exit status is 0

#### Scenario: A property that a path leaves uninitialized
- **WHEN** `class Label(text: String) { val shout: Boolean; init { if (text.length > 3) { shout = true } } }` is checked
- **THEN** the type checker emits `E4042` at `shout`, saying that the property is not initialized on every path, with the `if` whose branches disagree as a related location

#### Scenario: A val assigned twice
- **WHEN** `class Once { val n: Int = 1; init { n = 2 } }` and `class Later(val n: Int) { fun reset() { n = 0 } }` are checked
- **THEN** the type checker emits `E4003` at each assignment

### Requirement: A Direct Read Before Initialization Is Rejected
A read of a property by its name or through `this`, in an initializer or `init` block, on a path where the property is not yet initialized, MUST be rejected with `E4042` at the read, with a related location at the property.

#### Scenario: A property read before its initializer
- **WHEN** `class Sizes { val double: Int = base * 2; val base: Int = 4 }` is checked
- **THEN** the type checker emits `E4042` at `base` in the initializer of `double`, with a related location at the declaration of `base`

### Requirement: A Property Read Before Its Initialization
A read of a property that construction has not yet initialized, reached through a member call, a lambda or another reference to the object, MUST give zero for a number or a `Char`, `false` for a `Boolean`, `null` for a nullable type and the null word for a type parameter of the class. For any other type it MUST be the run-time error `uninitialized property: '<name>' of <class> was read before it was initialized`, located at the read, with exit status 101.

#### Scenario: A number and a nullable read early
- **WHEN** `class Early(other: Early?) { val seen: Int = peek(); val gap: Boolean = peekNext() == null; val n: Int = 5; val next: Early? = other; fun peek(): Int = n; fun peekNext(): Early? = next }` is declared and `fun main() { val first = Early(null); val e = Early(first); println(e.seen); println(e.gap); println(e.n); println(e.next == first) }` runs with `--check-allocations`
- **THEN** stdout is `0`, `true`, `5` and `true`, one per line, and the exit status is 0: `n` and `next` read as zero and `null` before their initializers ran

#### Scenario: A string read early
- **WHEN** `class Greeting { val length: Int = size(); val text: String = "hello"; fun size(): Int = text.length }` is declared and `fun main() { val g = Greeting(); println(g.length) }` runs
- **THEN** stderr is `panic: uninitialized property: 'text' of main::Greeting was read before it was initialized` located at `text.length` in `size`, and the exit status is 101

#### Scenario: An object read early
- **WHEN** `class Owner { val first: Int = pet().id; val pet: Pet = Pet(3); fun pet(): Pet = pet }` and `class Pet(val id: Int)` are declared and `fun main() { println(Owner().first) }` runs
- **THEN** stderr is `panic: uninitialized property: 'pet' of main::Owner was read before it was initialized`, located in `pet()`, and the exit status is 101

#### Scenario: A property of a type parameter read early
- **WHEN** `class Early<T>(v: T) { val wasNull: Boolean = peek() == null; val value: T = v; fun peek(): T = value }` and `class Late<T>(v: T) { val first: T = peek(); val value: T = v; fun peek(): T = value }` are declared and `fun main() { println(Early(5).wasNull); println(Early(5).value); val n: Int = Late(5).first; println(n) }` runs
- **THEN** stdout is `true` and `5`, one per line, stderr is `panic: class cast: null cannot be cast to Int`, located at `Late(5).first`, and the exit status is 101: the null word met a type that is not nullable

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
`==` and `!=` on two values of class types related by subtyping, or of their nullables, MUST give what `equals` of the left object gives for the right one, `null` being equal only to `null`; unless a class overrides it, that is identity. `===` and `!==` MUST compare the references whatever `equals` says, and MUST be accepted on class and interface values and on values of type `Any`; on any other operands they MUST be rejected with `E4002`, with help naming `==`.

#### Scenario: Equal contents are not the same object
- **WHEN** `class Point(val x: Int)` is declared and `fun main() { val a = Point(1); val b = Point(1); val c = a; val n: Point? = null; println(a == b); println(a == c); println(a === c); println(a !== b); println(n == null); println(n == a) }` runs with `--check-allocations`
- **THEN** stdout is `false`, `true`, `true`, `true`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: Identity on numbers rejected
- **WHEN** `fun f(a: Int, b: Int): Boolean = a === b` is checked
- **THEN** the type checker emits `E4002`, with help suggesting `a == b`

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
- **THEN** stderr is `panic: class cast: main::Other cannot be cast to main::Todo` with its location, and the exit status is 101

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
- **THEN** stderr is `panic: field accessed while borrowed` with its location, and the exit status is 101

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
- **THEN** stderr holds only `panic: division by zero` with its location, and the exit status is 101: the `Child` made before the error was freed with the object, and nothing else was released
