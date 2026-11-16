## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: Members of One Name
Two properties of one name, two member functions of one name and equal parameter types, and a member function beside a property of its name that has a written accessor MUST be `E4010`. Member functions of one name and different parameter types are overloads ("Member Functions Overload on Their Parameter Types"). A member function and a stored property of one name coexist, and a call names the function.

#### Scenario: Two properties of one name
- **WHEN** `class Todo(val id: Int) { val id: Int = 2 }` is checked
- **THEN** the type checker emits `E4010` for the second `id`

### Requirement: Every Stored Property Is Initialized by Construction
A stored property without an initializer MUST be assigned in an `init` block, or in the body of every constructor that does not delegate, on every path through construction; one that is not MUST be rejected with `E4042` at the property. A `val` property MUST be assigned at most once, during the construction of its class, and never in the body of a constructor that delegates, where every property is already initialized: any other assignment MUST be `E4003`. Deciding this MUST take one pass over the class body and one over each constructor body.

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
- **THEN** stderr holds only `panic: division by zero` with its location, and the exit status is 101: the first `Child` was freed with the object and nothing else was released

### Requirement: A Direct Read Before Initialization Is Rejected
A read of a property by its name or through `this`, in an initializer, an `init` block or the body of a constructor that does not delegate, on a path where the property is not yet initialized, MUST be rejected with `E4042` at the read, with a related location at the property.

#### Scenario: A property read before its initializer
- **WHEN** `class Sizes { val double: Int = base * 2; val base: Int = 4 }` is checked
- **THEN** the type checker emits `E4042` at `base` in the initializer of `double`, with a related location at the declaration of `base`

#### Scenario: A property read before a constructor assigns it
- **WHEN** `class E { val w: Int; constructor(a: Int) { println(w); w = a } }` is checked
- **THEN** the type checker emits `E4042` at the read of `w`

## REMOVED Requirements

### Requirement: Secondary Constructors Are Not Supported Yet
**Reason**: secondary constructors are implemented ("Secondary Constructors Delegate", "A Class Without a Primary Constructor", "Constructors Overload").
**Migration**: none; programs that were rejected are now accepted.
