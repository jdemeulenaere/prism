## MODIFIED Requirements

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
