## ADDED Requirements

### Requirement: Ordering and Membership Operators May Be Members
A class or an interface MAY declare `operator fun compareTo(other: T): Int` and `operator fun contains(element: T): Boolean` as members, called on the object as any member is. `a < b`, `a <= b`, `a > b`, `a >= b`, `x in c` and `x !in c` MUST call such a member, the class's own or inherited, before an extension. An override of an operator member MUST be an operator whether or not it writes `operator`.

#### Scenario: Money ordered through Comparable and a bag that contains
- **WHEN** `class Money(val cents: Int) : Comparable<Money> { override fun compareTo(other: Money): Int = cents - other.cents }` and `class Bag(val limit: Int) { operator fun contains(m: Money): Boolean = m.cents <= limit }` are declared and `fun main() { val a = Money(3); val b = Money(5); println(a < b); println(a >= b); println(Money(4) in Bag(4)); println(b !in Bag(4)) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `true` and `true`, one per line, and the exit status is 0
