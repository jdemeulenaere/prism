# Spec Delta: ownership

## ADDED Requirements

### Requirement: An Interface Type Is Clone and Never Copy
A value of an interface type MUST behave under the ownership rules as a value of class type does: it is `Clone` and never `Copy`, a struct or enum that holds one cannot be `Copy` (`E4016`), and it holds no borrow.

#### Scenario: A struct holding an interface value
- **WHEN** `interface Listener { fun fire(): Int }` and `struct Row : Copy { val listener: Listener }` are checked
- **THEN** the type checker emits `E4016` for the field `listener`

### Requirement: Consuming an Interface Value Takes a Share
A consuming use of a place of interface type MUST take another reference to the object and leave the place usable, as for a place of class type: no use of an interface value is a move, and `E5001`, `E4017` and `E4037` MUST NOT name one. A parameter and a receiver of interface type MUST be owned by the callee. A value of type `Any` MUST keep its own rule.

#### Scenario: One listener in three holders
- **WHEN** `interface Listener { fun fire(): Int }`, `class Once(val n: Int) : Listener { override fun fire(): Int = n }`, `class Holder(val first: Listener, var current: Listener)` and `fun call(l: Listener): Int = l.fire()` are declared and `fun main() { val l: Listener = Once(4); val h = Holder(l, l); val xs = listOf(l, h.current); println(call(l) + call(l) + h.first.fire() + xs[1].fire()) }` runs with `--check-allocations`
- **THEN** stdout is `16`, the exit status is 0, and no use of `l` is rejected as a use after a move

#### Scenario: An Any is still moved
- **WHEN** `fun take(x: Any) {}` and `fun f(x: Any) { take(x); take(x) }` are checked
- **THEN** the borrow checker emits `E5001` at the second `x`, as before this change
