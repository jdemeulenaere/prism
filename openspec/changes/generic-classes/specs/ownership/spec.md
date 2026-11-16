## ADDED Requirements

### Requirement: Values of a Class's Type Parameter Are Shared
A value of a type parameter of a class or interface MUST behave under the ownership rules as an interface value does: `Clone` and never `Copy`, holding no borrow, and a consuming use of a place of its type MUST take another reference and leave the place usable, so `E5001`, `E4017` and `E4037` MUST NOT name one. A property of such a type MUST NOT be lent or guarded.

#### Scenario: One item in three places
- **WHEN** `class Pet(val id: Int)` and `class Holder<T>(var item: T) { fun twice(): Holder<T> = Holder(item); fun swap(x: T): T { val old = item; item = x; return old } }` are declared and `fun main() { val h = Holder(Pet(1)); val k = h.twice(); val old = h.swap(Pet(2)); println(old.id + h.item.id + k.item.id) }` runs with `--check-allocations`
- **THEN** stdout is `4`, the exit status is 0, and no use of `item` is rejected

### Requirement: A Value Given for a Type Parameter Is Consumed by Its Own Type's Rule
A value given where a class's member, constructor or property declares a type parameter MUST be consumed as a value given for `Any` is: a `Copy` value copied, a class, interface or string value shared, and any other value moved. A value read from such a position MUST be a value of the type the use substitutes, never a borrow into the object.

#### Scenario: A word given twice
- **WHEN** `class Box<T>(val value: T)` is declared and `fun f(a: Any) { val b = Box(a); val c = Box(a) }` and `fun g(n: Int, o: Box<Int>) { val b = Box(n); val c = Box(n); val m = o.value; val k = o.value }` are checked
- **THEN** the borrow checker emits `E5001` at the second `a` in `f`, as for any `Any` given twice, and accepts `g`

### Requirement: A Function's Type Parameter Bounded by a Class or an Interface Is Shared
In a generic function, a value of a type parameter bounded by a class or an interface MUST be shared as a value of its bound is: a consuming use of its place MUST take another reference and leave the place usable.

#### Scenario: Showing an entity twice
- **WHEN** `interface Named { fun name(): Int }`, `class Pet(val id: Int) : Named { override fun name(): Int = id }`, `fun show(n: Named): Int = n.name()` and `fun <T : Named> twice(x: T): Int = show(x) + show(x)` are declared and `fun main() { println(twice(Pet(4))) }` runs with `--check-allocations`
- **THEN** stdout is `8`, and the exit status is 0
