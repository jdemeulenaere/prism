## ADDED Requirements

### Requirement: The Collection Interfaces Are Kotlin's
The library MUST declare `Iterator<out T>`, `MutableIterator<out T>`, `Iterable<out T>`, `MutableIterable<out T>`, `Collection<out E>`, `MutableCollection<E>`, `List<out E>`, `MutableList<E>`, `Set<out E>`, `MutableSet<E>`, `Map<K, out V>` with `Map.Entry<out K, out V>`, and `MutableMap<K, V>` with `MutableMap.MutableEntry<K, V>`, with Kotlin's supertypes, variance and members, in member files, so their names need no import.

#### Scenario: A read-only list is a list of a wider type
- **WHEN** `fun count(xs: List<Any>): Int = xs.size` and `fun main() { val names: List<String> = listOf("a", "b"); println(count(names)); val all: Collection<Any?> = names; println(all.contains("b")) }` run with `import /prism/collections/list_of` and `import /prism/core`
- **THEN** stdout is `2` and `true`, and the exit status is 0: no import names `List` or `Collection`

#### Scenario: A mutable list is not a list of a wider type
- **WHEN** `fun f(xs: MutableList<String>) { val ys: MutableList<Any> = xs }` is checked
- **THEN** the type checker emits `E4004`: `MutableList<E>` is invariant

### Requirement: The Collection Classes
`/prism/collections/array_list` MUST declare `ArrayList<E> : MutableList<E>`, `/prism/collections/hash_map` `HashMap<K, V> : MutableMap<K, V>` and `LinkedHashMap<K, V>`, and `/prism/collections/hash_set` `HashSet<E> : MutableSet<E>` and `LinkedHashSet<E>`, each a generic class compiled once over words. A map or set MUST iterate its entries in the order their keys were first added; a key removed and added again goes last.

#### Scenario: Insertion order is kept
- **WHEN** `fun main() { val m = mutableMapOf("z" to 1, "a" to 2); m.remove("z"); m["z"] = 3; m["a"] = 4; println(m); val s = mutableSetOf(3, 1, 2); s.remove(3); s.add(3); println(s) }` runs with `--check-allocations`
- **THEN** stdout is `{a=4, z=3}` and `[1, 2, 3]`, as Kotlin 2.1 prints, and the exit status is 0

#### Scenario: One body whatever the elements
- **WHEN** a program uses `ArrayList<Int>`, `ArrayList<String>`, `ArrayList<Todo>` of a class and `ArrayList<List<Int>>`, and `prism dump-clif` lists its functions
- **THEN** there is one body of `ArrayList.add` and one of `ArrayList.get`, in the library's unit

### Requirement: Collections Are Built by Kotlin's Functions
`listOf`, `listOfNotNull`, `emptyList`, `mutableListOf`, `arrayListOf`, `setOf`, `emptySet`, `mutableSetOf`, `hashSetOf`, `linkedSetOf`, `mapOf`, `emptyMap`, `mutableMapOf`, `hashMapOf` and `linkedMapOf` MUST be library functions, each in its file, giving what Kotlin's give: a new collection of the elements in argument order, the empty ones a shared object; `listOf(e)` MUST give a `List` and `mutableListOf` a `MutableList`.

#### Scenario: Building each kind
- **WHEN** `fun main() { val a = listOf(1, 2); val b = mutableListOf<String>(); b.add("x"); val c = setOf(2, 1, 2); val d = mapOf("k" to 1); println("$a $b $c $d ${emptyList<Int>()} ${emptyMap<String, Int>()} ${listOfNotNull(1, null, 3)}") }` runs with `--check-allocations`
- **THEN** stdout is `[1, 2] [x] [2, 1] {k=1} [] {} [1, 3]`, and the exit status is 0

#### Scenario: A read-only list has no add
- **WHEN** `fun f() { val xs = listOf(1); xs.add(2) }` is checked
- **THEN** the type checker emits `E4006` for `add`, with help naming `mutableListOf`

### Requirement: A Collection Is a Shared Object
A collection MUST be an object: every consuming use of a place holding one MUST share it, a read of an element MUST share or copy it out, and none of `E4017`, `E5001`, `E5003` to `E5006`, `E4018` or `E4037` MUST name a collection or an element. A `MutableList` in a `val` MUST be changeable, and a change MUST be seen through every reference to it.

#### Scenario: A list used twice and an element read twice
- **WHEN** `class Todo(val title: String) { var done: Boolean = false }` and `fun take(xs: List<Todo>): Int = xs.size` are declared and `fun main() { val todos = mutableListOf(Todo("a")); val view: List<Todo> = todos; println(take(todos) + take(todos)); val first = todos[0]; first.done = true; todos.add(Todo("b")); println("${view.size} ${view[0].done} ${todos[0] === first}") }` runs with `--check-allocations`
- **THEN** stdout is `2` and `2 true true`, and the exit status is 0

### Requirement: Elements Have a Word Form
The element types of a collection MUST be those `generic-classes` allows as type arguments: numbers, `Char`, `Boolean`, `String`, classes, interfaces, `Any`, collections and nullables of them. A struct, an enum, a function type or `Unit` as an element, written or inferred, MUST be `E4048`, with help naming what to write instead and what lifts the rule.

#### Scenario: Elements without a word form rejected
- **WHEN** `struct Point(val x: Int)`, `enum Filter { All, Done }` and `fun f() { val a = listOf(Point(1)); val b: List<Filter> = listOf(); val c = listOf({ println("x") }) }` are checked
- **THEN** the type checker emits `E4048` for each: for `Point` with help to declare it as a class, for `Filter` naming `data-enum-sealed`, and for the function type naming `shared-function-values`

#### Scenario: Collections of collections
- **WHEN** `fun main() { val grid = listOf(mutableListOf(1), mutableListOf<Int>()); grid[1].add(2); grid[0][0] = 3; println(grid); println(grid[0][0] + grid[1][0]) }` runs with `--check-allocations`
- **THEN** stdout is `[[3], [2]]` and `5`, and the exit status is 0

### Requirement: Indexing and Membership Call Members
`xs[i]` on a collection MUST call its `get` member, `xs[i] = v` its `set` member, `xs[i] op= v` both with `xs` and `i` evaluated once, `m[k]` on a map `get`, `m[k] = v` on a mutable map `put`, and `x in c` `contains` (`containsKey` for a map's keys through `c.keys`). The result of `xs[i]` MUST be a value: writing a property of it writes the element object.

#### Scenario: Reading and writing by index
- **WHEN** `fun main() { val xs = mutableListOf(1, 2, 3); xs[0] = 9; xs[1] += 10; val m = mutableMapOf<String, Int>(); m["a"] = 1; m["a"] = m.getValue("a") + 1; println("$xs ${m["a"]} ${m["b"]} ${2 in xs} ${"a" in m.keys}") }` runs with `--check-allocations`
- **THEN** stdout is `[9, 12, 3] 2 null false true`, and the exit status is 0

### Requirement: For Loops Over Collections
`for (x in c)` over a collection MUST visit its elements in its iteration order, binding each to a fresh `val` that holds the element (a share of an object), through `iterator()`, `hasNext()` and `next()`. A loop over an `ArrayList`, reached through any type, MUST give the results of that protocol, the errors of a concurrent change included, and MUST allocate nothing.

#### Scenario: Iterating each kind
- **WHEN** `fun main() { for (x in listOf(1, 2)) print(x); for (s in setOf("a", "b")) print(s); val m = mapOf("k" to 1); for (k in m.keys) print(k); for (v in m.values) print(v); for (e in m.entries) print("${e.key}=${e.value}"); println() }` runs with `--check-allocations`
- **THEN** stdout is `12abk1k=1`, and the exit status is 0

#### Scenario: A loop over a list allocates nothing
- **WHEN** `crates/prism-cli/tests/collection_timing.rs` counts the allocations of a loop over a 1,000-element `ArrayList` reached as `List<Int>`, `Collection<Int>`, `Iterable<Int>` and `ArrayList<Int>`
- **THEN** each loop allocates nothing, and a loop over a `LinkedHashSet` allocates its iterator once

### Requirement: Changing a Collection While Iterating It Raises
A structural change (an element added or removed, a new key, `clear`) of a collection during a loop or an iterator over it MUST raise `ConcurrentModificationException` at the iterator's next `next()`, as Kotlin's `ArrayList` and `LinkedHashMap` do; `set` of an element, replacing a map value and adding an element a set holds MUST NOT. `hasNext()` MUST answer as Kotlin's does.

#### Scenario: The cases Kotlin answers
- **WHEN** each runs as a program: an `add` in a `for` over `mutableListOf(1, 2, 3)` at 1; a `remove` of 2; a `remove` of 3; `xs[0] = x` for each `x`; `clear()`; a new key put in a `for` over a map's `keys`; an existing key replaced; a set given an element it holds; `forEach { xs.add(it) }`
- **THEN** they raise `ConcurrentModificationException`, end with `[1, 3]`, raise, end with `[3, 2, 3]`, raise, raise, end with the new value, end unchanged and raise, as Kotlin 2.1

#### Scenario: A raise in an event handler is recovered
- **WHEN** a headless app's button handler adds to the list it iterates, the script clicks it twice and dumps
- **THEN** each click reports `ConcurrentModificationException` with its location and `uncaught in an event handler`, the app keeps running, and the dump shows the screen

### Requirement: Collections Compare, Hash and Print as Kotlin's
`==` MUST compare lists element by element and in order, sets and maps by contents, a list never equal to a set; `hashCode()` and `toString()` MUST give Kotlin's: `31 * h + hash` from 1 for a list, the sum for a set, the sum of `key xor value` for a map, `[a, b]`, `{k=v}`, `(this Collection)` and `(this Map)` for a collection holding itself.

#### Scenario: Kotlin's answers
- **WHEN** a program prints `listOf(1, 2, 3) == mutableListOf(1, 2, 3)`, `listOf(1, 2, 3) == setOf(1, 2, 3)`, `setOf(1, 2, 3) == setOf(3, 2, 1)`, `mapOf("a" to 1, "b" to 2) == mapOf("b" to 2, "a" to 1)`, the hashes of `listOf(1, 2, 3)`, `setOf(1, 2, 3)` and `mapOf("a" to 1)`, `listOf(listOf(1), listOf<Int>())`, `listOf("a", null)` and a list holding itself after `1`
- **THEN** it prints `true`, `false`, `true`, `true`, `30817`, `6`, `96`, `[[1], []]`, `[a, null]` and `[1, (this Collection)]`, as Kotlin 2.1

#### Scenario: Elements compare by their equals
- **WHEN** `class Id(val n: Int) { override fun equals(other: Any?): Boolean = other is Id && other.n == n; override fun hashCode(): Int = n }` is declared and a program prints `listOf(Id(1)) == listOf(Id(1))`, `setOf(Id(1), Id(1)).size`, `listOf(Double.NaN) == listOf(Double.NaN)` and `listOf(0.0) == listOf(-0.0)`
- **THEN** it prints `true`, `1`, `true` and `false`

### Requirement: Index and Element Errors Are Kotlin's
An index outside the list MUST raise `IndexOutOfBoundsException` with the message `Index <i> out of bounds for length <n>`, before the list changes; `first`, `last`, `min` and `max` of an empty collection `NoSuchElementException` with `List is empty.` or `Collection is empty.`, `first { }` with no match `Collection contains no element matching the predicate.`, and `getValue` of a missing key `Key <k> is missing in the map.`

#### Scenario: Errors and their messages
- **WHEN** programs run `listOf(1)[3]`, `mutableListOf(1).removeAt(-1)`, `emptyList<Int>().first()`, `listOf(1).first { it > 5 }` and `mapOf("a" to 1).getValue("b")`
- **THEN** each reports its error kind and message, located at the call, and exits with the status of an uncaught error

### Requirement: The Collection Operators
The library MUST declare Kotlin's operators of D8 of `kotlin-collections` as generic extension functions on `Iterable`, `Collection`, `List`, `MutableList`, `Map` and `MutableMap`, one file each or one per family, taking lambdas of plain function types, visiting elements in iteration order, giving new collections and leaving their receiver unchanged unless they are mutators.

#### Scenario: A chain of operators
- **WHEN** `class P(val name: String, val n: Int)` is declared and `fun main() { val ps = listOf(P("b", 1), P("a", 1), P("c", 0), P("d", 1)); println(ps.sortedBy { it.n }.map { it.name }); println(ps.filter { it.n == 1 }.joinToString("-") { it.name }); println(ps.groupBy { it.n }.mapValues { it.value.size }); println(ps.sumOf { it.n }) }` runs with `--check-allocations`
- **THEN** stdout is `[c, b, a, d]`, `b-a-d`, `{1=3, 0=1}` and `3`, as Kotlin 2.1 (`sortedBy` is stable), and the exit status is 0

#### Scenario: Finding elements
- **WHEN** a program imports `/prism/collections/first`, `last`, `single`, `element_at`, `find` and `index_of_first` and prints `first`, `firstOrNull`, `last`, `lastOrNull`, `single` and `singleOrNull` (each with and without a predicate), `getOrNull`, `getOrElse`, `elementAt`, `elementAtOrNull`, `elementAtOrElse`, `find`, `findLast`, `indexOfLast`, `indexOf` and `lastIndexOf` of a list, a set and an empty list, and the elements a list's `last { }` tried
- **THEN** each line is what Kotlin 2.1 prints, a list's `last { }` trying its elements from the end; an empty collection's `first()` raises `NoSuchElementException: List is empty.` for a list and `Collection is empty.` for a set, no match `Collection contains no element matching the predicate.` (`List contains ...` for a list's `last`), two elements' `single()` `IllegalArgumentException: List has more than one element.`, and a set's `elementAt` past its end `IndexOutOfBoundsException: Collection doesn't contain element at index 5.`, each at the caller's line

#### Scenario: Transforming elements
- **WHEN** a program prints `map`, `mapIndexed`, `mapNotNull`, `mapIndexedNotNull`, `filterNot`, `filterIndexed`, `filterNotNull`, `flatMap` (a lambda giving a list), `flatten` of a list of lists, `zip` (with and without a transform), `unzip`, `zipWithNext` (with and without a transform, and of an empty list), a `for ((index, value) in words.withIndex())` loop, `reversed()` of a list, a set and an empty list, and the receiver after them
- **THEN** each line is what Kotlin 2.1 prints and the receiver is unchanged

#### Scenario: Slicing elements
- **WHEN** a program prints `take`, `takeWhile`, `takeLast`, `takeLastWhile`, `drop`, `dropWhile`, `dropLast` and `dropLastWhile` with counts of zero, within and past the size, of an empty list too, then `chunked` (with and without a transform), `windowed` with a step, with `partialWindows` and with a transform, of a list and a set
- **THEN** each line is what Kotlin 2.1 prints; a negative count raises `IllegalArgumentException: Requested element count -1 is less than zero.`, `chunked(0)` `size 0 must be greater than zero.` and `windowed(0, 2)` `Both size 0 and step 2 must be greater than zero.`, at the caller's line

#### Scenario: Grouping elements
- **WHEN** a program prints `groupBy` (with and without a value transform), `partition`, `associate`, `associateBy` (with and without a value transform), `associateWith`, `distinct`, `distinctBy`, `toSet`, `toMutableSet` and one added to, `toMap` of pairs with a repeated key, a map's `toList` and `toMutableMap`, and a set compared with a list's `toSet()`
- **THEN** each line is what Kotlin 2.1 prints, keys in the order they first appear and a later value of a key replacing an earlier one

#### Scenario: Folding elements
- **WHEN** a program prints `reduce`, `reduceIndexed`, `reduceOrNull` (of an empty list too), `reduceRight`, `fold`, `foldIndexed`, `foldRight`, and `joinToString` with each of Kotlin's parameters (`separator`, `prefix`, `postfix`, `limit`, `truncated`, `transform`) by position and by name, of `null` elements, `Double`s and an empty list
- **THEN** each line is what Kotlin 2.1 prints; `reduce` of an empty collection raises `UnsupportedOperationException: Empty collection can't be reduced.` (`Empty list can't be reduced.` for `reduceRight`)

#### Scenario: Operators on maps
- **WHEN** a program loops `for ((name, age) in ages)` and `for (entry in ages)` over a `mutableMapOf`, destructures an entry, and prints `getOrPut` of a present and a missing key, `getOrElse`, `getValue`, `getOrDefault`, `containsValue`, `mapValues`, `mapKeys`, `filter`, `filterNot`, `filterKeys`, `filterValues`, `map`, `forEach` with an entry, with a key and a value and with a destructured entry, a map of lists grown by `getOrPut`, and `getOrPut` of a key whose value is `null`
- **THEN** each line is what Kotlin 2.1 prints, in insertion order; `getValue` of a missing key raises `NoSuchElementException: Key b is missing in the map.`

#### Scenario: Adding and removing elements
- **WHEN** a program prints `+` and `-` of an element and of a collection on a list and on a set, `total += 2` on a `var` of a `List`, and `removeAll`, `retainAll` and `removeIf` with a predicate on a mutable list and a mutable set
- **THEN** each line is what Kotlin 2.1 prints: a set's `+` and `-` give a set, `-` of an element removes its first occurrence, and each mutator answers whether it removed anything

#### Scenario: Ordering elements
- **WHEN** a program prints `sorted` and `sortedDescending` of `Int`s, `String`s, `Double`s (with `-0.0`), `Char`s, `Long`s and a class implementing `Comparable`, `sortedBy`, `sortedByDescending` and `sortedWith` of a list of objects with equal keys, a mutable list sorted in place by `sort`, `sortDescending`, `sortBy`, `sortByDescending` and `sortWith`, and `min`, `max`, `minOrNull`, `maxOrNull` (with a `NaN`), `minBy`, `maxBy`, `minByOrNull`, `maxByOrNull`, `minOf` and `maxOf`
- **THEN** each line is what Kotlin 2.1 prints: the sorts are stable, `NaN` is the least and the greatest of `Double`s; `min()` of an empty list raises `NoSuchElementException`. Until task 3.5 makes the scalars `Comparable` to the checker, these take elements of any type and compare them by their natural order when they run, a class that is not comparable raising a class-cast error to `Comparable` where Kotlin rejects the call

#### Scenario: Counting and summing
- **WHEN** a program prints `count()`, `any()` and `none()` without a predicate of a list, a set and an empty list, `sum()` and `average()` of `Int`s (an empty list's, and a sum past `Int`'s range), and `toList()` of `0..4`, `0..<3`, `3..1` and a list's `indices`
- **THEN** each line is what Kotlin 2.1 prints; the sum wraps, and an empty list's average is `NaN`

#### Scenario: A filtered list leaves its source
- **WHEN** `fun main() { val names = listOf("a", "bb", "c"); val short = names.filter { it.length == 1 }; println("$names $short") }` runs
- **THEN** stdout is `[a, bb, c] [a, c]`

### Requirement: Pairs
`/prism/core/pair` MUST declare `Pair<out A, out B>` with `first` and `second`, equal by both parts, hashed as `31 * first + second`, printed `(a, b)`, and `to`: `a to b` MUST give `Pair(a, b)` and need that import, its error naming it.

#### Scenario: Pairs in a map
- **WHEN** `fun main() { val p = "a" to 1; println("$p ${p.hashCode()} ${p == Pair("a", 1)}"); println(mapOf(p, "b" to 2).toList()) }` runs with `--check-allocations`, importing `/prism/core/pair`
- **THEN** stdout is `(a, 1) 3008 true` and `[(a, 1), (b, 2)]`, and the exit status is 0

### Requirement: Collections Cost What Their Bounds Say
`crates/prism-cli/tests/collection_timing.rs`, ignored by default, MUST measure on a release build: `add`, `xs[i]` through `List<Int>`, `for` over an `ArrayList` and over a set, `map` and `filter`, map `get` and `put` of `String` and `Int` keys against Rust's `HashMap`, and MUST fail under `PRISM_ASSERT_TIMING=1` past the bounds of D20 of `kotlin-collections`.

#### Scenario: The benchmark reports its figures
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test collection_timing -- --ignored --nocapture` runs on the reference machine
- **THEN** it prints each figure with its bound and passes

### Requirement: Scenarios Written Before Lists Were Shared
A scenario of these specifications written for the built-in single-owner `List<T>` MUST be read with the list a shared object: a rejection for moving, borrowing or cloning a list or an element reads as accepted, `var xs = listOf()` changed later as `val xs = mutableListOf()`, `&T` loop variables as values, `insert` as `add(i, e)`, and member calls of `/prism/collections/list` as the interfaces'. Its fixture keeps its name and pins Kotlin's output.

#### Scenario: A scenario about a moved list
- **WHEN** the scenario "Arguments are moved into the list" said `println(s)` after `listOf(s, "b")` is `E5001`, and "Iterating mutably" wrote `for (x in &mut xs) { *x += 1 }`
- **THEN** the first's fixture runs and prints `s`, and the second's iterates the indices, `xs[i] += 1`, and prints the list

## REMOVED Requirements

### Requirement: The List Type
**Reason**: `List<T>` is the library interface `List<out E>` ("The Collection Interfaces Are Kotlin's"): covariant, and an object.
**Migration**: Programs that relied on invariance accept more; a borrow as an element is `E4048`.

### Requirement: The Name List Is Built In
**Reason**: `List` is the member file's interface, a built-in name like `Any`.
**Migration**: A declaration named `List` clashes with it by the ordinary rule of names.

### Requirement: Lists Are Built With listOf
**Reason**: Replaced by "Collections Are Built by Kotlin's Functions"; arguments are shared, not moved.
**Migration**: Read old scenarios through "Scenarios Written Before Lists Were Shared".

### Requirement: List Markers
**Reason**: A collection is an object: `Clone`, never `Copy`, shared at every use; `clone()` of a list is gone.
**Migration**: Write `toList()` for a copy.

### Requirement: List Members Are Typed as Extensions
**Reason**: The members are the interfaces' members.
**Migration**: None: `size`, `isEmpty()`, `contains` and `indexOf` keep their names.

### Requirement: Mutating Members
**Reason**: The mutators are `MutableList`'s (`add`, `add(index, element)`, `removeAt`, `remove`, `clear`); `removeLast` and `reverse` are Kotlin's extensions.
**Migration**: `insert(i, e)` becomes `add(i, e)`; a list that changes is a `MutableList`.

### Requirement: Size and Indices Are Read Without Parentheses
**Reason**: `size` is `Collection`'s property and `indices` an extension property, as in Kotlin.
**Migration**: None.

### Requirement: List Members Take Precedence Over Extensions
**Reason**: Members of the interfaces take precedence over extensions by the ordinary rule of members.
**Migration**: None.

### Requirement: Extensions on Lists
**Reason**: An extension on `List<T>` is an extension on an interface, as any.
**Migration**: None.

### Requirement: Elements Are Places
**Reason**: `xs[i]` calls `get` and is a value ("Indexing and Membership Call Members").
**Migration**: `&xs[i]` and `&mut xs[i]` are rejected; read the element into a `val`.

### Requirement: Elements Are Not Moved Out
**Reason**: Elements are shared out ("A Collection Is a Shared Object").
**Migration**: Drop the `.clone()`.

### Requirement: Writing Elements Needs a Mutable List
**Reason**: Writing calls `set` of a `MutableList`, through any reference.
**Migration**: Declare the list a `MutableList`.

### Requirement: For Loops Over Lists
**Reason**: Replaced by "For Loops Over Collections".
**Migration**: `for (x in &mut xs)` becomes a loop over `xs.indices`.

### Requirement: Loop Variables Borrow Elements
**Reason**: The loop variable holds the element ("For Loops Over Collections").
**Migration**: Write through the element's properties or by index.

### Requirement: Lists Are Borrowed for Their Loop
**Reason**: A change during a loop raises at run time ("Changing a Collection While Iterating It Raises").
**Migration**: Programs rejected with `E5003` run and raise as in Kotlin.

### Requirement: Element Borrows Borrow the List
**Reason**: Elements are not borrowed.
**Migration**: None.

### Requirement: Elements of One List Overlap
**Reason**: Elements are not borrowed.
**Migration**: None.

### Requirement: Lists Compare Their Elements
**Reason**: Replaced by "Collections Compare, Hash and Print as Kotlin's"; elements of a type parameter compare as words.
**Migration**: None.

### Requirement: Lists Are Matched as Values
**Reason**: A list in a `when` is an object compared with `==` by its `equals`, as any.
**Migration**: None.

### Requirement: Elements Are Stored Values
**Reason**: Elements are words ("Elements Have a Word Form"); function values wait for `shared-function-values`.
**Migration**: A list of function values is `E4048` until then.

### Requirement: Higher-Order Helpers
**Reason**: Replaced by "The Collection Operators", whose lambdas take `(T) -> R`.
**Migration**: Write lambdas over values, not borrows.

### Requirement: Visiting Helpers
**Reason**: Replaced by "The Collection Operators".
**Migration**: None.

### Requirement: Testing Helpers
**Reason**: Replaced by "The Collection Operators".
**Migration**: None.

### Requirement: Mapping and Folding Helpers
**Reason**: Replaced by "The Collection Operators".
**Migration**: None.

### Requirement: Filtering Consumes the List
**Reason**: `filter` builds a new list and leaves its receiver ("The Collection Operators").
**Migration**: The receiver stays usable.

### Requirement: Lists Answer Membership Tests
**Reason**: Replaced by "Indexing and Membership Call Members".
**Migration**: None.
