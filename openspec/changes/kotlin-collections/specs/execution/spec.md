## ADDED Requirements

### Requirement: Collections Are Freed With Their Last Reference
A collection MUST be destroyed with its last reference, releasing each element it holds once; an element removed, replaced or cleared MUST be released when the collection lets it go, after the collection has finished its change. A program whose collections form no cycle MUST pass `--check-allocations`.

#### Scenario: Lists of strings, objects and lists
- **WHEN** `class Node(val name: String) { val children = mutableListOf<Node>() }` is declared and `fun main() { val root = Node("r" + ""); root.children.add(Node("a" + "")); root.children[0].children.add(Node("b" + "")); val names = mutableListOf("x" + "y", "z" + ""); names[0] = "w" + ""; names.removeAt(1); names.clear(); println(root.children[0].children.size) }` runs with `--check-allocations`
- **THEN** stdout is `1`, every allocation is freed exactly once and the exit status is 0

#### Scenario: A list holding itself is a cycle
- **WHEN** `fun main() { val xs = mutableListOf<Any>(1); xs.add(xs); println(xs) }` runs with `--check-allocations`
- **THEN** stdout is `[1, (this Collection)]` and the leak report names `ArrayList` in a cycle

### Requirement: The Errors of Collections Are Raised
`IndexOutOfBoundsException`, `NoSuchElementException` and `ConcurrentModificationException` MUST be run-time errors of their own kinds, raised and reported as every run-time error is, with their messages (collections, "Index and Element Errors Are Kotlin's"); one raised in an event handler MUST NOT end the app.

#### Scenario: An index error located and reported
- **WHEN** `fun main() { val xs = listOf(1, 2, 3); println(xs[0]); println(xs[3]) }` runs
- **THEN** stdout holds `1`, stderr holds the kind `IndexOutOfBoundsException`, the message `Index 3 out of bounds for length 3` and the location of `xs[3]`, and the exit status is that of an uncaught error

### Requirement: Vararg Calls Run Over Lists
A call MUST pass a vararg a new list of its elements, evaluated left to right in their place among the call's arguments, or a copy of a spread collection, or the shared empty list; every element MUST be released exactly once.

#### Scenario: Summing elements and a spread list
- **WHEN** `fun sum(vararg xs: Int): Int { var total = 0; for (x in xs) total += x; return total }` is declared and `fun main() { val more = listOf(4, 5); println(sum()); println(sum(1, 2, 3)); println(sum(*more)) }` runs with `--check-allocations`
- **THEN** it prints `0`, `6` and `9`, each on its own line, and exits with status 0

#### Scenario: Vararg arguments run in source order
- **WHEN** `fun tag(n: Int): Int { println(n); return n }` and `fun f(a: Int, vararg xs: Int, last: Int = 0): Int = a * 100 + xs.size * 10 + last` are declared and `fun main() { println(f(tag(1), tag(2), tag(3), last = tag(4))); println(f(last = tag(5), tag(6), tag(7))) }` runs
- **THEN** it prints `1`, `2`, `3`, `4`, `124`, `5`, `6`, `7` and `615`, each on its own line

### Requirement: A Million Adds Stay Under Their Target
On a release build, `prism run` of a program that adds a million `Int`s to a `mutableListOf<Int>()` and sums them in a `for` loop MUST take under 20 ms of wall time, startup included, on a developer machine, and at most 12 ms on the reference machine. The benchmark MUST report it and fail on the time only under `PRISM_ASSERT_TIMING=1`.

#### Scenario: A million adds
- **WHEN** `list_timing.rs` runs `prism run` on its program on a release build
- **THEN** it reports the median and 90th percentile against the target, and fails on the time only when `PRISM_ASSERT_TIMING=1` is set

## REMOVED Requirements

### Requirement: Lists Hold Their Elements in Order
**Reason**: The built-in list is replaced by Kotlin's collections (collections, "Collections Are Built by Kotlin's Functions", "Indexing and Membership Call Members").
**Migration**: None.

### Requirement: Mutating Members Keep the Other Elements in Order
**Reason**: `MutableList`'s mutators replace the built-in list's (collections).
**Migration**: `insert(i, e)` becomes `add(i, e)`.

### Requirement: List Indices Are Checked
**Reason**: Index errors are Kotlin's `IndexOutOfBoundsException` ("The Errors of Collections Are Raised").
**Migration**: Messages read `Index <i> out of bounds for length <n>`.

### Requirement: Iterating a List Visits Each Element in Order
**Reason**: Replaced by collections' "For Loops Over Collections".
**Migration**: A loop over `&mut xs` becomes a loop over `xs.indices`.

### Requirement: Lists Compare and Search by Element Equality
**Reason**: Replaced by collections' "Collections Compare, Hash and Print as Kotlin's".
**Migration**: None.

### Requirement: Lists Free Their Elements Exactly Once
**Reason**: Replaced by "Collections Are Freed With Their Last Reference"; a list is shared, so cloning it is `toList()`.
**Migration**: `xs.clone()` becomes `xs.toList()`.

### Requirement: Adding to a List Takes Amortized Constant Time
**Reason**: Replaced by "A Million Adds Stay Under Their Target", over `mutableListOf`.
**Migration**: None.

### Requirement: Vararg Calls Run
**Reason**: Replaced by "Vararg Calls Run Over Lists"; a vararg is read-only and function values are not elements yet.
**Migration**: A body that took elements out of its vararg copies it with `toMutableList()`.
