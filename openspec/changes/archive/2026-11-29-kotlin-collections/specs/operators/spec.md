## ADDED Requirements

### Requirement: Indexing and Iteration Operators May Be Members
`get`, `set` and `iterator` MAY be `operator` members of classes and interfaces, as `compareTo` and `contains` may: `a[i, ...]` MUST call a member `get` before any extension, `a[...] = v` a member `set`, `a[...] op= v` `get` then `set` with `a` and each index evaluated once. The result of `a[...]` MUST be a value. An override of an operator member MUST be an operator without writing it.

#### Scenario: A grid indexed by members
- **WHEN** `class Grid(val width: Int) { private val cells = mutableListOf(0, 0, 0, 0); operator fun get(x: Int, y: Int): Int = cells[y * width + x]; operator fun set(x: Int, y: Int, v: Int) { cells[y * width + x] = v } }` is declared and `fun main() { val g = Grid(2); g[1, 0] = 5; g[1, 0] += 2; println(g[1, 0]) }` runs with `--check-allocations`
- **THEN** stdout is `7`, and the exit status is 0

#### Scenario: A member get of another shape
- **WHEN** a class declares `operator fun get(): Int = 0`
- **THEN** the type checker emits `E4035`, saying that `get` takes at least one index

### Requirement: For Loops Over Kotlin's Iteration Protocol
`for (x in y)` MUST call `y.iterator()`, an `operator` member or extension, once, then `hasNext()` before each iteration and `next()` for each element, each an `operator` member or extension of the iterator's type; the variable MUST be `next()`'s result. A type with both this protocol and the cursor protocol MUST be iterated by this one. A missing or non-`operator` part MUST be `E4002` naming it.

#### Scenario: A class that counts down
- **WHEN** `class Countdown(val from: Int) { operator fun iterator(): Iterator<Int> = Down(from) }` and `class Down(var n: Int) : Iterator<Int> { override fun hasNext(): Boolean = n > 0; override fun next(): Int { n -= 1; return n + 1 } }` are declared and `fun main() { for (i in Countdown(3)) print(i); println() }` runs with `--check-allocations`
- **THEN** stdout is `321`, and the exit status is 0

#### Scenario: An iterator without operator rejected
- **WHEN** `class Bag { fun iterator(): Iterator<Int> = listOf(1).iterator() }` is declared and `fun f(b: Bag) { for (x in b) {} }` is checked
- **THEN** the type checker emits `E4002` at `b`, saying that `iterator` must be marked `operator`
