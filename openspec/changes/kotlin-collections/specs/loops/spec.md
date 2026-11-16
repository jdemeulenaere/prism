## MODIFIED Requirements

### Requirement: For Loops Over Ranges
`for (name in iterable) body` MUST be a statement. Its iterable, read through `&`, `&mut` and `Heap<T>` layers, MUST be a `Range`, a `String`, a type with Kotlin's iteration protocol (`operators`), collections included, or a type with the cursor protocol, else `E4002` naming them, and is evaluated once, before the first iteration. The loop variable MUST be a fresh immutable binding per iteration, in a scope enclosing the body, which may shadow it.

#### Scenario: Counting loop over a half-open range
- **WHEN** `fun f(n: Int): Int { var sum = 0; for (i in 0..<n) { sum = sum + i }; return sum }` is checked
- **THEN** the program typechecks without errors and `i` has type `Int`

#### Scenario: Non-range iterable rejected
- **WHEN** `fun f(n: Int) { for (c in n) { } }` is checked
- **THEN** the type checker emits `E4002`

#### Scenario: Loop variable is immutable
- **WHEN** `fun f() { for (i in 0..10) { i = 0 } }` is checked
- **THEN** the type checker emits `E4003`

#### Scenario: Body may shadow the loop variable
- **WHEN** `fun f() { for (i in 0..10) { val i = "s" } }` is checked
- **THEN** the program typechecks without errors

#### Scenario: A list is iterable
- **WHEN** `fun f(xs: List<Int>, ys: MutableList<Int>) { for (x in xs) {}; for (y in ys) {}; for (i in xs.indices) {} }` is checked
- **THEN** the program typechecks without errors, and `x` and `y` have type `Int`

#### Scenario: A string is iterable
- **WHEN** `fun f(s: String, r: &String): Int { var n = 0; for (c in s) { if (c == 'a') { n += 1 } }; for (c in r) { n += 1 }; return n }` is checked
- **THEN** the program typechecks without errors and `c` has type `Char`

## ADDED Requirements

### Requirement: A Mutable Iterable Is Not Written in a Loop Header
A `for` loop over `&mut e` where `e` is a collection MUST be rejected with `E4002`, with help to loop over `e.indices` and write `e[i]`: a collection's elements are values, not places.

#### Scenario: An old mutable loop rejected
- **WHEN** `fun f() { val xs = mutableListOf(1, 2); for (x in &mut xs) { *x += 1 } }` is checked
- **THEN** the type checker emits `E4002` at `&mut xs`, with help naming `for (i in xs.indices) xs[i] += ...`
