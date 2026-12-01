# inheritance Specification

## Purpose
Interfaces and class inheritance are Kotlin's: a class extends one open or abstract class and implements any number of interfaces, overrides their members, and is used wherever a supertype is expected. This spec defines interfaces, supertype lists, overriding, abstract members, `protected`, `super`, construction across a hierarchy, the members of `Any`, object expressions and SAM conversion, and which calls need no dispatch. Generic interfaces and classes are compiled once over words: an override takes the form of the member it introduces, and a class where two forms meet defines a thunk between them. Tests and casts are in `type-system`; tables and their cost in `code-generation`.

## Requirements

### Requirement: An Interface Declares Members Without State
An `interface` declaration MUST declare a type whose members are functions and properties, each with or without a body, and which holds no state: a property of an interface MUST NOT have an initializer or a backing field, and an interface MUST NOT have a constructor or an `init` block (`E4044`). A value of interface type MUST be usable wherever a type is, and a call of a member on it MUST run the implementation of the object it refers to.

#### Scenario: A repository behind an interface
- **WHEN** `interface PostsRepository { fun loadPosts(): Int }`, `class FakePostsRepository : PostsRepository { private var requests: Int = 0; override fun loadPosts(): Int { requests += 1; return requests * 30 } }` and `class FeedViewModel(private val repository: PostsRepository) { fun refresh(): Int = repository.loadPosts() }` are declared and `fun main() { val vm = FeedViewModel(FakePostsRepository()); println(vm.refresh()); println(vm.refresh()) }` runs with `--check-allocations`
- **THEN** stdout is `30` and `60`, one per line, and the exit status is 0

#### Scenario: State in an interface rejected
- **WHEN** `interface Named { val name: Int = 3 }` and `interface Counter { init { } }` are checked
- **THEN** the type checker emits `E4044` for the initializer of `name`, and the parser reports `E2001` for the `init` block

### Requirement: An Interface Member May Have a Body
A function or a property getter of an interface MAY have a body, which a class that implements the interface inherits unless it overrides the member. In the body `this` MUST be a value of the interface type, and a call of another member MUST run the implementing object's. A `private` member of an interface MUST have a body and MUST NOT be overridden.

#### Scenario: A default method calling an abstract one
- **WHEN** `interface Shape { fun area(): Int; fun describe(): Int = area() * 10 + sides; val sides: Int get() = 4 }`, `class Square(val side: Int) : Shape { override fun area(): Int = side * side }` and `class Triangle : Shape { override fun area(): Int = 6; override val sides: Int get() = 3; override fun describe(): Int = 1 }` are declared and `fun main() { val a: Shape = Square(2); val b: Shape = Triangle(); println(a.describe()); println(b.describe()); println(b.sides) }` runs with `--check-allocations`
- **THEN** stdout is `44`, `1` and `3`, one per line, and the exit status is 0

### Requirement: A Class Lists One Superclass and Any Number of Interfaces
A class MAY list, after `:`, at most one class, written with its constructor arguments, and any number of interfaces, in any order; an interface MAY list interfaces. A value of the class MUST be usable where any of its supertypes, or a supertype of one, is expected, as the same object.

#### Scenario: One class under two interfaces and a superclass
- **WHEN** `interface Named { fun id(): Int }`, `interface Sized { fun size(): Int }`, `open class Base(val seed: Int)` and `class Item(seed: Int) : Named, Base(seed), Sized { override fun id(): Int = seed; override fun size(): Int = seed * 2 }` are declared and `fun a(n: Named): Int = n.id()`, `fun b(s: Sized): Int = s.size()`, `fun c(x: Base): Int = x.seed` and `fun main() { val i = Item(3); println(a(i) + b(i) + c(i)) }` run with `--check-allocations`
- **THEN** stdout is `12`, and the exit status is 0

### Requirement: Supertype Lists Are Checked
The type checker MUST reject with `E4045`, at the supertype: a class that is not `open` or `abstract`; a second class; a class written without arguments, or an interface written with them; a repeated supertype; a declaration that is its own supertype through any chain; and a supertype less visible than the declaration.

#### Scenario: A final class extended
- **WHEN** `class Point(val x: Int)` and `class Point3(x: Int) : Point(x)` are checked
- **THEN** the type checker emits `E4045` at `Point(x)`, saying that `Point` is final, with help suggesting `open class Point`

#### Scenario: Two classes, missing arguments and a cycle
- **WHEN** `open class A`, `open class B`, `interface I`, `class C : A(), B()`, `class D : A`, `class E : I()`, `interface J : K` and `interface K : J` are checked
- **THEN** the type checker emits `E4045` at `B()` (a second class), at `A` in `D` (the constructor call is missing), at `I()` (an interface has no constructor) and at the supertypes of `J` and `K` (a cycle)

#### Scenario: A supertype less visible than its subtype
- **WHEN** a file declares `open class Hidden` and `public class Shown : Hidden()`
- **THEN** the type checker emits `E4045` at `Hidden()`, saying that a public class cannot extend a private one

### Requirement: Members Are Final Unless Open
A class and a member of a class MUST be final unless marked `open` or `abstract`; a member marked `override` MUST be open unless marked `final` or declared in a final class. A member of an interface MUST be open. A subclass MUST NOT override a final member (`E4046`).

#### Scenario: A final member and a final override
- **WHEN** `open class A { fun f(): Int = 1; open fun g(): Int = 1 }`, `open class B : A() { final override fun g(): Int = 2 }`, `class C : A() { override fun f(): Int = 3 }` and `class D : B() { override fun g(): Int = 4 }` are checked
- **THEN** the type checker emits `E4046` at `f` in `C` and at `g` in `D`, each naming the final member it cannot override, and accepts `B`

### Requirement: Overriding Is Marked
A member with the name and parameter types of a member its class inherits MUST be marked `override`, and a member marked `override` MUST override the inherited member of its name and parameter types; either mistake is `E4046`, the first with the inherited declaration as a related location. A member of an inherited name and other parameter types is an overload, not marked `override`. A member with the signature of `equals`, `hashCode` or `toString` of `Any` MUST be marked like any other.

#### Scenario: A missing and a stray override
- **WHEN** `open class A { open fun f(): Int = 1 }`, `class B : A() { fun f(): Int = 2 }`, `class C : A() { override fun g(): Int = 2 }` and `class D { fun toString(): String = "d" }` are checked
- **THEN** the type checker emits `E4046` at `f` in `B`, with help suggesting `override fun f`, at `g` in `C`, saying that it overrides nothing, and at `toString` in `D`, saying that it hides a member of `Any`

#### Scenario: An override of a member of a file not imported
- **WHEN** `lib/i.prism` declares `public interface I { fun f(x: Int): Int }`, `lib/mid.prism`, importing it, declares `public abstract class Mid : I { public open fun g(): Int = 7 }`, and `app/main.prism`, importing `lib/mid` alone, declares `public class Leaf : Mid() { override fun f(x: Int): Int = 2; override fun g(): Int = 8 }`
- **THEN** the type checker accepts `Leaf`: `f` is a member `Mid` inherits, which comes with the import of `lib/mid` (`type-system`, "Inherited Members Come With the Subtype's Import"), and a `main` printing `Leaf().f(1)`, `Leaf().g()` and both through a `Mid` prints `2 8 2 8`

### Requirement: An Override Matches What It Overrides
An override's parameter types MUST be the overridden member's, with the supertype's type arguments substituted, and its result type a subtype of the overridden one. A `val` MAY be overridden by a `var` and not the reverse; a property MUST NOT override a function, nor a function a property; and an override MUST NOT be less visible than what it overrides. Each mismatch MUST be `E4046`. An override without a written result or property type MUST have the overridden member's.

#### Scenario: Result types, mutability and visibility
- **WHEN** `open class Shape`, `class Circle : Shape()`, `open class A { open fun make(): Shape = Shape(); open var n: Int = 0; open fun f(): Int = 1 }`, `class B : A() { override fun make(): Circle = Circle() }`, `class C : A() { override fun make(): Int = 1 }`, `class D : A() { override val n: Int = 1 }` and `class E : A() { private override fun f(): Int = 2 }` are checked
- **THEN** the type checker accepts `B`, and emits `E4046` at `make` in `C` (`Int` is not a `Shape`), at `n` in `D` (a `val` cannot override a `var`) and at `f` in `E` (private is narrower than the overridden member)

### Requirement: A Call Runs the Object's Implementation
A call of an open or abstract member, or a read or write of such a property, through a value of any supertype MUST run the implementation of the class the object was constructed as: its own, or the nearest one it inherits.

#### Scenario: Three levels behind one type
- **WHEN** `open class Animal { open fun sound(): Int = 0; fun twice(): Int = sound() * 2 }`, `open class Dog : Animal() { override fun sound(): Int = 5 }`, `class Puppy : Dog()` and `class Cat : Animal() { override fun sound(): Int = 7 }` are declared and `fun main() { val all = listOf<Animal>(Animal(), Dog(), Puppy(), Cat()); var sum = 0; for (a in all) { sum = sum * 10 + a.twice() / 2 }; println(sum) }` runs with `--check-allocations`
- **THEN** stdout is `557`, and the exit status is 0

### Requirement: Abstract Members Are Implemented by Concrete Classes
An `abstract` member MUST have no body and MUST be declared in an abstract class or an interface (`E4046` otherwise). A class that is not abstract, and an object expression, MUST have exactly one implementation of every member it inherits: a member left abstract, and one inherited with a body from two supertypes and not overridden, MUST be `E4047` at the class, naming the member and where it is declared.

#### Scenario: A member left abstract
- **WHEN** `abstract class Screen { abstract fun title(): Int; open fun depth(): Int = 0 }`, `class Home : Screen() { override fun title(): Int = 1 }` and `class Broken : Screen()` are checked
- **THEN** the type checker accepts `Home` and emits `E4047` at `Broken`, naming `title` of `Screen`

#### Scenario: Two inherited bodies
- **WHEN** `interface A { fun f(): Int = 1 }`, `interface B { fun f(): Int = 2 }`, `class C : A, B` and `class D : A, B { override fun f(): Int = super<A>.f() + super<B>.f() }` are declared and `fun main() { println(D().f()) }` is checked and run
- **THEN** the type checker emits `E4047` at `C`, naming `f` of `A` and of `B`, and without `C` the program prints `3`

### Requirement: Abstract Classes and Interfaces Are Not Constructed
A call of the constructor of an abstract class, and a call written with an interface's name and parentheses, MUST be rejected with `E4047`, naming the type as abstract. A subclass's supertype list is the only place where an abstract class's constructor is named.

#### Scenario: Constructing an abstract class
- **WHEN** `abstract class Screen(val id: Int)`, `interface Named` and `fun f() { val s = Screen(1); val n = Named() }` are checked
- **THEN** the type checker emits `E4047` at `Screen(1)` and at `Named()`

### Requirement: Properties Are Overridden Through Their Accessors
A property MAY be `open` or `abstract` and MAY be overridden by a stored or a computed property, in the class body or as a constructor property (`override val name: Int`). A read or an assignment through any supertype MUST use the accessor of the object's class; each stored property MUST keep its own backing field, which `super.name` reads.

#### Scenario: Stored, computed and constructor overrides
- **WHEN** `interface Named { val name: Int }`, `open class Base { open val level: Int = 1 }`, `class A(override val name: Int) : Named, Base()`, `class B : Named, Base() { override val name: Int get() = 20; override val level: Int = 5; fun below(): Int = super.level }` are declared and `fun show(n: Named, b: Base): Int = n.name + b.level` and `fun main() { val b = B(); println(show(A(7), A(7))); println(show(b, b)); println(b.below()) }` run with `--check-allocations`
- **THEN** stdout is `8`, `25` and `1`, one per line, and the exit status is 0

#### Scenario: An open property of a lent type
- **WHEN** `open class Base { open val items: List<Int> = listOf(1) }` is checked, importing the list library
- **THEN** the type checker emits `E4044` at `items`, saying that an open or overriding property of a type that is not `Copy` is not supported yet and suggesting to make it final

#### Scenario: An open string property is overridden
- **WHEN** `open class Animal(val id: Int) { open val name: String = "animal"; open fun describe(): String = "$name $id" }` and `class Dog(id: Int) : Animal(id) { override val name: String = "dog " + id.toString() }` are declared and `fun main() { val a: Animal = Dog(3); println(a.name); println(a.describe()); val b = Animal(1); println(b.name + "!"); val n = a.name; println(n.length) }` runs with `--check-allocations`
- **THEN** stdout is `dog 3`, `dog 3 3`, `animal!` and `5`, one per line, and the exit status is 0: a string is one word, read through the accessor as another reference to it, so its property is not `E4044` (D10 of `strings-as-objects`)

### Requirement: Protected Members Are Visible in Subclasses
A `protected` member or constructor MUST be visible in the body of its class and of every subclass, the lambdas and nested classes written there included, on a receiver whose type is the class where the access is written or a subtype of it. A use anywhere else MUST be `E4007`, and a member of an interface MUST NOT be `protected` (`E4044`).

#### Scenario: A protected hook
- **WHEN** `open class ViewModel { protected open fun onCleared(): Int = 0; fun clear(): Int = onCleared() }`, `class TodoViewModel : ViewModel() { override fun onCleared(): Int = 9; fun other(vm: TodoViewModel): Int = vm.onCleared() }` and `fun outside(vm: TodoViewModel): Int = vm.onCleared()` are declared and `fun main() { println(TodoViewModel().clear()) }` is checked
- **THEN** the type checker emits `E4007` at `vm.onCleared()` in `outside`, naming `onCleared` as protected, and accepts everything else; without `outside` the program prints `9`

### Requirement: Super Calls Run the Inherited Implementation
In a member of a class, and in a default body of an interface, `super.name` MUST call, read or assign the member the class inherits from its superclass or from the one interface that gives it a body, without dispatch; `super<T>.name` MUST do so for the direct supertype `T`. A `super` call of an abstract member, one that several supertypes could answer, and `super<T>` where `T` is not a direct supertype MUST be `E4046`.

#### Scenario: Extending an inherited body
- **WHEN** `open class Logger { open fun log(n: Int): Int = n }`, `interface Tagged { fun tag(): Int = 100 }` and `class Loud : Logger(), Tagged { override fun log(n: Int): Int = super.log(n) * 2 + super<Tagged>.tag(); override fun tag(): Int = 1 }` are declared and `fun main() { val l: Logger = Loud(); println(l.log(4)) }` runs with `--check-allocations`
- **THEN** stdout is `108`, and the exit status is 0

#### Scenario: Super calls that name no implementation
- **WHEN** `abstract class A { abstract fun f(): Int }`, `interface I { fun g(): Int = 1 }`, `interface J { fun g(): Int = 2 }` and `class C : A(), I, J { override fun f(): Int = super.f(); override fun g(): Int = super.g(); fun h(): Int = super<Any>.hashCode() }` are checked
- **THEN** the type checker emits `E4046` at `super.f()` (abstract), at `super.g()` (asking for `super<I>` or `super<J>`) and at `super<Any>` (not a direct supertype written by the class)

### Requirement: A Subclass Is Constructed After Its Superclass
Constructing an object of a class with a superclass MUST, in order: evaluate the constructor's arguments; make the object, of the constructed class; evaluate the superclass constructor's arguments; run the superclass's construction on the object, its own superclass's first; then initialize the constructor properties and run the initializers and `init` blocks as written. The superclass's constructor is chosen by its arguments as an overloaded call is, in the supertype list or in `super(...)`.

#### Scenario: Order across three levels
- **WHEN** `open class A(val a: Int) { init { println("A " + a.toString()) } }`, `open class B(b: Int) : A(note(b)) { val twice: Int = b * 2; init { println("B") } }` and `class C : B(3) { init { println("C") } }` are declared with `fun note(n: Int): Int { println("arg"); return n + 1 }`, and `fun main() { val c = C(); println(c.a + c.twice) }` runs with `--check-allocations`
- **THEN** stdout is `arg`, `A 4`, `B`, `C` and `10`, one per line, and the exit status is 0

#### Scenario: An exception class of the study programs
- **WHEN** `lib/errors.prism` declares `public open class Exception(val message: String)` and `app/main.prism`, importing it, declares `class ParseException(message: String, val position: Int) : Exception(message)` and `fun main() { val e: Exception = ParseException("Unexpected end", 7); println(e.message.length); println((e as ParseException).position) }`, which runs with `--check-allocations`
- **THEN** stdout is `14` and `7`, one per line, and the exit status is 0

#### Scenario: A superclass constructor chosen among several
- **WHEN** `open class Shape { val name: String; constructor(n: Int) { name = "n" + n.toString() }; constructor(s: String) { name = s } }`, `class Dot : Shape("dot")` and `class Box(w: Int) : Shape(w * 2)` are declared and `fun main() { println(Dot().name); println(Box(3).name) }` runs with `--check-allocations`
- **THEN** stdout is `dot` and `n6`, one per line, and the exit status is 0

### Requirement: Supertype Constructor Arguments Do Not Read the Object
The arguments of the superclass's constructor MUST be evaluated with the constructor's parameters in scope and without `this`: a use of `this` or of a member of the class MUST be rejected with `E4045`, saying that the object is not initialized yet. The name of a constructor parameter, a `val` or `var` one included, MUST denote the argument's value there.

#### Scenario: A member read in a supertype argument
- **WHEN** `open class A(val n: Int)`, `class B(val k: Int) : A(k + 1)` and `class C : A(size()) { fun size(): Int = 1 }` are checked
- **THEN** the type checker accepts `B` and emits `E4045` at `size()` in `C`

### Requirement: Overrides Run During the Superclass's Construction
While a superclass's construction runs, the object MUST already be an object of the constructed class: a call of an open member MUST run the subclass's override. What such code reads of a subclass property that is not initialized yet MUST be what `classes` defines for a property read before its initialization: zero, `false` or `null`, or the `uninitialized property` error.

#### Scenario: An override reading a number early
- **WHEN** `open class Base { val seen: Int = peek(); open fun peek(): Int = 1 }` and `class Derived(val n: Int) : Base() { val later: Int = 5; override fun peek(): Int = n + later }` are declared and `fun main() { val d = Derived(4); println(d.seen); println(d.peek()) }` runs with `--check-allocations`
- **THEN** stdout is `0` and `9`, one per line: `n` and `later` read as zero while `Base` was constructed

#### Scenario: An override reading an object early
- **WHEN** `class Pet(val id: Int)`, `open class Base { val first: Int = pet().id; open fun pet(): Pet = Pet(1) }` and `class Derived : Base() { val own: Pet = Pet(2); override fun pet(): Pet = own }` are declared and `fun main() { println(Derived().first) }` runs
- **THEN** stderr is `UninitializedPropertyAccessException: 'own' of main::Derived was read before it was initialized`, located in `pet` of `Derived`, and the exit status is 101

### Requirement: The Members of Any Can Be Overridden
Every class MUST have the open members `equals(other: Any?): Boolean`, `hashCode(): Int` and `toString(): String` of `Any`, with identity, the identity hash and `<class>@<hash>` as their inherited bodies. A class MAY override each, and `super` MUST reach the inherited one. An override MUST be what `print`, `println`, string templates and a call through `Any` or an interface run.

#### Scenario: A point with its own equality and text
- **WHEN** `class Point(val x: Int) { override fun equals(other: Any?): Boolean = other is Point && other.x == x; override fun hashCode(): Int = x; override fun toString(): String = "Point($x)" }` is declared and `fun main() { val a = Point(1); val b = Point(1); val any: Any = a; println(a == b); println(a === b); println(any == b); println(a.hashCode() == any.hashCode()); println(a); println("$any") }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `true`, `true`, `Point(1)` and `Point(1)`, one per line, and the exit status is 0

#### Scenario: Extending the default text
- **WHEN** `open class Node { override fun toString(): String = "node" }` and `class Leaf : Node() { override fun toString(): String = super.toString() + "/leaf" }` are declared and `fun main() { val n: Node = Leaf(); println(n); println(Node() == Node()) }` runs with `--check-allocations`
- **THEN** stdout is `node/leaf` and `false`, one per line: `equals` is not overridden, so two objects differ

### Requirement: Object Expressions Make Objects of Anonymous Classes
`object : Supertypes { members }`, and `object { members }`, MUST be an expression that declares a final class without a name, with the supertype list and members of a class body, and constructs one object of it each time it is evaluated. Its type MUST be that class: assignable to each supertype, and with its own members usable through a local that holds it.

#### Scenario: A listener and a local object
- **WHEN** `interface Listener { fun onEvent(id: Int): Int }` and `fun fire(l: Listener): Int = l.onEvent(2)` are declared and `fun main() { val l = object : Listener { val base: Int = 40; override fun onEvent(id: Int): Int = base + id }; val o = object { val x: Int = 1; fun twice(): Int = x * 2 }; println(fire(l) + l.base + o.twice()) }` runs with `--check-allocations`
- **THEN** stdout is `84`, and the exit status is 0

### Requirement: Object Expressions Capture What They Use
The members and initializers of an object expression MUST be able to use the locals, parameters and receivers in scope where it is written. The object MUST hold what it uses as a closure that owns its captures does: a class or interface value by sharing it, a value of a `Copy` type by copying it. A captured `var` local MUST be `E4028` until captured variables are shared. Captures MUST be in place before the superclass's construction runs.

#### Scenario: Capturing a model and a number
- **WHEN** `class Counter { var count: Int = 0 }`, `interface Listener { fun onEvent(): Int }` and `fun make(c: Counter, step: Int): Listener = object : Listener { override fun onEvent(): Int { c.count += step; return c.count } }` are declared and `fun main() { val c = Counter(); val l = make(c, 5); l.onEvent(); println(l.onEvent() + c.count) }` runs with `--check-allocations`
- **THEN** stdout is `20`, and the exit status is 0

#### Scenario: A captured var local
- **WHEN** `interface Listener { fun onEvent(): Int }` and `fun make(): Listener { var n = 0; return object : Listener { override fun onEvent(): Int { n += 1; return n } } }` are checked
- **THEN** the type checker emits `E4028` for `n`, with help suggesting to hold the number in an object

#### Scenario: A capture read by the superclass's constructor
- **WHEN** `abstract class Base { val seen: Int = value(); abstract fun value(): Int }` is declared and `fun main() { val k = 7; val b = object : Base() { override fun value(): Int = k }; println(b.seen) }` runs with `--check-allocations`
- **THEN** stdout is `7`: the capture was written before `Base` was constructed

### Requirement: A Lambda Converts to a fun interface
An interface declared `fun interface` MUST have exactly one abstract function (`E4044` otherwise). `Name { lambda }`, `Name(function value)` and a lambda written where a value of that interface type is expected MUST give an object of the interface whose one abstract function runs the lambda with its parameters, and returns its result. The object MUST capture as an object expression does.

#### Scenario: Three ways to convert
- **WHEN** `fun interface Transform { fun apply(n: Int): Int; fun twice(n: Int): Int = apply(apply(n)) }` and `fun run(t: Transform, n: Int): Int = t.twice(n)` are declared and `fun main() { val k = 3; val a = Transform { it + k }; val f: (Int) -> Int = { n -> n * 2 }; println(run(a, 1)); println(run({ n -> n - 1 }, 1)); println(run(Transform(f), 1)) }` runs with `--check-allocations`
- **THEN** stdout is `7`, `-1` and `4`, one per line, and the exit status is 0

#### Scenario: Not a fun interface
- **WHEN** `interface Plain { fun apply(n: Int): Int }`, `fun interface Two { fun a(): Int; fun b(): Int }` and `fun f(p: Plain): Int = 0` are declared and `fun g(): Int = f({ n -> n })` is checked
- **THEN** the type checker emits `E4044` at `Two`, and `E4004` at the lambda in `g`, with help saying that `Plain` is not a `fun interface`

### Requirement: One Member May Implement Members of Several Supertypes
A member MUST be able to override members of the same name and parameter types of several supertypes at once, and a member a class inherits from its superclass MUST implement an interface's member of the same signature. A call through each supertype MUST run that one member.

#### Scenario: A member reached through a class and an interface
- **WHEN** `interface Order { fun compare(a: Int, b: Int): Int }`, `open class IntOrder { open fun compare(a: Int, b: Int): Int = a - b }`, `open class Reversed : IntOrder(), Order { override fun compare(a: Int, b: Int): Int = b - a }` and `class Plain : IntOrder(), Order` are declared and `fun main() { val r = Reversed(); val o: IntOrder = r; val c: Order = r; val p: Order = Plain(); println(o.compare(1, 5)); println(c.compare(1, 5)); println(p.compare(1, 5)) }` runs with `--check-allocations`
- **THEN** stdout is `4`, `4` and `-4`, one per line, and the exit status is 0

#### Scenario: A member reached through a class and a generic interface
- **WHEN** `open class IntOrder { open fun compare(a: Int, b: Int): Int = a - b }`, `open class Reversed : IntOrder(), Comparator<Int> { override fun compare(a: Int, b: Int): Int = b - a }`, `class Twice : Reversed() { override fun compare(a: Int, b: Int): Int = 2 * (b - a) }` and `class Plain : IntOrder(), Comparator<Int>` are declared and `fun main() { val t = Twice(); val o: IntOrder = t; val c: Comparator<Int> = t; val p: Comparator<Int> = Plain(); println(o.compare(1, 5)); println(c.compare(1, 5)); println(p.compare(1, 5)) }` runs with `--check-allocations`
- **THEN** stdout is `8`, `8` and `-4`, one per line, and the exit status is 0: a call through `Comparator<Int>` reaches the override below the class that joined the two forms

### Requirement: Calls Known Within a File Need No Dispatch
A call MUST be a direct call of its implementation when the member or its class is final, when it is a `super` call, and when the receiver's class is private to the file and no class of the file overrides the member below it. A call of an open member of a class another file declares MUST dispatch, whether or not that file overrides it. Deciding this MUST cost one lookup per call.

#### Scenario: Direct and dispatched calls in a dump
- **WHEN** `lib/base.prism` declares `public open class Screen { open fun title(): Int = 1 }`, and `app/main.prism`, importing it, declares `open class Local { open fun f(): Int = 1; open fun g(): Int = 1 }`, `class Sub : Local() { override fun g(): Int = 2 }` and `fun use(l: Local, s: Sub, x: Screen): Int = l.f() + l.g() + s.g() + x.title()`, and `prism dump-typed-tree app/main.prism` runs
- **THEN** the body of `use` holds `call app/main::Local.f`, `call virtual app/main::Local.g`, `call app/main::Sub.g` and `call virtual lib/base::Screen.title`

### Requirement: Open and Interface Members May Be Composable
A composable member function MAY be open, abstract or an interface's. A call through a supertype MUST pass the composer and the change words as a direct call does and MUST run the object's implementation, whose groups are its own.

#### Scenario: A screen behind an interface
- **WHEN** `interface Screen { @Composable fun Content() }`, `class Home : Screen { @Composable override fun Content() { println("home") } }` and `@Composable fun Show(s: Screen) { s.Content() }` are declared and `fun main() { val c = composition { Show(Home()) } }` runs with `--check-allocations`, importing the compose runtime
- **THEN** stdout is `home`, and the exit status is 0

### Requirement: The Study Programs' Hierarchies Are Expressible
The lines of the paired study programs (`docs/design/studies/user-code-samples/`) that declare or use a hierarchy MUST be writable as in Kotlin, against stand-ins for the library classes they extend: a view model extending `ViewModel()`, an exception extending `Exception(message)`, a repository interface with an implementing class, and a listener passed as an object.

#### Scenario: A view model with a repository
- **WHEN** `lib/lifecycle.prism` declares `public open class ViewModel { protected open fun onCleared() { }; public fun clear() { onCleared() } }`, and `app/main.prism`, importing it, declares `interface ChatRepository { fun unread(): Int }`, `class FakeChatRepository : ChatRepository { override fun unread(): Int = 3 }`, `class ChatViewModel(private val repository: ChatRepository) : ViewModel() { var cleared: Boolean = false; fun badge(): Int = repository.unread(); override fun onCleared() { cleared = true } }` and `fun main() { val vm = ChatViewModel(FakeChatRepository()); val base: ViewModel = vm; println(vm.badge()); base.clear(); println(vm.cleared) }`, which runs with `--check-allocations`
- **THEN** stdout is `3` and `true`, one per line, and the exit status is 0

### Requirement: Hierarchies Cost Linear Compile Time
Checking and compiling a class MUST take time linear in its own members and in the positions of the tables it gets, and resolving an inherited member MUST take constant time after the first use of that member on that class. No stage MUST be added to the pipeline.

#### Scenario: The hierarchy shapes
- **WHEN** the `compile_timing` shapes `deep-hierarchies`, `wide-interfaces`, `many-overrides` and `interface-calls` are compiled at 256, 1,024 and 4,096 classes, members or calls, and `hierarchy-depth` at depths 8 to 64
- **THEN** each of the stages `type`, `mir`, `borrow`, `lower` and `clif` grows at most x4.6 per x4 on average, and `hierarchy-depth` at most x2.5 per doubling in `type`, `mir` and `borrow` and x4.4 in `lower`

### Requirement: Generic Interfaces Are Compiled Once
An interface MAY declare type parameters. A member called through a value of type `I<A>` MUST take and give the member's declared types with `A` substituted, and MUST run the implementation of the object's class, whatever `A` is; the interface MUST have one table and its default bodies one compiled body each.

#### Scenario: A comparator over numbers and over objects
- **WHEN** `class Money(val cents: Int)`, `class ByCents : Comparator<Money> { override fun compare(a: Money, b: Money): Int = a.cents - b.cents }`, `class Descending : Comparator<Int> { override fun compare(a: Int, b: Int): Int = b - a }` and `fun <T> first(a: T, b: T, order: Comparator<T>): T = if (order.compare(a, b) <= 0) a else b` are declared and `fun main() { println(first(Money(3), Money(2), ByCents()).cents); println(first(1, 5, Descending())) }` runs with `--check-allocations`
- **THEN** stdout is `2` and `5`, one per line, and the exit status is 0

### Requirement: A Supertype May Have Type Arguments
A supertype MAY be written with type arguments: the declaration's own type parameters or other types with a word form. Its members MUST be inherited with those arguments substituted, its constructor called with them, and a value of the class MUST be assignable to the supertype with its arguments so substituted.

#### Scenario: A labelled box and a box of numbers
- **WHEN** `open class Box<T>(val value: T) { open fun describe(): T = value }`, `class Labeled<T>(value: T, val label: Int) : Box<T>(value)` and `class IntBox(v: Int) : Box<Int>(v) { override fun describe(): Int = value * 10 }` are declared and `fun main() { val l = Labeled(Box(4), 1); val b: Box<Box<Int>> = l; println(b.value.value + l.label); val i: Box<Int> = IntBox(3); println(i.describe()) }` runs with `--check-allocations`
- **THEN** stdout is `5` and `30`, one per line, and the exit status is 0

### Requirement: An Interface Is Implemented With One Argument List
A class or interface MUST NOT have one interface among its supertypes, directly or through others, with two different lists of type arguments: that MUST be `E4045` at the supertype that brings the second list, naming the interface and both arguments.

#### Scenario: A source of numbers and of strings
- **WHEN** `interface Source<T> { fun next(): T }`, `interface IntSource : Source<Int>` and `class Both : IntSource, Source<String> { override fun next(): Int = 1 }` are checked
- **THEN** the type checker emits `E4045` at `Source<String>`, saying that `Source` is given `Int` and `String`

### Requirement: Overrides of Generic Members Keep Their Written Types
An override of a member whose declared types mention a type parameter MUST write them with the supertype's arguments substituted, and its body MUST see those types. Called through its class or through any supertype, it MUST take and give the same values, `Long` and `Double` included.

#### Scenario: A source of long numbers
- **WHEN** `interface Source<T> { fun next(): T; fun orElse(fallback: T): T = fallback }` and `class Longs : Source<Long> { var n: Long = 0L; override fun next(): Long { n += 3000000000L; return n }; override fun orElse(fallback: Long): Long = fallback + 1L }` are declared and `fun main() { val l = Longs(); val s: Source<Long> = l; println(l.next()); println(s.next()); println(s.orElse(1L) + l.orElse(1L)) }` runs with `--check-allocations`
- **THEN** stdout is `3000000000`, `6000000000` and `4`, one per line, and the exit status is 0

#### Scenario: Overrides declared in other files
- **WHEN** `m0.prism` declares `public open class G<T>(var a: T) { public open fun pick(x: T, flag: Boolean): T = if (flag) x else a }` and `public interface Src<T> { public fun produce(): T }`, `m1.prism` imports `m0` and declares `public class C(start: Double) : G<Double>(start) { override fun pick(x: Double, flag: Boolean): Double = if (flag) x + a else a }`, `public class IntSrc(val n: Int) : Src<Int> { override fun produce(): Int = n }` and `public class LongSrc(val n: Long) : Src<Long> { override fun produce(): Long = n }`, and `main.prism` imports `m1` alone (or `m0` and `m1`) and runs `val c = C(17.5); println(c.pick(11.5, true)); println(IntSrc(3).produce() + 1); println(LongSrc(5L).produce() + 1L)` with `--check-allocations`
- **THEN** stdout is `29.0`, `4` and `6`, one per line, and the exit status is 0: a call from another file passes and reads the words the override's function takes and gives, its overridden member read from its own file's entry even when that file is not imported. The same holds when `m1`'s class extends a class of `m1` that introduces `pick` at `Double` and implements `m0`'s generic interface beside it (the superclass's form is taken, not the interface's), and when an interface of `m1` overriding `m0`'s member is declared after the class that implements it

#### Scenario: A property of a type parameter overridden at a concrete type
- **WHEN** `open class Box<T>(open val value: T)` and `class IntBox : Box<Int>(1) { override val value: Int = 2 }` are checked
- **THEN** the type checker emits `E4046` at `value`, saying that a property of a type parameter is not overridden at a concrete type yet, with help to give the value through `Box`'s constructor or to override an open function `getValue(): T` with `override fun getValue(): Int`

### Requirement: Object Expressions and Lambdas Implement Generic Interfaces
`object : I<A> { ... }`, `I<A> { lambda }` and a lambda where an `I<A>` is expected MUST implement the interface with `A` substituted. In a generic class or function, an object expression or a converted lambda MAY use the declaration's type parameters and capture values of their types, which MUST be words.

#### Scenario: Three ways to make a comparator
- **WHEN** `fun pick(a: Int, b: Int, order: Comparator<Int>): Int = if (order.compare(a, b) < 0) a else b` is declared and `fun main() { val up = object : Comparator<Int> { override fun compare(a: Int, b: Int): Int = a - b }; val down = Comparator<Int> { a, b -> b - a }; println(pick(1, 2, up)); println(pick(1, 2, down)); println(pick(1, 2) { a, b -> a - b }) }` runs with `--check-allocations`
- **THEN** stdout is `1`, `2` and `1`, one per line, and the exit status is 0

#### Scenario: An object made in a generic class and a comparator made in a generic function
- **WHEN** `interface Source<T> { fun next(): T }`, `class Box<T>(val value: T) { fun source(): Source<T> = object : Source<T> { override fun next(): T = value } }`, `class Money(val cents: Int) : Comparable<Money> { override fun compareTo(other: Money): Int = cents - other.cents }` and `fun <T : Comparable<T>> natural(): Comparator<T> = Comparator { a, b -> a.compareTo(b) }` are declared and `fun main() { println(Box(5L).source().next()); println(natural<Money>().compare(Money(1), Money(4))) }` runs with `--check-allocations`
- **THEN** stdout is `5` and `-3`, one per line, and the exit status is 0

### Requirement: The Study Programs' Generic Declarations Are Expressible
The generic types the paired study programs (`docs/design/studies/user-code-samples/`) use and that are not collections MUST be declarable as Kotlin's library declares them, against stand-ins: a read-only `StateFlow<out T>` exposed over a `MutableStateFlow<T>` holding an interface type, changed through a generic extension.

#### Scenario: A view model exposing its state
- **WHEN** `interface StateFlow<out T> { val value: T }`, `class MutableStateFlow<T>(override var value: T) : StateFlow<T>`, `fun <T> MutableStateFlow<T>.update(function: (T) -> T) { value = function(value) }`, `interface FeedUiState`, `class Loading : FeedUiState`, `class Failed(val code: Int) : FeedUiState` and `class FeedViewModel { private val _uiState = MutableStateFlow<FeedUiState>(Loading()); val uiState: StateFlow<FeedUiState> = _uiState; fun fail() { _uiState.value = Failed(3) }; fun retry() { _uiState.update { state -> if (state is Failed) Loading() else state } } }` are declared and `fun main() { val vm = FeedViewModel(); println(vm.uiState.value is Loading); vm.fail(); val s = vm.uiState.value; println(if (s is Failed) s.code else 0); vm.retry(); println(vm.uiState.value is Loading) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `3` and `true`, one per line, and the exit status is 0

### Requirement: Overload Sets Are Inherited and Extended
The member functions of a name on a class or an interface MUST be those it declares and those it inherits, an inherited one being replaced by the override of its parameter types. A subtype MAY declare a member of an inherited name with other parameter types, without `override`, which joins the inherited ones. A call through any type MUST choose among the members of that type and run the implementation of the object's class.

#### Scenario: A set extended in a subclass
- **WHEN** `open class B { open fun f(x: Int): String = "B.int" }` and `class S : B() { fun f(x: String): String = "S.str"; override fun f(x: Int): String = "S.int" }` are declared and `fun main() { val o = S(); println(o.f(1)); println(o.f("a")); val b: B = o; println(b.f(2)) }` runs with `--check-allocations`
- **THEN** stdout is `S.int`, `S.str` and `S.int`, one per line, and the exit status is 0

#### Scenario: Overloads across interfaces and a class
- **WHEN** `interface Bag<E> { fun add(element: E): Boolean }`, `interface Line<E> : Bag<E> { fun add(index: Int, element: E) }` and `class Store : Line<String> { var log: String = ""; override fun add(element: String): Boolean { log += element; return true }; override fun add(index: Int, element: String) { log += index.toString() + element } }` are declared and `fun main() { val s = Store(); val l: Line<String> = s; val b: Bag<String> = s; l.add(0, "a"); l.add("b"); b.add("c"); s.add(1, "d"); println(s.log) }` runs with `--check-allocations`
- **THEN** stdout is `0abc1d`, and the exit status is 0

#### Scenario: An override of an overload that does not exist
- **WHEN** `open class B { open fun f(x: Int): Int = 1; open fun f(x: String): Int = 2 }` and `class S : B() { override fun f(x: Double): Int = 3 }` are checked
- **THEN** the type checker emits `E4046` at `f` in `S`, saying that it overrides nothing and listing `f(Int)` and `f(String)`

### Requirement: Two Supertypes Joining a Name Under Different Parameter Types
A class or an interface that inherits, from two supertypes that each declare a member function of one name once, two members of that name with different parameter types MUST be rejected with `E4046` at its declaration, saying that joining them is not supported yet; so MUST one that inherits members of one name and one signature from a supertype that overloads the name and one that declares it once, whose keys differ.

#### Scenario: Two supertypes declaring f differently
- **WHEN** `open class A { open fun f(x: Int): Int = 1 }`, `interface I { fun f(x: String): Int }` and `class C : A(), I { override fun f(x: String): Int = 2 }` are checked
- **THEN** the type checker emits `E4046` at `C`, saying that joining the members `f` of `A` and `I` is not supported yet

#### Scenario: One signature overloaded in one supertype and not in the other
- **WHEN** `open class A { open fun f(x: Int): Int = 1; open fun f(x: String): Int = 2 }`, `interface I { fun f(x: Int): Int }` and `class C : A(), I { override fun f(x: Int): Int = 5 }` are checked
- **THEN** the type checker emits `E4046` at `C`, saying that joining the members `f` of `A` and `I`, overloaded in one and not in the other, is not supported yet, beside the `E4047` of the member of `I` that no position of `C` implements

### Requirement: Sealed Classes and Interfaces
`sealed class` and `sealed interface` MUST declare an abstract class or an interface whose direct subtypes are exactly the classes, data classes, objects, interfaces and enum classes that list it as a supertype in the same file, at top level or nested. A sealed class MUST NOT be constructed (`E4047`), and its constructors MUST be `protected` or `private`, `protected` unless written.

#### Scenario: A sealed UI state
- **WHEN** `sealed interface FeedUiState { data object Loading : FeedUiState; data class Success(val count: Int, val isRefreshing: Boolean = false) : FeedUiState; data class Error(val message: String) : FeedUiState }` is declared and a `main` prints a `List` of `FeedUiState.Loading`, `FeedUiState.Success(3)` and `FeedUiState.Error("x")`, each as `FeedUiState`
- **THEN** stdout is `Loading`, `Success(count=3, isRefreshing=false)` and `Error(message=x)`, one per line

#### Scenario: A sealed class is not constructed
- **WHEN** `sealed class Shape { class Dot : Shape() }` is declared and `fun f(): Shape = Shape()` is checked
- **THEN** the type checker emits `E4047`

### Requirement: A Sealed Type's Subtypes Are Declared in Its File
A class, interface or object in another file that lists a sealed type as a direct supertype MUST be `E4045`, saying that the sealed type's subtypes are declared in its file. A subtype of a sealed type's subtype that is not sealed MAY be declared anywhere it could be otherwise.

#### Scenario: A subtype in another file
- **WHEN** `model/state.prism` declares `public sealed interface State` and `public open class Base : State`, and `app/main.prism` imports `/model/state` and declares `class Other : State` and `class Leaf : Base()`
- **THEN** the type checker emits `E4045` at `State` in `Other`, naming the sealed type's file, and accepts `Leaf`

### Requirement: The Study Programs' Sealed Hierarchies Are Expressible
The sealed hierarchies of the study programs (`FeedUiState` of `feed.kt`, `Expr` of `calc.kt`) MUST be writable as their Kotlin text, and the `when`s over them as Kotlin writes them, differing only in what other packets bring (collections, exceptions, coroutines), and MUST run under `--check-allocations`.

#### Scenario: The calculator's evaluator
- **WHEN** a file declares `sealed interface Expr` with the nested data classes `Num(val value: Double)`, `Var(val name: String)`, `Neg(val operand: Expr)` and `Binary(val op: Char, val left: Expr, val right: Expr)`, and `fun evaluate(expr: Expr, x: Double): Double = when (expr) { is Expr.Num -> expr.value; is Expr.Var -> x; is Expr.Neg -> -evaluate(expr.operand, x); is Expr.Binary -> ... }` with `calc.kt`'s operator `when`, and a `main` evaluates `Expr.Binary('+', Expr.Num(1.0), Expr.Neg(Expr.Var("x")))` at 0.5 and prints it and the tree
- **THEN** stdout is `0.5` and `Binary(op=+, left=Num(value=1.0), right=Neg(operand=Var(name=x)))`, and the exit status is 0
