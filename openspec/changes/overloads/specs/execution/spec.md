# Spec Delta: execution

## ADDED Requirements

### Requirement: Overloads at Run Time
A call of an overloaded name MUST run the function the type checker chose and no other, with its arguments evaluated once, in the order they are written, and its omitted parameters taking that function's defaults. Each overload MUST be a function of its own: its defaults, its closures and its values are its own.

#### Scenario: Compose's overload shapes
- **WHEN** a file importing `/prism/core` and `/prism/collections` declares `struct Dp : Copy { val value: Int }`, `struct Modifier : Copy { val tag: Int }`, the four functions `fun Modifier.padding(all: Dp): Modifier = Modifier(1)`, `fun Modifier.padding(horizontal: Dp = Dp(0), vertical: Dp = Dp(0)): Modifier = Modifier(2)`, `fun Modifier.padding(start: Dp = Dp(0), top: Dp = Dp(0), end: Dp = Dp(0), bottom: Dp = Dp(0)): Modifier = Modifier(3)` and `fun Modifier.padding(values: &List<Dp>): Modifier = Modifier(4)`, `struct Color : Copy { val value: Int }` with `fun Color(red: Int, green: Int, blue: Int): Color = Color(red * 65536 + green * 256 + blue)`, and a `main` that prints the `tag` of `Modifier(0).padding(Dp(8))`, `.padding(Dp(8), Dp(4))`, `.padding(top = Dp(4))` and `.padding(listOf(Dp(1)))`, then `Color(255).value` and `Color(1, 2, 3).value`, and runs with `--check-allocations`
- **THEN** it prints `1`, `2`, `3`, `4`, `255` and `66051`, reports no live allocation and exits with status 0

#### Scenario: Arguments are evaluated once
- **WHEN** a file importing `/prism/core` declares `fun next(n: &mut Int): Int { *n += 1; return n }`, `fun show(x: Int, tag: String): Int = x`, `fun show(x: Int, tag: Int): Int = x * 100` and a `main` that runs `var n = 0; println(show(next(&mut n), 7)); println(n)`
- **THEN** it prints `100` and `1`

#### Scenario: A lambda's result chooses at run time
- **WHEN** a file importing `/prism/core` declares `fun twice(f: () -> Int): Int = f() * 2`, `fun twice(f: () -> Double): Double = f() * 2.0` and a `main` that prints `twice { 4 }` and `twice { 1.5 }`
- **THEN** it prints `8` and `3.0`
