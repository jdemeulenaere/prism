## ADDED Requirements

### Requirement: Comparable and Comparator
`/prism/core/comparable` MUST declare `public interface Comparable<in T> { public operator fun compareTo(other: T): Int }` and `/prism/core/comparator` `public fun interface Comparator<in T> { public fun compare(a: T, b: T): Int }`, each in a file of its own. A class MUST be able to implement either, a lambda to convert to a `Comparator`, and a `Comparable` class to be ordered with `<`.

#### Scenario: Ordering money two ways
- **WHEN** `class Money(val cents: Int) : Comparable<Money> { override fun compareTo(other: Money): Int = cents - other.cents }` is declared and `fun main() { val a = Money(3); val b = Money(5); val byDescending = Comparator<Money> { x, y -> y.cents - x.cents }; val anything = Comparator<Any> { x, y -> 0 }; val loose: Comparator<Money> = anything; println(a < b); println(byDescending.compare(a, b)); println(loose.compare(a, b)) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `2` and `0`, one per line, and the exit status is 0: a `Comparator<Any>` is a `Comparator<Money>`

#### Scenario: Numbers are not comparable yet
- **WHEN** `fun <T : Comparable<T>> larger(a: T, b: T): T = if (a > b) a else b` is declared and `fun f(): Int = larger(1, 2)` is checked
- **THEN** the type checker emits `E4021`, saying that `Int` is not a `Comparable<Int>`, with help saying that numbers and strings implement `Comparable` once the collections land, and to compare them with `<` directly
