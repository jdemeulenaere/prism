## MODIFIED Requirements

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

## ADDED Requirements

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
