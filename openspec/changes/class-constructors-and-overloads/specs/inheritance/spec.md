## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: Overriding Is Marked
A member with the name and parameter types of a member its class inherits MUST be marked `override`, and a member marked `override` MUST override one, among the inherited members of its name the one of its parameter types; either mistake MUST be `E4046`, the first with the inherited declaration as a related location. A member with the name of an inherited member and other parameter types MUST NOT be marked `override`: it is an overload. A member with the signature of `equals`, `hashCode` or `toString` of `Any` MUST be marked like any other.

#### Scenario: A missing and a stray override
- **WHEN** `open class A { open fun f(): Int = 1 }`, `class B : A() { fun f(): Int = 2 }`, `class C : A() { override fun g(): Int = 2 }` and `class D { fun toString(): String = "d" }` are checked
- **THEN** the type checker emits `E4046` at `f` in `B`, with help suggesting `override fun f`, at `g` in `C`, saying that it overrides nothing, and at `toString` in `D`, saying that it hides a member of `Any`

#### Scenario: An override of a member of a file not imported
- **WHEN** `lib/i.prism` declares `public interface I { fun f(x: Int): Int }`, `lib/mid.prism`, importing it, declares `public abstract class Mid : I { public open fun g(): Int = 7 }`, and `app/main.prism`, importing `lib/mid` alone, declares `public class Leaf : Mid() { override fun f(x: Int): Int = 2; override fun g(): Int = 8 }`
- **THEN** the type checker emits `E4014` at `f`, naming `I` and `lib/i` with the help `add 'import /lib/i'`, rather than saying that `f` overrides nothing: the declaration it overrides is read only from an import

### Requirement: A Subclass Is Constructed After Its Superclass
Constructing an object of a class with a superclass MUST, in this order: evaluate the constructor's arguments; make the object, of the constructed class; evaluate the superclass constructor's arguments; run the superclass's construction on the object, which does the same for its own superclass first; then initialize the class's constructor properties and run its initializers and `init` blocks as written. The superclass's constructor is chosen among its constructors by its arguments as an overloaded call is, whether they are written in the supertype list or in a `super(...)` call.

#### Scenario: Order across three levels
- **WHEN** `open class A(val a: Int) { init { println("A " + a.toString()) } }`, `open class B(b: Int) : A(note(b)) { val twice: Int = b * 2; init { println("B") } }` and `class C : B(3) { init { println("C") } }` are declared with `fun note(n: Int): Int { println("arg"); return n + 1 }`, and `fun main() { val c = C(); println(c.a + c.twice) }` runs with `--check-allocations`
- **THEN** stdout is `arg`, `A 4`, `B`, `C` and `10`, one per line, and the exit status is 0

#### Scenario: An exception class of the study programs
- **WHEN** `lib/errors.prism` declares `public open class Exception(val message: String)` and `app/main.prism`, importing it, declares `class ParseException(message: String, val position: Int) : Exception(message)` and `fun main() { val e: Exception = ParseException("Unexpected end", 7); println(e.message.length); println((e as ParseException).position) }`, which runs with `--check-allocations`
- **THEN** stdout is `14` and `7`, one per line, and the exit status is 0

#### Scenario: A superclass constructor chosen among several
- **WHEN** `open class Shape { val name: String; constructor(n: Int) { name = "n" + n.toString() }; constructor(s: String) { name = s } }`, `class Dot : Shape("dot")` and `class Box(w: Int) : Shape(w * 2)` are declared and `fun main() { println(Dot().name); println(Box(3).name) }` runs with `--check-allocations`
- **THEN** stdout is `dot` and `n6`, one per line, and the exit status is 0
