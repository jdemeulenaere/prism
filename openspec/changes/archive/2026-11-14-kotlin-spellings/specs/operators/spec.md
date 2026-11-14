# Spec Delta: operators

## MODIFIED Requirements

### Requirement: For Loops Over a Cursor
`for (x in y)` over a type other than `Range` and `List` MUST use the cursor protocol: `iterator()` (shared) returns a cursor of a type `K` holding no reference outside function types; the loop runs while `hasNext(cursor: &K): Bool` (shared) is true, binding `next(cursor: &mut K)`'s result to `x` each time. `y` MUST be evaluated once and borrowed for the whole loop, as a list is.

#### Scenario: Iterating a custom collection
- **WHEN** `struct Item { val name: String }`, `struct Bag { var items: List<Item> }`, `operator fun Bag.iterator(): Int = 0`, `operator fun Bag.hasNext(cursor: &Int): Bool = cursor < items.size` and `operator fun Bag.next(cursor: &mut Int): &Item { val i: Int = cursor; *cursor = i + 1; return &items[i] }` are declared and `fun f(b: &Bag) { for (item in b) { if (item.name == "stop") break; println(item.name) } }` is checked
- **THEN** the file typechecks, `item` has type `&Item`, and `b` is borrowed for the loop

#### Scenario: Changing a collection while iterating it rejected
- **WHEN** the same `Bag` protocol and `mut fun Bag.add(item: Item) { items.add(item) }` are declared and `fun f() { var b = Bag(listOf()); for (item in b) { b.add(Item("x")) } }` is checked
- **THEN** the borrow checker emits `E5003` at `b.add(...)`, labelling the loop's borrow of `b`

#### Scenario: Cursor protocol shapes rejected
- **WHEN** a file declares `operator fun Bag.iterator(): &Item`, `operator fun Bag.hasNext(cursor: Int): Bool`, `operator mut fun Bag.iterator(): Int` and `operator fun Bag.next(cursor: &Int): &Item`
- **THEN** the type checker emits `E4035` for each

#### Scenario: A missing part of the protocol
- **WHEN** `struct Bag { var items: List<Int> }` and `operator fun Bag.iterator(): Int = 0` are declared and `fun f(b: &Bag) { for (x in b) {} }` is checked
- **THEN** the type checker emits `E4002` at `b`, saying that iterating a `Bag` needs `operator fun Bag.hasNext(cursor: &Int): Boolean` and `operator fun Bag.next(cursor: &mut Int)`
