## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: One Member May Implement Members of Several Supertypes
A member MUST be able to override members of the same name and parameter types of several supertypes at once, and a member a class inherits from its superclass MUST implement an interface's member of the same signature. A call through each supertype MUST run that one member.

#### Scenario: A member reached through a class and an interface
- **WHEN** `interface Order { fun compare(a: Int, b: Int): Int }`, `open class IntOrder { open fun compare(a: Int, b: Int): Int = a - b }`, `open class Reversed : IntOrder(), Order { override fun compare(a: Int, b: Int): Int = b - a }` and `class Plain : IntOrder(), Order` are declared and `fun main() { val r = Reversed(); val o: IntOrder = r; val c: Order = r; val p: Order = Plain(); println(o.compare(1, 5)); println(c.compare(1, 5)); println(p.compare(1, 5)) }` runs with `--check-allocations`
- **THEN** stdout is `4`, `4` and `-4`, one per line, and the exit status is 0

#### Scenario: A member reached through a class and a generic interface
- **WHEN** `open class IntOrder { open fun compare(a: Int, b: Int): Int = a - b }`, `open class Reversed : IntOrder(), Comparator<Int> { override fun compare(a: Int, b: Int): Int = b - a }`, `class Twice : Reversed() { override fun compare(a: Int, b: Int): Int = 2 * (b - a) }` and `class Plain : IntOrder(), Comparator<Int>` are declared and `fun main() { val t = Twice(); val o: IntOrder = t; val c: Comparator<Int> = t; val p: Comparator<Int> = Plain(); println(o.compare(1, 5)); println(c.compare(1, 5)); println(p.compare(1, 5)) }` runs with `--check-allocations`
- **THEN** stdout is `8`, `8` and `-4`, one per line, and the exit status is 0: a call through `Comparator<Int>` reaches the override below the class that joined the two forms

## REMOVED Requirements

### Requirement: Interfaces Have No Type Parameters Yet
**Reason**: Interfaces with type parameters are compiled once over words by this change ("Generic Interfaces Are Compiled Once").
**Migration**: Nothing to change in programs; the fixture that expected `E4044` for `interface Source<T>` now runs.
