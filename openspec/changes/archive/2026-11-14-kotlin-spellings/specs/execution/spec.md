# Spec Delta: execution

## ADDED Requirements

### Requirement: Increments and Decrements Run as in Kotlin
`x++` and `x--` MUST leave `x` one more or one less and give the value it had; `++x` and `--x` MUST give its new value. The target's place and its indices MUST be evaluated once, whether the target is a local, a field, a list element, an element written through `set`, or a property written through its setter. A postfix operator MUST read its target once: a property's getter, or the `get` of an element written through `set`, runs once.

#### Scenario: Postfix and prefix values
- **WHEN** `fun main() { var id = 0; val a = id++; val b = id++; val c = ++id; var d = 1.5; val e = d--; println("$a $b $c $id"); println("$e $d ${--d}"); var n = 3; while (n-- > 0) print(n); println("") }` runs
- **THEN** stdout is `0 1 3 3`, `1.5 0.5 -0.5` and `210`

#### Scenario: Increments of fields, elements and properties
- **WHEN** `struct Counter { var count: Int }`, `var Counter.twice: Int get() = count * 2 set(value) { count = value / 2 }`, `struct Row { var cells: List<Int> }` with `get` and `set` operators over `cells`, and `fun main()` runs `val c = Counter(1); c.count++; ++c.count; c.twice++; var xs = listOf(1, 2); xs[0]++; val old = xs[1]--; val row = Row(listOf(5)); row[0]++; val seen = row[0]++` and prints `c.count`, `xs`'s elements, `old`, `row[0]` and `seen`
- **THEN** stdout shows `c.count` as `3` (`c.twice++` writes `7`, which the setter halves), the list as `2 1`, `old` as `2`, `row[0]` as `7` and `seen` as `6`, and the exit status is 0 under `--check-allocations`

#### Scenario: An index is evaluated once
- **WHEN** `fun next(): Int { println("next"); return 0 }` is declared and `fun main() { var xs = listOf(10); xs[next()]++; val old = xs[next()]++; println("$old ${xs[0]}") }` runs
- **THEN** stdout is `next`, `next` and `11 12`: each increment calls `next` once

#### Scenario: A postfix increment reads its target once
- **WHEN** `struct Counter { var count: Int }`, `var Counter.twice: Int get() { println("get"); return count * 2 } set(value) { println("set $value"); count = value / 2 }`, `struct Row { var cells: List<Int> }` with `get` and `set` operators over `cells` that print `get` and `set` with their value, and `fun main()` runs `val c = Counter(1); val a = c.twice++; val row = Row(listOf(5)); val b = row[0]++; val d = ++c.twice` and prints `a`, `b` and `d`
- **THEN** stdout is `get`, `set 3`, `get`, `set 6`, then `get`, `set 3` and `get` for the prefix operator, which reads its target again for its value, and `2 5 2`

### Requirement: Constants Run as Top-Level Values
A `const val` MUST run as the top-level `val` it is: initialized on its first read, read through its storage by every file that reads it, and nothing of it compiled into its readers.

#### Scenario: Constants read across files
- **WHEN** `app/config.prism` declares `public const val Limit: Int = 30`, `public const val Title: String = "Feed"` and `public const val Wide: Boolean = Limit > 20`, and `app/main.prism` imports `/app/config`, declares `private const val Half = Limit / 2` and prints `Title`, `Limit`, `Half` and `Wide`
- **THEN** stdout is `Feed`, `30`, `15` and `true`, and the exit status is 0 under `--check-allocations`
