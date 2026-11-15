# Spec Delta: execution

## ADDED Requirements

### Requirement: Narrowed Values at Run Time
A program that reads narrowed paths MUST behave as the same program written with `?.`, `?:` and `when`: a narrowed read reads the nullable's payload in place, with no test and no copy of a value that is not `Copy`, and each value is freed exactly once whichever branch ran, also when a narrowed local was moved.

#### Scenario: Guard clauses and narrowed fields
- **WHEN** `struct User { val name: String, val nick: String? }`, `fun label(u: User?): String { if (u == null) return "nobody"; if (u.nick != null) { return u.nick.clone() }; return u.name.clone() }` and a `main` that prints `label(null)`, `label(User("Ada", null))` and `label(User("Ada", "ada"))` run with `--check-allocations`
- **THEN** it prints `nobody`, `Ada` and `ada`, reports no live allocation and exits with status 0

#### Scenario: A narrowed local moved on one path
- **WHEN** `fun keep(s: String): Int = s.length`, `fun f(s: String?, c: Boolean): Int { if (s == null) return 0; if (c) { return keep(s) }; return s.length }` and a `main` that prints `f(null, true)`, `f("ab", true)` and `f("abc", false)` run with `--check-allocations`
- **THEN** it prints `0`, `2` and `3`, reports no live allocation and no invalid free, and exits with status 0

#### Scenario: A narrowed value taken apart
- **WHEN** `struct User { val name: String, val nick: String }`, `enum Shape { Dot, Named(String) }`, `fun f(u: User?): Int { if (u == null) return 0; val (name, nick) = u; return name.length + nick.length }`, `fun g(u: User?): Int { if (u == null) return 0; return when (u) { User(val a, val b) -> a.length + b.length } }`, `fun h(s: Shape?): String { if (s == null) return "none"; return when (s) { Shape.Dot -> "dot"; Shape.Named(val n) -> n } }` and a `main` that prints each for `null` and for a value run with `--check-allocations`
- **THEN** it prints the lengths and names, reports no live allocation and no invalid free, and exits with status 0: the payload moved into its parts, and the narrowed local is not dropped again

#### Scenario: A loop over a narrowed variable
- **WHEN** `fun shorter(s: &String): String? = if (s.length > 1) "a" else null`, and a `main` that runs `var s: String? = "abc"; var n = 0; while (s != null) { n += s.length; s = shorter(s) }; println(n)` run with `--check-allocations`
- **THEN** it prints `4`, reports no live allocation and exits with status 0

#### Scenario: A when that declares its subject
- **WHEN** `fun find(n: Int): String? = if (n > 0) "found" else null` and a `main` that prints `when (val s = find(1)) { null -> 0; else -> s.length }` and `when (val s = find(0)) { null -> 0; else -> s.length }` run with `--check-allocations`
- **THEN** it prints `5` and `0`, reports no live allocation and exits with status 0
