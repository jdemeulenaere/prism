## REMOVED Requirements

### Requirement: Any Is Clone and Never Copy
**Reason**: a word is now shared where it is read by value (`generic-classes`, the owner's decision of 2026-11-16).
**Migration**: "Any Is Clone, Never Copy, and Shared".

### Requirement: A Cast to a Share Consumes Its Operand
**Reason**: the operand of a cast to a share is a word, now shared rather than moved.
**Migration**: "A Cast to a Share Takes a Share of Its Operand".

### Requirement: Consuming an Interface Value Takes a Share
**Reason**: its last sentence and scenario said that an `Any` is still moved.
**Migration**: "Consuming an Interface Value or a Word Takes a Share".

## ADDED Requirements

### Requirement: Any Is Clone, Never Copy, and Shared
`Any` MUST be `Clone` and MUST NOT be `Copy`, and `Any?` follows as every nullable does. A consuming use of a place of type `Any` or `Any?` MUST share the word and leave the place usable ("A Place of Word Type Is Read by Sharing"); a word that is not a place is moved. A value converted to an `Any` MUST be consumed as a by-value argument is: a `Copy` value is copied, a class, interface or string value or a word is shared, and any other share is moved.

#### Scenario: A word is shared, and cloned redundantly
- **WHEN** `fun take(x: Any) {}` is declared and `fun f(x: Any) { take(x.clone()); take(x) }` and `fun g(x: Any) { take(x); take(x) }` are checked, and `g` runs on a `Pet(3)` with a `take` that prints its `id`, under `--check-allocations`
- **THEN** both pass, and the run prints `3` twice and exits with status 0

#### Scenario: Any in marker declarations
- **WHEN** `struct Holder : Clone { val value: Any?, val count: Int }` and `struct Bad : Copy { val value: Any }` are declared
- **THEN** the first typechecks, and the second is rejected with `E4016` naming the field `value` and the type `Any`

#### Scenario: A share given for a word is moved
- **WHEN** `struct Todo { val id: Int }` and `fun take(x: Any) {}` are declared and `fun f(t: Rc<Todo>) { take(t.clone()); take(t); println(t.id) }` is checked
- **THEN** the borrow checker emits `E5001` at `t` in `t.id`: `take(t)` moved the share into the word

### Requirement: A Cast to a Share Takes a Share of Its Operand
The operand of `as` or `as?` MUST be read in place, and stay usable, when the cast's type is `Copy`. When the type is a share, or `Any`, or the nullable of one, the operand MUST be consumed as a by-value argument is: a word place, a local, a field, an element, a top-level value or the referent of a borrow, is shared ("A Place of Word Type Is Read by Sharing") and stays usable. The operand of a type test is never consumed.

#### Scenario: Casting to a number keeps the word
- **WHEN** `fun f(x: Any, r: &Any): Double = (x as Double) + (x as Double) + (r as Double)` is checked
- **THEN** it passes: each cast copies the number out of the word

#### Scenario: Casting to a share shares the word
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any): Int { val t = x as Rc<Todo>; val u = x as Rc<Todo>; return t.id + u.id }` and `fun g(x: Any): Int { val t = x.clone() as Rc<Todo>; val u = x as Rc<Todo>; return t.id + u.id }` are checked, and `f(Rc(Todo(2)))` is printed under `--check-allocations`
- **THEN** both pass, and the run prints `4` and exits with status 0

#### Scenario: Casting a borrowed word to a share shares it
- **WHEN** `struct Todo { val id: Int }` and `struct Slot { val value: Any }` are declared and `fun f(r: &Any, s: &Slot): Int { val a = r as Rc<Todo>; val b = s.value as? Rc<Todo>; return a.id + (b?.id ?: 0) }` is called twice on the same word and slot under `--check-allocations`
- **THEN** it prints `3` twice and exits with status 0: neither cast is `E4017`

### Requirement: Consuming an Interface Value or a Word Takes a Share
A consuming use of a place of interface type MUST take another reference to the object and leave the place usable, as for a place of class type: no use of an interface value is a move, and `E5001`, `E4017` and `E4037` MUST NOT name one. A parameter and a receiver of interface type MUST be owned by the callee. A value of type `Any` MUST be shared as well ("Any Is Clone, Never Copy, and Shared").

#### Scenario: One listener in three holders
- **WHEN** `interface Listener { fun fire(): Int }`, `class Once(val n: Int) : Listener { override fun fire(): Int = n }`, `class Holder(val first: Listener, var current: Listener)` and `fun call(l: Listener): Int = l.fire()` are declared and `fun main() { val l: Listener = Once(4); val h = Holder(l, l); val xs = listOf(l, h.current); println(call(l) + call(l) + h.first.fire() + xs[1].fire()) }` runs with `--check-allocations`
- **THEN** stdout is `16`, the exit status is 0, and no use of `l` is rejected as a use after a move

#### Scenario: An Any is shared too
- **WHEN** `fun take(x: Any) { println(x) }` and `fun f(x: Any) { take(x); take(x) }` are declared and `f("word")` and `f(4)` run with `--check-allocations`
- **THEN** stdout is `word`, `word`, `4` and `4`, one per line, and the exit status is 0


### Requirement: Values of a Class's Type Parameter Are Shared
A value of a type parameter of a class or interface MUST behave under the ownership rules as an interface value does: `Clone` and never `Copy`, holding no borrow, and a consuming use of a place of its type MUST take another reference and leave the place usable, so `E5001`, `E4017` and `E4037` MUST NOT name one. A property of such a type MUST NOT be lent or guarded ("A Place of Word Type Is Read by Sharing").

#### Scenario: One item in three places
- **WHEN** `class Pet(val id: Int)` and `class Holder<T>(var item: T) { fun twice(): Holder<T> = Holder(item); fun swap(x: T): T { val old = item; item = x; return old } }` are declared and `fun main() { val h = Holder(Pet(1)); val k = h.twice(); val old = h.swap(Pet(2)); println(old.id + h.item.id + k.item.id) }` runs with `--check-allocations`
- **THEN** stdout is `4`, the exit status is 0, and no use of `item` is rejected

### Requirement: A Value Given for a Type Parameter Is Consumed by Its Own Type's Rule
A value given where a class's member, constructor or property declares a type parameter MUST be consumed as a value given for `Any` is: a `Copy` value copied, a class, interface or string value or a word shared, and any other value moved. A value read from such a position MUST be a value of the type the use substitutes, never a borrow into the object.

#### Scenario: A word given twice
- **WHEN** `class Box<T>(val value: T)` is declared and `fun f(a: Any) { val b = Box(a); val c = Box(a); println("${b.value} ${c.value}") }` and `fun g(n: Int, o: Box<Int>) { val b = Box(n); val c = Box(n); val m = o.value; val k = o.value; println(b.value + c.value + m + k) }` are declared and `fun main() { f("a"); g(1, Box(2)) }` runs with `--check-allocations`
- **THEN** stdout is `a a` and `6`, one per line, and the exit status is 0: `a` is shared into each box, as any `Any` given twice is

### Requirement: A Function's Type Parameter Bounded by a Class or an Interface Is Shared
In a generic function, a value of a type parameter bounded by a class or an interface MUST be shared as a value of its bound is: a consuming use of its place MUST take another reference and leave the place usable.

#### Scenario: Showing an entity twice
- **WHEN** `interface Named { fun name(): Int }`, `class Pet(val id: Int) : Named { override fun name(): Int = id }`, `fun show(n: Named): Int = n.name()` and `fun <T : Named> twice(x: T): Int = show(x) + show(x)` are declared and `fun main() { println(twice(Pet(4))) }` runs with `--check-allocations`
- **THEN** stdout is `8`, and the exit status is 0

### Requirement: A Place of Word Type Is Read by Sharing
A by-value read of a place of word type (`Any`, `Any?`, a word type parameter, or the nullable of one) MUST take a share of the word where it is read, a retain for an object and nothing for an immediate, and hold no access to the place afterwards. A write MUST store the new word and then release the old one. `E4017`, `E5001` and `field accessed while borrowed` MUST NOT name a place of word type, and `.clone()` of a word MUST stay accepted, giving the same share.

#### Scenario: A box read and replaced in one template
- **WHEN** `class Box<T>(var value: T) { fun get(): T = value; fun replace(next: T): T { val old = value; value = next; return old } }` is declared and `fun main() { val ints = Box(41); ints.value = ints.get() + 1; println("${ints.value} ${ints.replace(7)} ${ints.get()}") }` runs with `--check-allocations`
- **THEN** stdout is `42 42 7`, as Kotlin prints, and the exit status is 0

#### Scenario: An Any property taken by value
- **WHEN** `class Pet(val id: Int)` and `class Holder(var item: Any) { fun swap(next: Any): Any { val old = item; item = next; return old } }` are declared and `fun main() { val h = Holder("a"); println("${h.swap("b")} ${h.item}"); val p = Holder(Pet(1)); val old = p.swap(Pet(2)); val again = p.item.clone(); println((old as Pet).id + (p.item as Pet).id + (again as Pet).id) }` runs with `--check-allocations`
- **THEN** stdout is `a b` and `5`, one per line, and the exit status is 0: `val old = item` is not `E4017`

#### Scenario: A word captured and used again
- **WHEN** a closure captures `val a: Any = Pet(3)` and its result and `a` are both read (`val f = { a }; println((f() as Pet).id + (a as Pet).id)`), a member of `class Cell<T>(var item: T)` captures `val held = item` in a closure, assigns `item = f()` and returns `held`, and an object expression implementing `interface Source { fun get(): Any }` captures `val a: Any = "x"` and is called before and after `a` is printed, each run with `--check-allocations`
- **THEN** each prints Kotlin's answer (`6`, the cell's sum, `x x x`) and exits with status 0

### Requirement: A Compound Assignment to a Word Property Reads, Combines and Writes
A compound assignment to a property of a type parameter that the receiver's arguments give a type (`box.value += 1` for a `Box<Int>`), own or inherited, MUST read the property, unbox it, combine it with the value, box the result and write it, evaluating the receiver once. `++` and `--` of such a property of type `Byte`, `Short` or `Char` MUST be rejected with `E4044`, not supported yet.

#### Scenario: A compound assignment to a word property
- **WHEN** `class Box<T>(var value: T)`, `open class Counter<T>(var count: T)` and `class Clicks : Counter<Int>(0) { fun click() { count += 1 } }` are declared and a `main` runs `val box = Box(1); box.value += 1; box.value *= 5; box.value++; println(box.value)`, `text.value += "b"` on a `Box("a")`, `long.value -= 3L` on a `Box(2L)`, `make(made).value += 4` where `make` counts its calls, and two clicks, with `--check-allocations`
- **THEN** stdout is `11`, `ab`, `-1`, `1` and `2`, and the exit status is 0: the receiver of `make(made).value += 4` is evaluated once
