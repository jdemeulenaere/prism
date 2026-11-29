## ADDED Requirements

### Requirement: A Vararg Parameter Is a Read-Only List
A parameter declared `vararg name: E` MUST have type `List<E>` in the function's body. The caller MUST build a new `ArrayList` holding exactly its arguments in order, or pass the shared empty list for none. Its element type MUST have a word form (collections, "Elements Have a Word Form"), else `E4048` at the declaration.

#### Scenario: The body sees a list
- **WHEN** `fun sum(vararg xs: Int): Int { var total = 0; for (x in xs) total += x; return total + xs.size }` and `fun main() { println(sum(1, 2, 3)); println(sum()) }` run with `--check-allocations`
- **THEN** stdout is `9` and `0`, and the exit status is 0

#### Scenario: A vararg of structs rejected
- **WHEN** `struct P(val x: Int)` and `fun show(vararg ps: P) {}` are checked
- **THEN** the type checker emits `E4048` at `P`, with help to declare `P` as a class

### Requirement: A Spread Copies Its Collection
A spread argument `*e` MUST accept any `Collection<E>` for a vararg of `E` and pass a new list holding its elements, so the callee never shares the caller's collection. It MUST be the vararg's only argument, and a named vararg argument MUST be a spread; a spread mixed with elements or another spread, or for a parameter that is not a vararg, MUST be `E4004`.

#### Scenario: A spread list is copied
- **WHEN** `fun <T> keep(vararg xs: T): List<T> = xs` is declared and `fun main() { val source = mutableListOf(1, 2); val kept = keep(*source); source.add(3); println("$kept $source ${listOf(*setOf(4, 5))}") }` runs with `--check-allocations`
- **THEN** stdout is `[1, 2] [1, 2, 3] [4, 5]`, and the exit status is 0

#### Scenario: Spread forms rejected
- **WHEN** `fun sum(vararg xs: Int): Int = xs.size` and `fun g(n: Int) {}` are declared and `fun f(a: List<Int>, b: List<Int>) { sum(1, *a); sum(*a, *b); sum(xs = 1); g(*a) }` is checked
- **THEN** the type checker emits `E4004` for each of the four calls

## REMOVED Requirements

### Requirement: A Vararg Parameter Is an Owned List
**Reason**: A vararg is a read-only `List<E>`, an object ("A Vararg Parameter Is a Read-Only List").
**Migration**: A body that changed its vararg copies it first: `val list = xs.toMutableList()`.

### Requirement: Spread Arguments Pass a Whole List
**Reason**: A spread copies any collection ("A Spread Copies Its Collection").
**Migration**: None: the call compiles; a callee that kept its vararg no longer sees the caller's later changes.

### Requirement: Elements Are Stored List Values
**Reason**: Elements are words; function values as elements wait for `shared-function-values` (`E4048`).
**Migration**: A vararg of function values waits for `shared-function-values`.
