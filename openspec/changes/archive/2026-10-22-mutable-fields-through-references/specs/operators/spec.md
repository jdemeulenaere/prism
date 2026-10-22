## ADDED Requirements

### Requirement: A Var Field of an Indexed Element Is Written Through the get Its Place Allows
A write or mutable borrow of a `var` field of `a[...]` MUST call the `mut` `get` when the indexed value is a mutable place, so that a write through `&mut` stays exclusive, and the shared one otherwise, since a `var` field is writable through any path (references, "Var Fields Are Writable Through Any Path").

#### Scenario: A var field of an element written through a shared get
- **WHEN** `struct Item { val name: String, var count: Int }`, `struct Bag { var items: List<Item> }` and `operator fun Bag.get(index: Int): &Item = &items[index]` are declared and `fun f(b: &Bag) { b[0].count = 1; b[0].count += 1 }` and `fun main() { val bag = Bag(listOf(Item("a", 0))); f(bag); println(bag.items[0].count) }` run with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0: each write calls the shared `get`

## MODIFIED Requirements

### Requirement: Mutable Index Positions Call the Mutable get
A type MAY declare two `get` functions of one receiver type constructor and context, a shared one and a `mut` one returning `&mut E`, the only extensions besides `next` that may differ by receiver mode alone. Where a `List` element would need a mutable list (`&mut a[i]`, a `mut fun` receiver, an assignment without `set`), `a[...]` MUST call the `mut` one; with none, it MUST be `E4003`, naming it.

#### Scenario: Writing through the mutable get
- **WHEN** `struct Item { val name: String, var count: Int }`, `struct Bag { var items: List<Item> }`, `operator fun Bag.get(index: Int): &Item = &items[index]`, `operator mut fun Bag.get(index: Int): &mut Item = &mut items[index]` and `mut fun Item.reset() { count = 0 }` are declared and `fun f(b: &mut Bag) { b[0].count += 1; b[1].reset(); val m: &mut Item = &mut b[0]; m.count = 2; b[0] = Item("z", 0) }` is checked
- **THEN** the file typechecks: each statement calls the `mut` `get`, and the assignment drops the old element and moves the new one in

#### Scenario: No mutable get
- **WHEN** `struct Bag { var items: List<Item> }` and only `operator fun Bag.get(index: Int): &Item = &items[index]` are declared and `fun f(b: &mut Bag) { b[0].count = 1; val m: &mut Item = &mut b[0] }` is checked
- **THEN** the type checker accepts the write of the `var` field `count`, through the shared `get`, and emits `E4003` for `&mut b[0]`, with help suggesting `operator mut fun Bag.get(index: Int): &mut Item`

#### Scenario: Mutable get shapes
- **WHEN** a file declares `operator mut fun Bag.get(index: Int): &Item` and `operator consuming fun Bag.get(index: Int): Item`
- **THEN** the type checker emits `E4035` for each: a `mut` `get` returns `&mut E`, and `get` has a shared or `mut` receiver

### Requirement: Loop Variables Are What next Returns
The loop variable MUST be a fresh immutable binding of `next`'s result type in each iteration: a `&E` borrows an element, a value is owned and dropped at the end of the iteration. Iterating a `&mut` iterable (`for (x in &mut y)`, or `y` of a `&mut` type, as for lists) MUST call a `mut` `next` returning `&mut E`, a second `next` of the receiver; with none, a written `&mut y` MUST be `E4003`, naming it, and a `y` of a `&mut` type iterates shared. The cursor MUST be dropped when the loop ends.

#### Scenario: Iterating mutably through a mutable next
- **WHEN** the `Bag` protocol above also declares `operator mut fun Bag.next(cursor: &mut Int): &mut Item { val i: Int = cursor; *cursor = i + 1; return &mut items[i] }` with `struct Item { var name: String }`, and `fun f(b: &mut Bag) { for (item in b) { *item = Item("x") } }`, `fun g() { var b = Bag(listOf()); for (item in b) { *item = Item("x") } }` and `fun h() { var b = Bag(listOf()); for (item in &mut b) { *item = Item("x") } }` are checked
- **THEN** the type checker accepts `f` and `h`, which iterate a `&mut Bag` as a list loop iterates a `&mut List<T>`, so `item` has type `&mut Item`, and emits `E4003` for `g`, whose `item` is a shared borrow, with help suggesting `for (item in &mut b)`; writing the `var` field `item.name` would be accepted in all three, through any reference

#### Scenario: Values produced by next
- **WHEN** `struct Countdown : Copy { val from: Int }`, `operator fun Countdown.iterator(): Int = from`, `operator fun Countdown.hasNext(cursor: &Int): Bool = cursor > 0` and `operator fun Countdown.next(cursor: &mut Int): String { val n: Int = cursor; *cursor = n - 1; return n.toString() }` are declared and `fun f() { for (s in Countdown(3)) println(s) }` is checked
- **THEN** the file typechecks, `s` has type `String`, and each `s` is dropped at the end of its iteration
