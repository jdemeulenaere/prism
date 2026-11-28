# Execution Specification

## Purpose

The execution specification defines what happens when a Prism program runs: how `prism run` starts it and reports its end, the program's entry point, what the output built-ins print, the runtime meaning of scalar arithmetic and evaluation order, how runtime errors end a program, and when top-level values are initialized.

## Requirements

### Requirement: Running a Program
`prism run <file.prism>` MUST check the entry file and every file it transitively imports as `prism check` does, compile them, and call the entry file's `main`. Diagnostics MUST go to stderr and the program's output to stdout. It MUST exit with status 0 when `main` returns, and with status 1, without running any of the program, when the program does not compile.

#### Scenario: Running a multi-file program
- **WHEN** `lib/math.prism` declares `public fun twice(n: Int): Int = n * 2`, and `app/main.prism` imports `/lib/math` and declares `fun main() { println(twice(21)) }`
- **THEN** `prism run app/main.prism` prints `42` followed by a newline to stdout, nothing to stderr, and exits with status 0

#### Scenario: A program that does not compile
- **WHEN** `prism run main.prism` runs on `fun main() { println(1); val x: Int = true }`, or on `fun take(xs: List<Int>) {}` and `fun main() { val s = listOf(1); take(s); take(s) }`
- **THEN** it reports `E4002`, or `E5001`, on stderr, prints nothing to stdout and exits with status 1

### Requirement: Program Arguments and Options
Arguments after `--` MUST be passed to the program and never interpreted by `prism`; no built-in reads them yet. The `--timings` option, before the file, MUST print to stderr, before `main` runs, the time spent resolving the program, which is part of the front end's, the time spent in each stage (front end, code generation, linking), and the total time from the start of `prism` until `main` is called. `--no-cache` and `--explain-cache`, before the file, MUST act as the `build-cache` spec states.

#### Scenario: Arguments after the separator
- **WHEN** `prism run main.prism -- --timings x` runs on `fun main() { println(1) }`
- **THEN** it prints `1` to stdout, nothing to stderr, and exits with status 0

#### Scenario: Reporting timings
- **WHEN** `prism run --timings main.prism` runs on `fun main() { println(1) }`
- **THEN** stderr holds a `timing: resolve` line, the time spent reading and parsing the program's files and following their imports, then one line per stage and one line with the total time to `main`, each in milliseconds, and stdout holds `1`

#### Scenario: Cache options before the file
- **WHEN** `prism run --no-cache --explain-cache main.prism` runs on `fun main() { println(1) }`
- **THEN** stderr holds `Cache: off` and `  checked main.prism`, stdout holds `1`, and it exits with status 0

### Requirement: Watch Options
`--watch`, before the file, MUST run the program in a watch session that reloads it when its files change (`hot-reload`), passing the same arguments to every run of `main`. `--edits <script>` MUST drive that session's reloads from a script, and without `--watch` is a usage error with status 1. Under `--watch`, `--timings` MUST also print the stages of each reload, `--no-cache` keeps the whole session out of the cache, and `--explain-cache` explains its first load.

#### Scenario: Edits without watching
- **WHEN** `prism run --edits edits main.prism` runs
- **THEN** it prints the usage of `prism run` to stderr, runs nothing and exits with status 1

### Requirement: Program Entry Point
The entry file MUST declare a top-level function `main` that has no type parameters, receiver or parameters, returns `Unit` (written or omitted) and is not `compose`. Without one, `prism run` MUST report `E6002` (`MissingMain`); a `main` breaking these rules, or a top-level `val` named `main`, MUST be reported as `E6003` (`InvalidMain`). A `main` of any other file is an ordinary function.

#### Scenario: Missing main
- **WHEN** `prism run main.prism` runs on a file declaring only `fun helper() {}`
- **THEN** it reports `E6002` and exits with status 1

#### Scenario: Invalid main
- **WHEN** the entry file declares `fun main(n: Int) {}`, or `fun main(): Int = 0`, or `fun <T> main() {}`, or `compose fun main() {}`, or `val main: Int = 1`
- **THEN** `prism run` reports `E6003` at `main` and exits with status 1

#### Scenario: A main of an imported file is ordinary
- **WHEN** `lib/tool.prism` declares `public fun main(n: Int): Int = n`, and `app/main.prism` imports `/lib/tool` and declares `fun main() { println(2) }`
- **THEN** `prism run app/main.prism` prints `2` and exits with status 0

### Requirement: Output Built-Ins Print Their Argument
`print(x)` MUST write the text of `x` to stdout, `println(x)` that text and a newline, and `println()` a newline. An `Int` MUST be written in decimal with a leading `-` when negative, a `Bool` as `true` or `false`, a `Char` as its UTF-8 encoding and a `String` as its UTF-8 text. Any other value MUST be written as the text its `toString()` returns, called once per call, after the argument is evaluated, and dropped after it is written.

#### Scenario: Printing scalars
- **WHEN** `fun main() { print(1); print(true); println('x'); println(-5); println() }` runs
- **THEN** stdout holds `1truex`, a newline, `-5`, a newline, and a newline

#### Scenario: Printing strings
- **WHEN** `fun main() { val s = "Grüße, \u{1F680}"; print(s); println("!"); println(s) }` runs
- **THEN** stdout holds `Grüße, 🚀!`, a newline, `Grüße, 🚀` and a newline

#### Scenario: Printing a value through its toString
- **WHEN** `struct P(val x: Int, val y: Int)`, `fun P.toString(): String = "(" + x.toString() + ", " + y.toString() + ")"` and `fun main() { val p = P(1, 2); println(p); print(p); println("!") }` run with `--check-allocations`
- **THEN** stdout holds `(1, 2)`, a newline, `(1, 2)!` and a newline, and every string `toString()` built is freed

### Requirement: Double Text Form
A `Double` MUST be written as Kotlin writes it (Java's `Double.toString`): as the shortest decimal that reads back as the same value (of two equally close, the one whose last digit is even), or, when that decimal has a single significant digit, as the closest decimal of one or two significant digits that reads back as the same value; with at least one digit after the point; in scientific notation (`1.0E7`, `1.0E-4`) when its magnitude is at least 10^7 or below 10^-3; and as `NaN`, `Infinity`, `-Infinity` and `-0.0` for those values.

#### Scenario: Printing doubles
- **WHEN** a program prints `1.0`, `0.1 + 0.2`, `10000000.0`, `0.0001`, `1.0 / 0.0`, `0.0 / 0.0` and `-0.0`, each with `println`
- **THEN** stdout holds the lines `1.0`, `0.30000000000000004`, `1.0E7`, `1.0E-4`, `Infinity`, `NaN` and `-0.0`

#### Scenario: A double halfway between two shortest decimals
- **WHEN** a program prints `128.001007080078125` and `4232889110518.15625`, each exactly halfway between two decimals of the fewest digits that read back as it, with `println`
- **THEN** stdout holds the lines `128.00100708007812` and `4.2328891105181562E12`, the even of the two, as Java writes them

#### Scenario: Printing the smallest double
- **WHEN** a program prints `4.9E-324`, the smallest positive `Double`, and `1.0E-323`, its double, each with `println`
- **THEN** stdout holds the lines `4.9E-324` and `9.9E-324`, the closest two-digit decimals, rather than the shortest `5.0E-324` and `1.0E-323`

### Requirement: Output Is Buffered and Flushed
Output MUST appear in the order the program writes it. It MUST be written to stdout at the latest when the program ends, before a runtime error is reported, and at each newline when stdout is a terminal.

#### Scenario: Output before a runtime error
- **WHEN** `fun zero(): Int = 0` is declared and `fun main() { println(1); println(1 / zero()) }` runs
- **THEN** stdout holds `1` and a newline, stderr holds the runtime error, and the exit status is 101

### Requirement: Integer Arithmetic
`Byte`, `Short`, `Int` and `Long` MUST be two's complement integers of 8, 16, 32 and 64 bits. `+`, `-`, `*` and unary `-` MUST wrap, keeping the low bits of the exact result. `/` and `%` by zero MUST raise "division by zero". `/` MUST truncate toward zero and `%` MUST take the sign of the dividend; the smallest value `/ -1` MUST be itself, and `% -1` MUST be `0`. Compound assignments MUST behave as their operators.

#### Scenario: Overflowing addition
- **WHEN** `fun main() { val big = 2147483647; println(big + 1); println(2) }` runs
- **THEN** stdout is `-2147483648` and `2`, one per line, stderr is empty, and the exit status is 0

#### Scenario: Overflow in every form
- **WHEN** a program prints `2147483647 * 2`, or `-2147483647 - 2`, or `-m` or `m / -1` for `val m = -2147483647 - 1`, or `n` after `var n = 2147483647; n += 1`
- **THEN** it prints `-2`, `2147483647`, `-2147483648`, `-2147483648` and `-2147483648` respectively, and exits with status 0

#### Scenario: Division by zero
- **WHEN** `fun zero(): Int = 0` is declared and a program evaluates `7 / zero()`, or `7 % zero()`
- **THEN** it raises "division by zero" and exits with status 101

#### Scenario: Truncating division and remainder
- **WHEN** a program prints `-7 / 2`, `-7 % 2`, `7 % -2` and `m % -1` for `val m = -2147483647 - 1`
- **THEN** it prints `-3`, `-1`, `1` and `0`

#### Scenario: Each width wraps at its own limit
- **WHEN** `fun main() { val big = 9223372036854775807; println(big + 1); println(3000000000 * 3); val b: Byte = 127; println((b + 1).toByte()); val s: Short = -32768; println((s - 1).toShort()) }` runs
- **THEN** stdout is `-9223372036854775808`, `9000000000`, `-128` and `32767`, one per line, and the exit status is 0

### Requirement: Double Arithmetic
`Double` arithmetic MUST follow IEEE 754 binary64 with rounding to nearest and MUST never raise a runtime error: division by zero gives an infinity or NaN. `%` MUST be the remainder of truncated division, with the sign of the dividend. Every comparison with NaN MUST be false, except `!=`, which is true.

#### Scenario: IEEE results
- **WHEN** a program prints `-7.5 % 2.0`, `1.0 / 0.0 > 1.0`, and, for `val n = 0.0 / 0.0`, `n == n` and `n != n`
- **THEN** it prints `-1.5`, `true`, `false` and `true`

### Requirement: Int and Double Conversions
`n.toDouble()` MUST give the `Double` nearest to the `Int` `n`, rounding to nearest even. `d.toInt()` MUST give the `Double` `d` truncated toward zero, `0` for NaN, `Int`'s maximum for values at or above it, positive infinity included, and `Int`'s minimum for values at or below it. Neither MUST raise a runtime error.

#### Scenario: Converting numbers
- **WHEN** a file importing `/prism/core` runs `fun main() { println(7.toDouble() / 2.0); println((3.9).toInt()); println((-3.9).toInt()); println((0.0 / 0.0).toInt()); println((1.0 / 0.0).toInt()); println((-1.0 / 0.0).toInt()) }` with `--check-allocations`
- **THEN** stdout is `3.5`, `3`, `-3`, `0`, `2147483647` and `-2147483648`, one per line, and the exit status is 0

### Requirement: Runtime Errors End the Program
A runtime error that reaches the program's entry, and a fatal one where it happens, MUST flush the program's output, write `panic: <message>` and then `  at <path>:<line>:<column>` to stderr, where the path is the file's path relative to the workspace root and the position is that of the failing operation, and end the run with status 101. No further code of the program MUST run. "out of memory", "stack overflow" raised inside glue, and composition misuse (compose) MUST write no location line.

#### Scenario: Runtime error location
- **WHEN** `app/main.prism` declares `fun zero(): Int = 0` on line 2 and `fun main() { val a = 1; println(a / zero()) }` on line 3, with `a / zero()` starting at column 33
- **THEN** stderr is exactly `panic: division by zero` and `  at app/main.prism:3:33`, each followed by a newline

#### Scenario: A composition misuse has no location
- **WHEN** `import /prism/composer` and `fun main() { val c = startComposition { k -> endGroup(k) } }` run
- **THEN** stderr is exactly `panic: composition misuse: end of a group that was not started` and a newline, with no location line

### Requirement: A Runtime Error Under Watch Ends Only the Run
Under `prism run --watch`, a runtime error that ends the run MUST be reported as "Runtime Errors End the Program" states, and MUST end the program's run instead of the process: no further code of the run runs, and the watch session continues (`hot-reload`).

#### Scenario: A runtime error under watch
- **WHEN** `prism run --watch --edits edits app/main.prism` runs the program of "Runtime error location", with an edit script whose only step is `after exit` and fixes `zero` to return `1`
- **THEN** stderr holds `panic: division by zero` and `  at app/main.prism:3:33`, then `watch: the program stopped with a runtime error; waiting for changes`, and the program runs again

### Requirement: Stack Overflow Is a Runtime Error
A program whose calls nest deeper than its stack allows MUST raise the runtime error "stack overflow" at the declaration of the function being entered, which propagates as any raised error and leaves the stack usable afterwards. When the stack runs out inside drop, clone or equality glue the error MUST be fatal and have no location. A program MUST get a stack of the same size on every platform.

#### Scenario: Unbounded recursion
- **WHEN** `fun deep(n: Int): Int = 1 + deep(n + 1)` is declared and `fun main() { println(1); println(deep(0)) }` runs
- **THEN** stdout holds `1` and a newline, stderr holds `panic: stack overflow` and the location of the declaration of `deep`, and the exit status is 101

#### Scenario: Dropping a structure deeper than the stack
- **WHEN** `struct Node { val next: Heap<Node>? }` is declared and `fun main() { var list: Heap<Node>? = null; var i = 0; while (i < 1000000) { list = Heap(Node(list)); i += 1 }; println(i) }` runs
- **THEN** stdout holds `1000000` and a newline, stderr holds exactly `panic: stack overflow` and a newline, and the exit status is 101

#### Scenario: Unbounded recursion in an event handler
- **WHEN** `fun deep(n: Int): Int = 1 + deep(n + 1)` is declared and a headless app composes `Button(onClick = { println(deep(0)) }) { Text("deep") }` and `Button(onClick = { println("ok") }) { Text("ok") }` under `--check-allocations`, with the script `click "deep"`, `click "ok"`, `click "deep"` and `click "ok"`
- **THEN** stdout is `ok` and `ok`, stderr holds `panic: stack overflow`, the location of the declaration of `deep` and `  uncaught in an event handler`, twice, and the exit status is 101

### Requirement: Top-Level Values Initialize on First Read
A top-level `val`'s initializer MUST run when the program first reads the value, and only then; later reads MUST give the same value without running it again. A value the program never reads MUST never be initialized. Reading a value while its own initializer runs MUST raise the runtime error "top-level value '<name>' read during its own initialization".

#### Scenario: Initialized once on first read
- **WHEN** `fun noisy(): Int { println(0); return 5 }`, `val V: Int = noisy()` and `val W: Int = noisy()` are declared and `fun main() { println(1); println(V); println(V) }` runs
- **THEN** stdout holds the lines `1`, `0`, `5` and `5`

#### Scenario: Reading a value during its own initialization
- **WHEN** `val A: Int = B + 1` and `val B: Int = A + 1` are declared and `fun main() { println(A) }` runs
- **THEN** the program raises "top-level value 'A' read during its own initialization" at the read of `A` in `B`'s initializer and exits with status 101

### Requirement: When Branches Evaluate in Order
A `when` MUST evaluate its subject once, then test its patterns in order, evaluating each pattern only when the earlier ones did not match, and evaluate only the branch of the first pattern that matches, or the `else` branch when none does.

#### Scenario: When pattern matching
- **WHEN** `fun f(x: Int): Int = when (x) { 0 -> 10; in 1..10 -> 20; else -> 30 }` is declared and a program prints `f(0)`, `f(5)` and `f(11)`
- **THEN** it prints `10`, `20` and `30`

#### Scenario: Later patterns are not evaluated
- **WHEN** `fun loud(n: Int): Int { println(n); return n }` is declared and a program runs `when (loud(1)) { loud(1) -> println(7); loud(2) -> println(8); else -> println(9) }`
- **THEN** it prints `1`, `1` and `7`, and `loud(2)` is never called

#### Scenario: Exhaustive when over a Bool
- **WHEN** `fun f(b: Bool): Int = when (b) { true -> 1; false -> 0 }` is declared and a program prints `f(true)` and `f(false)`
- **THEN** it prints `1` and `0`, with no `else` branch

### Requirement: Logical Operators Short-Circuit
`&&` MUST evaluate its right operand only when its left operand is `true`, and `||` only when its left operand is `false`.

#### Scenario: Right operands skipped
- **WHEN** `fun loud(b: Bool): Bool { println(b); return b }` is declared and a program runs `println(loud(false) && loud(true))` and `println(loud(true) || loud(false))`
- **THEN** it prints `false`, `false`, `true` and `true`

### Requirement: Struct Values
Constructing a struct MUST evaluate its field values in source order and build a value holding them; reading a field MUST give the value last stored in it, and assigning a `var` field of a `var` binding, or through a mutable reference, MUST change that field only.

#### Scenario: Constructing and reading a struct
- **WHEN** `struct Point : Copy { var x: Int, var y: Int }` is declared and `fun main() { var p = Point(1, 2); p.y = 5; println(p.x); println(p.y) }` runs
- **THEN** it prints `1` and then `5`

### Requirement: Copies and Moves Are Independent Values
Copying or moving a struct, enum or nullable MUST give a value whose later changes do not affect the source, and changes to the source, where it is still usable, MUST not affect the copy. A move and a copy MUST run no user code.

#### Scenario: Copies are independent
- **WHEN** `struct Point : Copy { var x: Int, var y: Int }` is declared and `fun main() { val a = Point(1, 2); var b = a; b.x = 7; println(a.x); println(b.x) }` runs
- **THEN** it prints `1` and then `7`

#### Scenario: Moving a struct into a function
- **WHEN** `struct Counter { var n: Int }` and `fun take(c: Counter): Int = c.n` are declared and `fun main() { val c = Counter(4); println(take(c)) }` runs
- **THEN** it prints `4`

### Requirement: Aggregate Arguments and Results Are Values
A struct, enum or nullable passed to a function MUST be received as the value it had when the argument was evaluated, and a returned one MUST be the value the function built, even when the result is assigned to the place an argument came from.

#### Scenario: Returning a struct over its own argument
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }` and `fun mirror(p: Point): Point = Point(p.y, p.x)` are declared and `fun main() { var p = Point(1, 2); p = mirror(p); println(p.x); println(p.y) }` runs
- **THEN** it prints `2` and then `1`

#### Scenario: An argument is not changed by a write through another argument
- **WHEN** `struct Point : Copy { var x: Int }` and `fun f(p: Point, r: &mut Point): Int { r.x = 9; return p.x }` are declared and `fun main() { var a = Point(1); println(f(a, &mut a)); println(a.x) }` runs
- **THEN** it prints `1` and then `9`

### Requirement: Borrows Refer to the Borrowed Place
A borrow of a value, of a field or of a nullable's payload MUST refer to that place itself, never to a copy: a write through a mutable borrow MUST change the borrowed place, and an assignment through a reference MUST replace the referent, so its owner sees the new value. Viewing a `&(T?)` as a `(&T)?` MUST give `null` when the nullable is `null` and otherwise a borrow of its payload.

#### Scenario: Writing through a borrow of a field
- **WHEN** `struct Point : Copy { var x: Int, var y: Int }` and `fun bump(r: &mut Int) { *r = r + 1 }` are declared and `fun main() { var p = Point(1, 2); bump(&mut p.x); println(p.x) }` runs
- **THEN** it prints `2`

#### Scenario: Writing through a reference replaces the referent
- **WHEN** `struct Point : Copy { var x: Int, var y: Int }` and `fun set(r: &mut Point, v: Point) { *r = v }` are declared and `fun main() { var a = Point(1, 2); set(&mut a, Point(5, 6)); println(a.x); println(a.y) }` runs
- **THEN** it prints `5` and then `6`

#### Scenario: Viewing a borrowed nullable
- **WHEN** `struct User : Copy { val nick: Int? }`, `fun show(n: (&Int)?): Int { val r = n ?: &0; return r }` and `fun nick(u: &User): Int = show(&u.nick)` are declared and a program prints `nick(&User(4))` and `nick(&User(null))`
- **THEN** it prints `4` and then `0`

### Requirement: When Over Enum Variants and Nullables
A `when` over an enum MUST run the branch of the subject's variant, and a `when` over a nullable MUST match a `null` pattern exactly when the subject is `null` and a value pattern exactly when the subject holds an equal value.

#### Scenario: When over variants
- **WHEN** `enum Color { Red, Green, Blue }` and `fun g(c: Color): Int = when (c) { Red -> 1; Green -> 2; Blue -> 3 }` are declared and a program prints `g(Color.Blue)` and `g(Color.Red)`
- **THEN** it prints `3` and then `1`

#### Scenario: When over a nullable
- **WHEN** `fun f(n: Int?): Int = when (n) { null -> 0; 1 -> 10; else -> 20 }` is declared and a program prints `f(null)`, `f(1)` and `f(2)`
- **THEN** it prints `0`, `10` and `20`

#### Scenario: Exhaustive when over a nullable Bool
- **WHEN** `fun f(b: Bool?): Int = when (b) { true -> 1; false -> 2; null -> 3 }` is declared and a program prints `f(true)`, `f(false)` and `f(null)`
- **THEN** it prints `1`, `2` and `3`, with no `else` branch

### Requirement: Equality of Structs, Enums and Nullables
`==` MUST compare structs field by field, enums by variant and then payload, except a struct or enum with an `equals` operator (`operators`), which it MUST compare by calling it, and nullables as equal when both are `null` or both hold equal values, each field or payload with `==` of its type; `!=` MUST be its negation. Comparing borrows MUST compare what they refer to.

#### Scenario: Structural equality
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }` and `enum Shape : Copy { Circle(Double), Square(Double), Empty }` are declared and a program prints `Point(1, 2) == Point(1, 2)`, `Point(1, 2) == Point(2, 1)`, `Shape.Circle(1.0) == Shape.Circle(2.0)`, `Shape.Circle(1.0) != Shape.Square(1.0)` and `Shape.Empty == Shape.Empty`
- **THEN** it prints `true`, `false`, `false`, `true` and `true`

#### Scenario: Equality of nullables
- **WHEN** a program declares `val a: Int? = null`, `val b: Int? = 1` and `val c: Int? = 1`, and prints `a == null`, `a == b`, `b == c` and `b != null`
- **THEN** it prints `true`, `false`, `true` and `true`

#### Scenario: Fields compare as their types do
- **WHEN** `struct D : Copy { val v: Double }` is declared and a program prints `D(0.0 / 0.0) == D(0.0 / 0.0)` and `D(0.0) == D(-0.0)`
- **THEN** it prints `false` and then `true`

#### Scenario: Comparing values that are not Copy
- **WHEN** `struct Counter { val n: Int }` is declared and `fun same(a: Counter, b: Counter): Bool = a == b` and a program prints `same(Counter(1), Counter(1))`
- **THEN** it prints `true`

### Requirement: Null-Safe Operators Short-Circuit
`a ?: b` MUST evaluate `b` only when `a` is `null`. `a?.m(args)` and `a?.f` MUST give `null` without evaluating `args` when `a` is `null`, and otherwise call `m` or read `f` on the value `a` holds.

#### Scenario: Safe navigation and Elvis operator
- **WHEN** `struct User : Copy { val age: Int }` and `fun age(u: User?): Int = u?.age ?: 0` are declared and a program prints `age(null)` and `age(User(3))`
- **THEN** it prints `0` and then `3`

#### Scenario: A safe call on null evaluates no argument
- **WHEN** `struct User : Copy { val age: Int }`, `fun User.older(by: Int): Int = age + by` and `fun next(): Int { println(9); return 1 }` are declared and `fun main() { val u: User? = null; println(u?.older(next()) ?: 0); val v: User? = User(3); println(v?.older(next()) ?: 0) }` runs
- **THEN** it prints `0`, then `9`, then `4`

### Requirement: Cloning a Value That Owns Nothing
`x.clone()` of a value whose type owns no storage and reaches no clone hook (`ownership`) MUST give a bitwise copy of `x`, with no allocation and no user code run; one that reaches a clone hook is cloned by its hooks ("Clone Hooks Run Wherever Values Are Cloned").

#### Scenario: Copy value clone is a copy
- **WHEN** `struct Point : Copy { var x: Int }` is declared and `fun main() { var p = Point(1); val q = p.clone(); p.x = 2; println(q.x) }` runs
- **THEN** it prints `1`

#### Scenario: Clone of a Clone struct of scalars
- **WHEN** `struct Tally : Clone { var n: Int }` is declared and `fun main() { val a = Tally(3); var b = a.clone(); b.n = 4; println(a.n); println(b.n) }` runs
- **THEN** it prints `3` and then `4`

### Requirement: Ranges Are Values
A `Range` MUST be usable as a value like any `Copy` struct: passed to and returned from functions and stored in top-level values, keeping whether it includes its end.

#### Scenario: Passing ranges to a function
- **WHEN** `fun count(r: Range): Int { var n = 0; for (i in r) n += 1; return n }` is declared and a program prints `count(1..3)` and `count(1..<3)`
- **THEN** it prints `3` and then `2`

### Requirement: Top-Level Values of Aggregate Types
A top-level `val` of a struct, enum or nullable type MUST be initialized on first read like any top-level value, and every read MUST give the value its initializer built.

#### Scenario: Reading an imported top-level struct
- **WHEN** `lib/geo.prism` declares `public struct Point : Copy { val x: Int, val y: Int }` and `public val ORIGIN: Point = Point(0, 7)`, and `app/main.prism` imports `/lib/geo` and declares `fun main() { println(ORIGIN.y); val p = ORIGIN; println(p.x) }`
- **THEN** `prism run app/main.prism` prints `7` and then `0`

### Requirement: Tier 1 Instant Execution
On a release build, `prism run` MUST reach the program's `main` in under 15 ms for the reference program `examples/run/main.prism` on a developer machine, without invoking any external program. A timing benchmark MUST report this time against the target; it MUST NOT fail a test run on the time alone.

#### Scenario: Tier 1 instant script execution
- **WHEN** `prism run --timings examples/run/main.prism` runs on a release build of `prism`
- **THEN** no other process is started, and the reported total time to `main` is under 15 ms

### Requirement: String Values
A string literal MUST evaluate to a string holding its decoded text. `a + b` MUST give a new string holding the text of `a` followed by that of `b`, leaving both operands unchanged, and `s += t` MUST give `s` the value of `s + t`. `a == b` MUST be `true` exactly when both strings hold the same sequence of characters, and `a != b` its negation.

#### Scenario: Concatenation and equality
- **WHEN** `fun main() { val a = "pri"; val b = a + "sm"; println(b); println(a); println(b == "prism"); println(a != "pri") }` runs
- **THEN** it prints `prism`, `pri`, `true` and `false`

#### Scenario: Compound assignment of strings
- **WHEN** `fun main() { var s = "a"; val t = "b"; s += t; s += t; println(s); println(t) }` runs
- **THEN** it prints `abb` and then `b`

#### Scenario: When over strings
- **WHEN** `fun f(s: String): Int = when (s) { "one" -> 1; "two" -> 2; else -> 0 }` is declared and a program prints `f("two")`, `f("one")` and `f("three")`
- **THEN** it prints `2`, `1` and `0`

#### Scenario: Strings in structs and top-level values
- **WHEN** `lib/names.prism` declares `public struct User { val name: String, val nick: String? }` and `public val ADMIN: String = "ro" + "ot"`, and `app/main.prism` imports `/lib/names` and declares `fun main() { val u = User(ADMIN.clone(), null); println(u.name); println(u.nick == null); println(ADMIN) }`
- **THEN** `prism run --check-allocations app/main.prism` prints `root`, `true` and `root`, writes nothing to stderr and exits with status 0

### Requirement: String Length and Characters
`s.length` MUST be the number of UTF-16 units of `s`, and `s[i]` the unit at index `i`, counting units from 0 (`strings`, "Strings Are Sequences of UTF-16 Units"). An index outside `0..<s.length` MUST raise the runtime error "string index <i> out of range for length <n>" at the indexing expression.

#### Scenario: Characters beyond ASCII
- **WHEN** `fun main() { val s = "héllo"; println(s.length); println(s[1]); println(s[4]) }` runs
- **THEN** it prints `5`, `é` and `o`

#### Scenario: An index out of range
- **WHEN** `fun main() { val s = "abc"; println(s[0]); println(s[3]) }` runs
- **THEN** stdout holds `a` and a newline, stderr holds `panic: string index 3 out of range for length 3` and the location of `s[3]`, and the exit status is 101

### Requirement: Scalars Convert to Text
`x.toString()` of an `Int`, `Double`, `Bool` or `Char` MUST give a new string holding the text that `print(x)` writes.

#### Scenario: Converting scalars
- **WHEN** `fun main() { val n = -42; println(n.toString() + "!"); println(0.1.toString()); println(1.0E7.toString()); println(true.toString()); println('é'.toString().length) }` runs
- **THEN** it prints `-42!`, `0.1`, `1.0E7`, `true` and `1`

### Requirement: Values Are Freed Where Their Owner's Scope Ends
Each drop that the elaborated MIR runs MUST free, at that point, the memory the dropped value owns, deterministically and without a garbage collector or reference counting, so that every allocation a value owns is freed exactly once: where its owner's scope ends, where it is overwritten by an assignment or a write through a reference, or by the code it was moved to. A top-level value MUST never be dropped while the program runs; only the allocation check drops them, after `main` returns.

#### Scenario: Deterministic scope exit cleanup
- **WHEN** `fun main() { var total = 0; for (i in 0..<1000) { val s = i.toString() + "x"; total += s.length }; println(total) }` runs with `--check-allocations`
- **THEN** it prints `3890`, writes nothing to stderr and exits with status 0

#### Scenario: A conditionally moved value is dropped only if present
- **WHEN** `fun take(s: String): Int = s.length` and `fun f(c: Bool) { val s = 1.toString(); if (c) println(take(s)) }` are declared and `fun main() { f(true); f(false) }` runs with `--check-allocations`
- **THEN** it prints `1`, writes nothing to stderr and exits with status 0

#### Scenario: Writing through a reference drops the old referent
- **WHEN** `fun set(r: &mut String, v: String) { *r = v }` is declared and `fun main() { var s = 1.toString(); set(&mut s, 2.toString()); s = 3.toString(); println(s) }` runs with `--check-allocations`
- **THEN** it prints `3`, writes nothing to stderr and exits with status 0

#### Scenario: Argument temporary dropped at the end of the statement
- **WHEN** `fun make(): String = 5.toString()` and `fun greet(n: &String): Int = n.length` are declared and `fun main() { println(greet(make())); println(greet(make())) }` runs with `--check-allocations`
- **THEN** it prints `1` twice, writes nothing to stderr and exits with status 0

#### Scenario: Top-level values are kept
- **WHEN** `val NAME: String = 4.toString() + "2"` is declared and `fun main() { println(NAME); println(NAME.length) }` runs with `--check-allocations`
- **THEN** it prints `42` and then `2`, writes nothing to stderr and exits with status 0

### Requirement: Cloning Values That Own Storage
`x.clone()` of a value that owns storage MUST give a value that shares no owned memory with it, immutable strings aside, which the clone shares, so that changing or dropping either leaves the other unchanged. When neither its type nor any of its parts has a clone hook (`ownership`), the clone MUST be equal to `x` and MUST run no user code; otherwise the hooks build those parts.

#### Scenario: String clone is independent
- **WHEN** `fun main() { var a = 1.toString(); val b = a.clone(); a = 2.toString(); println(a); println(b) }` runs with `--check-allocations`
- **THEN** it prints `2` and then `1`, writes nothing to stderr and exits with status 0

#### Scenario: Struct clone clones each field
- **WHEN** `struct User : Clone { var name: String, val nick: String? }` is declared and `fun main() { var a = User(1.toString(), 2.toString()); val b = a.clone(); a.name = 3.toString(); println(a.name); println(b.name); println(b.nick == a.nick) }` runs with `--check-allocations`
- **THEN** it prints `3`, `1` and `true`, writes nothing to stderr and exits with status 0

### Requirement: Allocation Checking
With the option `--check-allocations` before the file, `prism run` MUST track every allocation of the program; without it nothing MUST be tracked. When `main` returns, allocations still live that no top-level value owns MUST be reported, after the output is flushed, as `allocation check: allocations still live at exit: <n> (<b> bytes)` on stderr, and the program MUST exit with status 102. A run ending with an uncaught error MUST be checked the same way; one ending with a fatal error MUST NOT.

#### Scenario: A program that frees what it allocates
- **WHEN** `prism run --check-allocations main.prism` runs on `fun main() { val s = "a" + "b"; println(s) }`
- **THEN** it prints `ab`, writes nothing to stderr and exits with status 0

#### Scenario: A leak is reported
- **WHEN** a program run with `--check-allocations` returns from `main` while one allocation of 5 bytes, owned by no top-level value, is still live
- **THEN** stderr holds `allocation check: allocations still live at exit: 1 (5 bytes)` and the exit status is 102

#### Scenario: A runtime error is not checked
- **WHEN** `prism run --check-allocations main.prism` runs on `fun zero(): Int = 0`, `struct Bomb { val n: Int }`, `operator mut fun Bomb.drop() { println(n / zero()) }` and `fun main() { val s = "a" + "b"; val b = Bomb(1) }`
- **THEN** stderr holds only the runtime error, raised in the hook and so fatal, and the exit status is 101: `s` is never freed and no leak is reported

#### Scenario: An uncaught error is checked
- **WHEN** `prism run --check-allocations main.prism` runs on `fun zero(): Int = 0` and `fun main() { val s = "a" + "b"; println(1 / zero()) }`
- **THEN** stderr holds only the runtime error, and the exit status is 101: `main` freed `s` on its way out, and the check found nothing live

### Requirement: Invalid Frees Are Reported
Under `--check-allocations`, a free of memory that is not a live allocation, or that gives another size or alignment than its allocation, MUST flush the output, write `allocation check: freed memory that is not allocated` to stderr and end the program with status 102.

#### Scenario: A double free is reported
- **WHEN** a program run with `--check-allocations` frees the same allocation twice
- **THEN** stderr holds `allocation check: freed memory that is not allocated` and the exit status is 102

### Requirement: Undisposed Compositions Are Reported
Under `--check-allocations`, when `main` returns, compositions of the program thread that were started and not disposed (compose, "Disposing a Composition Releases Everything") MUST be reported, after the output is flushed and before any report of live allocations, as `allocation check: compositions still live at exit: <n>` on stderr, and the program MUST exit with status 102. Without the option they MUST NOT be counted.

#### Scenario: A composition that is never disposed
- **WHEN** `import /prism/composer` and `fun main() { val c = startComposition { k -> println("ok") } }` run with `--check-allocations`
- **THEN** stdout holds `ok`, stderr is exactly `allocation check: compositions still live at exit: 1` and a newline, and the exit status is 102

#### Scenario: An undisposed composition and what it holds
- **WHEN** `fun Greeting(k: Int, name: String) { startRestartGroup(k, 3); println("hello " + name); endRestartGroup(k) { c -> Greeting(c, name.clone()) } }` is declared, and `fun main() { val c = startComposition { k -> Greeting(k, "a" + "b") } }` runs with `--check-allocations` and `import /prism/composer`
- **THEN** stdout is `hello ab`, stderr is the line `allocation check: compositions still live at exit: 1` followed by the line of live allocations, which counts the restart function's environment and its string, and the exit status is 102

### Requirement: Live Runtime Objects Are Reported
Under `--check-allocations`, when `main` returns with no live composition, the live groups, slots, observation records, handlers (registrations) and nodes MUST be reported after the composition report and before the live allocations, one line per non-zero count in that order: `allocation check: groups still live at exit: <n>`, then `slots`, `observation records`, `handlers` and `nodes` alike. Any line MUST make the exit status 102. With a live composition, or without the option, none is.

#### Scenario: A leaked group, cell and node are reported
- **WHEN** a Rust test leaks one group, one observation record and one node through the runtime's test hooks, with no composition live, and runs the program's finish report
- **THEN** the report is exactly the lines `allocation check: groups still live at exit: 1`, `allocation check: observation records still live at exit: 1` and `allocation check: nodes still live at exit: 1`

#### Scenario: A leaked handler is reported
- **WHEN** a Rust test keeps one value for a group through the runtime's test hooks and never releases it, with no composition live, and runs the program's finish report
- **THEN** the report is exactly the line `allocation check: handlers still live at exit: 1`

#### Scenario: An app that ends cleanly reports nothing
- **WHEN** `fun main() { runApp(width = 200, height = 100) { val c = remember { mutableStateOf(0) }; Text("n = ${c.value}") } }` runs with `import /prism/compose/ui` and `import /prism/compose/material3` under `prism run --check-allocations --headless`
- **THEN** stderr is empty and the exit status is 0

### Requirement: Frame Statistics Option
The option `--frame-stats`, before the file, MUST make every `runApp` of the program measure its frames and print its report to stderr when it returns (`ui`, "Frame Statistics Report"), in headless runs, in windows and under `--watch`. It MUST NOT change the program's stdout or its exit status, and a program that never calls `runApp` MUST print nothing more.

#### Scenario: Frame statistics without an app
- **WHEN** `prism run --frame-stats main.prism` runs on `fun main() { println(1) }`
- **THEN** stdout is `1` and a newline, stderr is empty, and the exit status is 0

#### Scenario: Frame statistics of a headless app
- **WHEN** `prism run --frame-stats --headless --events events main.prism` runs the counter screen of `ui`'s "Counter screen" in `runApp`, with the script `click "+"` and `frame`
- **THEN** stdout is empty, stderr starts with a line `frame stats: frames 1, events 2, passes 2, reloads 0, ` and holds the lines of the report, and the exit status is 0

### Requirement: Running Out of Memory Is a Runtime Error
An allocation the system cannot satisfy, or a string whose length would not fit in memory, MUST raise the runtime error "out of memory", which ends the program as any runtime error does but reports no location.

#### Scenario: An allocation that fails
- **WHEN** the runtime cannot allocate the memory a program asks for
- **THEN** the output is flushed, stderr holds exactly `panic: out of memory` and a newline, and the exit status is 101

### Requirement: Patterns Match Payloads at Run Time
A constructor pattern MUST match exactly when the subject holds its variant, or is its struct, and every sub-pattern matches the part at its position. A binding MUST hold the matched part, a copy of it, or a borrow of it, as its mode says.

#### Scenario: Reading payloads
- **WHEN** `enum Shape { Circle(Int), Rect(Int, Int), Empty }` and `fun area(s: Shape): Int = when (s) { Shape.Circle(val r) -> 3 * r * r; Shape.Rect(val w, val h) -> w * h; Shape.Empty -> 0 }` are declared and a program prints `area(Shape.Circle(2))`, `area(Shape.Rect(3, 4))` and `area(Shape.Empty)`
- **THEN** it prints `12`, `12` and `0`

#### Scenario: Nested and literal sub-patterns
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }`, `enum Event : Copy { Click(Point), Key(Char) }` and `fun f(e: Event): Int = when (e) { Event.Click(Point(0, val y)) -> y; Event.Click(Point(val x, _)) -> x * 10; Event.Key('q') -> -1; Event.Key(_) -> -2 }` are declared and a program prints `f(Event.Click(Point(0, 7)))`, `f(Event.Click(Point(2, 7)))`, `f(Event.Key('q'))` and `f(Event.Key('w'))`
- **THEN** it prints `7`, `20`, `-1` and `-2`

#### Scenario: Writing a payload through a mutable binding
- **WHEN** `enum Counter { Running(Int), Stopped }`, `fun tick(c: &mut Counter) { when (c) { Counter.Running(val n) -> *n += 1; Counter.Stopped -> {} } }` and `fun value(c: &Counter): Int = when (c) { Counter.Running(val n) -> n; Counter.Stopped -> -1 }` are declared and `fun main() { var c = Counter.Running(1); tick(&mut c); tick(&mut c); println(value(&c)) }` runs
- **THEN** it prints `3`

#### Scenario: Binding the whole subject
- **WHEN** `enum Note { Text(String), Empty }`, `fun keep(n: Note): Note = when (n) { Note.Empty -> Note.Empty; val other -> other }` and `fun text(n: &Note): String = when (n) { Note.Text(val s) -> s.clone(); Note.Empty -> "" }` are declared and `fun main() { println(text(&keep(Note.Text("kept")))) }` runs with `prism run --check-allocations`
- **THEN** it prints `kept` and exits with status 0, reporting no leak and no invalid free

### Requirement: Guards Run After Their Pattern Matches
A guard MUST run only when its pattern matched, after the tests of that pattern and before the next pattern is tested. A false guard MUST let testing continue with the next pattern, the subject unchanged.

#### Scenario: Guard order and fallthrough
- **WHEN** `enum Box { Of(Int), Empty }`, `fun big(n: Int): Bool { println(n); return n > 9 }` and `fun f(b: Box): Int = when (b) { Box.Empty -> 0; Box.Of(val n) if big(n) -> 1; Box.Of(_) -> 2 }` are declared and a program prints `f(Box.Empty)`, `f(Box.Of(10))` and `f(Box.Of(3))`
- **THEN** it prints `0`; then `10` and `1`; then `3` and `2`

#### Scenario: Alternatives with a guard
- **WHEN** `enum Shape { Circle(Int), Square(Int) }` and `fun f(s: Shape): Int = when (s) { Shape.Circle(val d), Shape.Square(val d) if d > 1 -> d; else -> 0 }` are declared and a program prints `f(Shape.Circle(5))`, `f(Shape.Square(5))` and `f(Shape.Square(1))`
- **THEN** it prints `5`, `5` and `0`

### Requirement: Taken-Apart Values Release Each Part Once
When a value is taken apart, each moved part MUST be owned by its binding from then on, and each part no binding takes MUST be dropped where the branch or the enclosing block ends, so every allocation the value owned is freed exactly once.

#### Scenario: Taking strings apart
- **WHEN** `enum Note { Pair(String, String), Empty }` and `fun first(n: Note): String = when (n) { Note.Pair(val a, _) -> a; Note.Empty -> "" }` are declared and `fun main() { println(first(Note.Pair("left", "right"))) }` runs with `prism run --check-allocations`
- **THEN** it prints `left` and exits with status 0, reporting no leak and no invalid free

#### Scenario: Destructuring a consuming receiver
- **WHEN** `struct Account { val name: String, val bio: String, val id: Int }` and `consuming fun Account.label(): String { val (name, id) = this; return name }` are declared and `fun main() { val a = Account("ada", "math", 1); println(a.label()) }` runs with `prism run --check-allocations`
- **THEN** it prints `ada` and exits with status 0, reporting no leak and no invalid free

#### Scenario: Borrowing leaves the subject whole
- **WHEN** `enum Note { Text(String), Empty }`, `fun size(s: &String): Int = s.length` and `fun main() { val n = Note.Text("abc"); val k = when (&n) { Note.Text(val s) -> size(s); Note.Empty -> 0 }; println(k); val m = n }` run with `prism run --check-allocations`
- **THEN** it prints `3` and exits with status 0, reporting no leak and no invalid free

### Requirement: Boxes Hold Their Contents
`Heap(v)` MUST give a box holding `v`, and every read through the box (a field, an operator, a copy-out, a borrow of the contents, a pattern) MUST read the value it holds. Each box MUST be freed exactly once: by its drop, by `unbox()`, or when it is taken apart.

#### Scenario: Evaluating an expression tree
- **WHEN** `enum Expr { Lit(Int), Add(Heap<Expr>, Heap<Expr>), Mul(Heap<Expr>, Heap<Expr>) }` and `fun eval(e: &Expr): Int = when (e) { Expr.Lit(val n) -> n; Expr.Add(val l, val r) -> eval(l) + eval(r); Expr.Mul(val l, val r) -> eval(l) * eval(r) }` are declared and `fun main() { val e = Expr.Add(Heap(Expr.Lit(2)), Heap(Expr.Mul(Heap(Expr.Lit(3)), Heap(Expr.Lit(4))))); println(eval(e)) }` runs with `--check-allocations`
- **THEN** it prints `14`, writes nothing to stderr and exits with status 0

#### Scenario: Summing a linked list
- **WHEN** `struct Node { val value: Int, val next: Heap<Node>? }` and `fun Node.sum(): Int = value + (next?.sum() ?: 0)` are declared and `fun main() { var list: Heap<Node>? = null; for (i in 1..4) { list = Heap(Node(i, list)) }; println(list?.sum() ?: 0) }` runs with `--check-allocations`
- **THEN** it prints `10`, writes nothing to stderr and exits with status 0

#### Scenario: Measuring a tree
- **WHEN** `struct Tree { val value: Int, val left: Heap<Tree>?, val right: Heap<Tree>? }`, `fun leaf(v: Int): Heap<Tree> = Heap(Tree(v, null, null))`, `fun Tree.depth(): Int { val l = left?.depth() ?: 0; val r = right?.depth() ?: 0; return 1 + (if (l > r) l else r) }` and `fun valueOf(t: (&Tree)?): Int = t?.value ?: 0` are declared and `fun main() { val t = Tree(1, Heap(Tree(2, leaf(3), null)), leaf(4)); println(t.depth()); println(valueOf(t.left)); println(t.left?.left?.value ?: 0); println(t.right?.left?.value ?: 0) }` runs with `--check-allocations`
- **THEN** it prints `3`, `2`, `3` and `0`, writes nothing to stderr and exits with status 0

#### Scenario: Reading boxed scalars
- **WHEN** `fun show(n: &Int): Int = n * 10` is declared and `fun main() { val h = Heap(4); val n: Int = h; println(h + n); println(show(h)); println(h.toString() + "!"); println(h == Heap(4)) }` runs with `--check-allocations`
- **THEN** it prints `8`, `40`, `4!` and `true`, writes nothing to stderr and exits with status 0

### Requirement: Writing a Box's Contents Keeps the Box
`*h = v` MUST drop the box's old contents and move `v` into the same allocation, so that every reader of the box sees `v`, and MUST neither allocate nor free the box. Assigning a new box to a box place MUST drop the old box.

#### Scenario: Writing boxed strings
- **WHEN** `fun set(r: &mut Heap<String>, v: String) { **r = v }` is declared and `fun main() { var h = Heap(1.toString()); *h = 2.toString(); set(&mut h, 3.toString()); println(h); h = Heap(4.toString()); println(h) }` runs with `--check-allocations`
- **THEN** it prints `3` and then `4`, writes nothing to stderr and exits with status 0

### Requirement: Unboxing Moves the Contents Out
`h.unbox()` MUST give the value the box holds and free the box without dropping that value, and a `consuming fun` called through boxes MUST receive the contents, each box freed. `h?.unbox()` MUST give `null` for a `null` box.

#### Scenario: Unboxing and consuming through a box
- **WHEN** `struct User { val name: String }` and `consuming fun User.take(): String { val (name) = this; return name }` are declared and `fun main() { val u = Heap(User(1.toString())).unbox(); println(u.name); val h = Heap(Heap(User(2.toString()))); println(h.take()); val n: Heap<User>? = null; println(n?.unbox() == null) }` runs with `--check-allocations`
- **THEN** it prints `1`, `2` and `true`, writes nothing to stderr and exits with status 0

### Requirement: Dropping and Cloning Boxes
Dropping a box MUST drop its contents and then free it. Cloning a box MUST give a new box holding a clone of the contents, sharing no memory with the original, so that writing or dropping either leaves the other unchanged.

#### Scenario: Dropping a recursive value
- **WHEN** `enum Doc { Text(String), Pair(Heap<Doc>, Heap<Doc>) }` is declared and `fun main() { var i = 0; while (i < 100) { val d = Doc.Pair(Heap(Doc.Text(i.toString())), Heap(Doc.Pair(Heap(Doc.Text("x")), Heap(Doc.Text(i.toString()))))); i += 1 }; println(i) }` runs with `--check-allocations`
- **THEN** it prints `100`, writes nothing to stderr and exits with status 0

#### Scenario: A cloned box is independent
- **WHEN** `struct Node : Clone { var value: Int, val next: Heap<Node>? }` is declared and `fun main() { var a = Heap(Node(1, Heap(Node(2, null)))); val b = a.clone(); a.value = 5; println(a.value); println(b.value); println(b.next?.value ?: 0) }` runs with `--check-allocations`
- **THEN** it prints `5`, `1` and `2`, writes nothing to stderr and exits with status 0

#### Scenario: A box of a zero-sized value
- **WHEN** `struct Marker : Copy {}` is declared and `fun main() { val h = Heap(Marker()); val g = h.clone(); val m = g.unbox(); println(h == Heap(m)) }` runs with `--check-allocations`
- **THEN** it prints `true`, writes nothing to stderr and exits with status 0

### Requirement: Boxes Compare Their Contents
`a == b` on boxes MUST compare the values they hold structurally, through any depth of boxes, never their addresses, and `!=` MUST be its negation.

#### Scenario: Comparing recursive values
- **WHEN** `enum Expr { Lit(Int), Add(Heap<Expr>, Heap<Expr>) }` and `fun sum(a: Int, b: Int): Expr = Expr.Add(Heap(Expr.Lit(a)), Heap(Expr.Lit(b)))` are declared and `fun main() { println(sum(1, 2) == sum(1, 2)); println(sum(1, 2) == sum(2, 1)); println(sum(1, 2) != Expr.Lit(3)) }` runs with `--check-allocations`
- **THEN** it prints `true`, `false` and `true`, writes nothing to stderr and exits with status 0

#### Scenario: A box holding NaN
- **WHEN** `fun main() { val h = Heap(0.0 / 0.0); println(h == h) }` runs
- **THEN** it prints `false`

### Requirement: Taking Apart Through a Box Frees the Box
When a pattern takes a value apart through a box, the box MUST be freed and the contents' parts bound or dropped as for any value taken apart, each exactly once.

#### Scenario: Consuming a linked list
- **WHEN** `struct Node { val value: Int, val next: Heap<Node>? }` and `fun total(list: Heap<Node>?): Int = when (list) { null -> 0; Node(val v, val rest) -> v + total(rest) }` are declared and `fun main() { println(total(Heap(Node(1, Heap(Node(2, Heap(Node(3, null)))))))) }` runs with `--check-allocations`
- **THEN** it prints `6`, writes nothing to stderr and exits with status 0

#### Scenario: Simplifying an expression tree
- **WHEN** `enum Expr { Lit(Int), Name(String), Add(Heap<Expr>, Heap<Expr>) }` and `fun simplify(e: Expr): Expr = when (e) { Expr.Add(Expr.Lit(0), val r) -> r.unbox(); Expr.Add(Expr.Name(val n), Expr.Lit(0)) -> Expr.Name(n); else -> e }` are declared and `fun main() { val a = simplify(Expr.Add(Heap(Expr.Lit(0)), Heap(Expr.Lit(7)))); val b = simplify(Expr.Add(Heap(Expr.Name(1.toString())), Heap(Expr.Lit(0)))); println(a == Expr.Lit(7)); println(b == Expr.Name("1")) }` runs with `--check-allocations`
- **THEN** it prints `true` twice, writes nothing to stderr and exits with status 0

### Requirement: Templates Give the Text of Their Parts
A string template MUST evaluate to a new string holding, in order, its text runs and the text of each part: a `String` part's text, the text that `print` writes for a scalar part, and the result of `toString()` for a part of another type. A template MUST leave its parts unchanged.

#### Scenario: Names and expressions in templates
- **WHEN** `fun main() { val count = 3; val name = "Ada"; println("Count: $count"); println("${count * 2} items for $name's team"); println("$name$count"); println("${if (count > 1) "many ($count)" else "one"}") }` runs
- **THEN** it prints `Count: 3`, `6 items for Ada's team`, `Ada3` and `many (3)`

#### Scenario: Scalars in templates print as print does
- **WHEN** `fun main() { val n = -42; val d = 1.0E7; println("$n|$d|${0.1 + 0.2}|${n > 0}|${'é'}|${4.9E-324}") }` runs
- **THEN** it prints `-42|1.0E7|0.30000000000000004|false|é|4.9E-324`

#### Scenario: Dollar signs that start no part
- **WHEN** `fun main() { val count = 2; println("\$count costs $5, $ 6 or ${count}$") }` runs
- **THEN** it prints `$count costs $5, $ 6 or 2$`

#### Scenario: Nested templates and braces
- **WHEN** `fun describe(n: Int): String = when (n) { 0 -> "none"; 1 -> "one {item}"; else -> "${n} ${if (n > 9) "many" else "few"} items" }` is declared and `fun main() { println("[${describe(0)}] [${describe(1)}] [${describe(12)}]") }` runs
- **THEN** it prints `[none] [one {item}] [12 many items]`

#### Scenario: Templates with toString extensions
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }`, `struct User { val name: String, val home: Point }`, `fun Point.toString(): String = "($x, $y)"` and `fun User.toString(): String = "$name at $home"` are declared and `fun main() { val u = User("Ada" + "!", Point(1, 2)); println("user: $u"); println(u.name) }` runs
- **THEN** it prints `user: Ada! at (1, 2)` and then `Ada!`

### Requirement: Template Parts Are Evaluated Once, Left to Right
The parts of a template MUST be evaluated left to right, each once, and every temporary a template makes MUST be freed by the end of the enclosing statement.

#### Scenario: Template parts are evaluated left to right
- **WHEN** `fun bump(r: &mut Int): Int { *r = r + 1; return r }` is declared and `fun main() { var n = 1; println("$n ${bump(&mut n)} $n") }` runs
- **THEN** it prints `1 2 2`

#### Scenario: Templates free their temporaries and results
- **WHEN** `fun main() { var i = 0; var all = ""; while (i < 3) { val line = "line ${i.toString() + "."} of ${"" + "3"}"; println(line); all = "$all$line;"; i += 1 }; println(all.length) }` runs with `--check-allocations`
- **THEN** it prints `line 0. of 3`, `line 1. of 3`, `line 2. of 3` and `39`, writes nothing to stderr and exits with status 0

### Requirement: Instances Drop and Clone Type-Parameter Values
In an instance, a value of a type parameter's type MUST be dropped, moved and copied as a value of the type argument is: dropping it runs the argument's drop glue and hooks, a move transfers its storage, and a `clone()` under a `Clone` bound builds a value that shares no storage with the original, through the argument's clone hooks if it has any. A value whose argument owns nothing and has no drop hook in it MUST drop without running any code.

#### Scenario: Dropping and cloning strings through generic code
- **WHEN** `struct Pair<A, B>(val a: A, val b: B)`, `fun <T> pick(a: T, b: T, first: Bool): T = if (first) a else b`, `fun <T> discard(x: T) {}` and `fun <T : Clone> both(x: &T): Pair<T, T> = Pair(x.clone(), x.clone())` are declared and `fun main() { println(pick("a", "b", false)); discard("c" + "d"); val p = both(&("e" + "f")); println(p.a + p.b) }` runs under `prism run --check-allocations`
- **THEN** the program prints `b` and `efef`, reports no live allocation and no double free, and exits with status 0

#### Scenario: Generic code over structs that own strings
- **WHEN** `struct User : Clone { val name: String }`, `struct Box<T>(val v: T)` and `fun <T> unwrap(b: Box<T>): T { val (v) = b; return v }` are declared and `fun main() { val u = unwrap(Box(User("ada"))); println(u.name); val c = unwrap(Box(Box(u.clone()))); println(c.v.name) }` runs under `prism run --check-allocations`
- **THEN** the program prints `ada` twice, reports no live allocation and exits with status 0

### Requirement: Drop Hooks Run Before the Value's Parts
Dropping a value whose type has a drop hook (`ownership`) MUST call the hook with a mutable borrow of the value, and then drop the value's parts as its type's drop does: a struct's fields in declaration order, an enum's payloads of its current variant in order. Hooks MUST run where the drops of the elaborated MIR run: locals in reverse order of creation where their scope ends, temporaries at the end of their statement.

#### Scenario: Locals run their hooks in reverse order
- **WHEN** `struct Noisy { val name: String }` and `operator mut fun Noisy.drop() { println("drop " + name) }` are declared and `fun main() { val a = Noisy("a"); val b = Noisy("b"); println("end") }` runs with `--check-allocations`
- **THEN** it prints `end`, `drop b` and `drop a`, and exits with status 0

#### Scenario: A temporary runs its hook at the end of its statement
- **WHEN** with that `Noisy`, `fun main() { println(Noisy("t").name.length); println("next") }` runs with `--check-allocations`
- **THEN** it prints `1`, `drop t` and `next`

#### Scenario: A hook runs before the hooks of its fields
- **WHEN** with that `Noisy`, `struct Pair { val first: Noisy, val second: Noisy }` and `operator mut fun Pair.drop() { println("drop pair of " + first.name) }` are declared and `fun main() { val p = Pair(Noisy("1"), Noisy("2")) }` runs with `--check-allocations`
- **THEN** it prints `drop pair of 1`, `drop 1` and `drop 2`

#### Scenario: An enum's hook runs before its payloads
- **WHEN** with that `Noisy`, `enum Slot { Full(Noisy), Empty }` and `operator mut fun Slot.drop() { println("drop slot") }` are declared and `fun main() { val a = Slot.Full(Noisy("x")); val b = Slot.Empty }` runs with `--check-allocations`
- **THEN** it prints `drop slot`, `drop slot` and `drop x`

#### Scenario: A hook may change its value before its parts are dropped
- **WHEN** with that `Noisy`, `struct Guard { var inner: Noisy }` and `operator mut fun Guard.drop() { inner = Noisy("replaced") }` are declared and `fun main() { val g = Guard(Noisy("first")) }` runs with `--check-allocations`
- **THEN** it prints `drop first` and `drop replaced`, and exits with status 0

### Requirement: Moved Values Run No Drop Hook
A value moved out of its owner MUST NOT run its hook where the owner's scope ends; it MUST run it where its last owner drops it. A value moved on some paths only MUST run its hook at its scope end exactly on the paths where it was not moved. An assignment MUST run the old value's hook before the new value is written, and only when an old value is present.

#### Scenario: A value moved into a function runs its hook there
- **WHEN** with the `Noisy` of "Locals run their hooks in reverse order", `fun consume(n: Noisy) { println("consume " + n.name) }` is declared and `fun main() { val n = Noisy("a"); consume(n); println("after") }` runs with `--check-allocations`
- **THEN** it prints `consume a`, `drop a` and `after`

#### Scenario: A conditionally moved value runs its hook only if present
- **WHEN** with that `Noisy` and `consume`, `fun f(c: Bool) { val n = Noisy("x"); if (c) consume(n); println("end f") }` is declared and `fun main() { f(true); f(false) }` runs with `--check-allocations`
- **THEN** it prints `consume x`, `drop x`, `end f`, `end f` and `drop x`

#### Scenario: Assigning runs the old value's hook
- **WHEN** with that `Noisy` and `consume`, `fun main() { var n = Noisy("a"); n = Noisy("b"); consume(n); n = Noisy("c"); println("end") }` runs with `--check-allocations`
- **THEN** it prints `drop a`, `consume b`, `drop b`, `end` and `drop c`: assigning `c` over the moved `n` runs no hook

#### Scenario: A returned value runs its hook in the caller
- **WHEN** with that `Noisy`, `fun make(): Noisy { val n = Noisy("m"); println("made"); return n }` is declared and `fun main() { val m = make(); println("got") }` runs with `--check-allocations`
- **THEN** it prints `made`, `got` and `drop m`

### Requirement: Drop Hooks Run Wherever Values Are Dropped
A value with a drop hook MUST run it exactly once when it is dropped as a field or payload of a value without a hook, as a nullable's payload, a list element (in index order when the list is dropped, and when an element is overwritten), a box's contents, a capture a closure owns, or a type-parameter value of a generic instance. Unboxing or removing an element MUST move the value without running its hook.

#### Scenario: List elements run their hooks
- **WHEN** with the `Noisy` of "Locals run their hooks in reverse order", `fun main() { var xs = listOf(Noisy("1"), Noisy("2"), Noisy("3")); xs[0] = Noisy("4"); val second = xs.removeAt(1); println("end") }` runs with `--check-allocations`
- **THEN** it prints `drop 1`, `end`, `drop 2`, `drop 4` and `drop 3`

#### Scenario: Box contents and fields run their hooks
- **WHEN** with that `Noisy`, `struct Holder { val n: Noisy, val tag: Int }` is declared and `fun main() { val h = Heap(Noisy("boxed")); val o: Noisy? = Noisy("maybe"); val none: Noisy? = null; val held = Holder(Noisy("held"), 1); val out = Heap(Noisy("out")).unbox(); println("end") }` runs with `--check-allocations`
- **THEN** it prints `end`, `drop out`, `drop held`, `drop maybe` and `drop boxed`

#### Scenario: A closure's owned capture runs its hook with the closure
- **WHEN** with that `Noisy`, `fun show(n: &Noisy) { println(n.name) }` and `fun keep(): () -> Unit { val n = Noisy("c"); return { show(n) } }` are declared and `fun main() { val f = keep(); f(); println("end") }` runs with `--check-allocations`
- **THEN** it prints `c`, `end` and `drop c`: the closure owns `n`, which it lends whole (a closure reading only `n.name` would share the string, and `n` would be dropped when `keep` returns)

#### Scenario: An instance runs the hook of its type argument
- **WHEN** with that `Noisy`, `fun <T> discard(x: T) {}` and `fun <T> pick(a: T, b: T, first: Bool): T = if (first) a else b` are declared and `fun main() { discard(Noisy("g")); val p = pick(Noisy("a"), Noisy("b"), true); println("end") }` runs with `--check-allocations`
- **THEN** it prints `drop g`, `drop b`, `end` and `drop a`

### Requirement: A Closure Keeps Only What It Captures by Value
A closure MUST keep, and drop with its environment, only the values it captures by value. A binding of which an owning closure copies only `Copy` paths MUST stay owned by its scope, and MUST run its hook where that scope ends, even while the closure lives on.

#### Scenario: A binding whose field a closure copies is dropped by its scope
- **WHEN** `struct Ticket { val id: Int }` and `operator mut fun Ticket.drop() { println("drop ticket") }` are declared, `fun make(t: Ticket): () -> Int = { t.id }` is declared and `fun main() { val f = make(Ticket(7)); println("made"); println(f()) }` runs with `--check-allocations`
- **THEN** it prints `drop ticket`, `made` and `7`: the closure copied `t.id`, so `t` was dropped when `make` returned

### Requirement: Clone Hooks Run Wherever Values Are Cloned
`x.clone()` of a type with a clone hook MUST call the hook with a shared borrow of `x` and give its result. Cloning a value that holds such a type as a field, payload, nullable payload, list element or box contents MUST clone that part by its hook, in the order the parts are cloned, and an instance's `clone()` of a type-parameter value MUST call the type argument's hook.

#### Scenario: Cloning through a hook
- **WHEN** `struct Ticket : Clone { val id: Int }` and `operator fun Ticket.clone(): Ticket { println("clone " + id.toString()); return Ticket(id + 100) }` are declared and `fun main() { val a = Ticket(1); val b = a.clone(); println(b.id); println(a.id) }` runs with `--check-allocations`
- **THEN** it prints `clone 1`, `101` and `1`

#### Scenario: Parts are cloned by their hooks
- **WHEN** with that `Ticket`, `struct Pass : Clone { val ticket: Ticket, val owner: String }` and `fun <T : Clone> copyOf(x: &T): T = x.clone()` are declared and `fun main() { val p = Pass(Ticket(2), "ada").clone(); println(p.ticket.id); val xs = listOf(Ticket(3), Ticket(4)).clone(); println(xs[1].id); val h = Heap(Ticket(5)).clone(); println(h.id); println(copyOf(&Ticket(6)).id) }` runs with `--check-allocations`
- **THEN** it prints `clone 2`, `102`, `clone 3`, `clone 4`, `104`, `clone 5`, `105`, `clone 6` and `106`

### Requirement: Drop Hooks Release Runtime Resources
A type whose value holds a handle to a runtime resource MUST be able to release it in its drop hook and acquire a new one in its clone hook, so that under `--check-allocations` a program using it reports no live resource, whether its values end in locals, lists, boxes, fields or clones.

#### Scenario: A session type disposes its composition
- **WHEN** a file with `import /prism/composer` declares `struct Session : Clone { val id: Int }`, `fun open(): Session = Session(startComposition { k -> })`, `operator mut fun Session.drop() { disposeComposition(id) }` and `operator fun Session.clone(): Session = open()`, and `fun main() { val a = open(); val b = a.clone(); val all = listOf(open(), open()); val boxed = Heap(open()); println("done") }` runs with `--check-allocations`
- **THEN** it prints `done`, writes nothing to stderr and exits with status 0

#### Scenario: Without the hook the session leaks its composition
- **WHEN** the same file declares no drop or clone hook and no `: Clone` marker, and `fun main() { val a = open(); println("done") }` runs with `--check-allocations`
- **THEN** it prints `done`, stderr is exactly `allocation check: compositions still live at exit: 1` and a newline, and the exit status is 102

### Requirement: A Runtime Error in a Hook Ends the Program
A runtime error raised in a hook MUST end the program as any runtime error does (status 101, located in the hook), and no further drop or hook MUST run. Ending the program with `exitProcess` MUST run no hook.

#### Scenario: A hook that divides by zero
- **WHEN** with the `Noisy` of "Locals run their hooks in reverse order", `fun zero(): Int = 0`, `struct Bomb { val n: Int }` and `operator mut fun Bomb.drop() { println(n / zero()) }` are declared and `fun main() { val a = Noisy("a"); val b = Bomb(1); println("end") }` runs
- **THEN** stdout is `end`, stderr holds `panic: division by zero` located at `n / zero()` in the hook, and the exit status is 101: `drop a` is never printed

#### Scenario: Exiting runs no hook
- **WHEN** with that `Noisy`, `fun main() { val n = Noisy("n"); println("bye"); exitProcess(3) }` runs with `import /prism/system`
- **THEN** stdout is `bye` and the exit status is 3

### Requirement: The Allocation Check Drops Top-Level Values
Under `--check-allocations`, when `main` returns, the check MUST drop each initialized top-level value in reverse order of initialization, running its hooks, before it reports, and drop in turn any value initialized meanwhile. Reading a top-level value it dropped MUST raise the runtime error `top-level value '<name>' read after the allocation check dropped it`. Without the option, no top-level value is dropped and no hook of one runs.

#### Scenario: A top-level value's hook runs under the check
- **WHEN** with the `Noisy` of "Locals run their hooks in reverse order", `val GLOBAL: Noisy = Noisy("global")` and `fun main() { println(GLOBAL.name) }` run with `--check-allocations`
- **THEN** it prints `global` and `drop global`, and exits with status 0

#### Scenario: Without the check a top-level value runs no hook
- **WHEN** the same program runs without `--check-allocations`
- **THEN** it prints only `global` and exits with status 0

#### Scenario: A hook reading a top-level value the check dropped
- **WHEN** with that `Noisy`, `struct Reader { val n: Int }`, `operator mut fun Reader.drop() { println(A.name) }`, `val B: Reader = Reader(1)`, `val A: Noisy = Noisy("a")` and `fun main() { println(B.n); println(A.name) }` run with `--check-allocations`
- **THEN** stdout holds `1`, `a` and `drop a`, stderr holds `panic: top-level value 'A' read after the allocation check dropped it` located at `A.name` in the hook, and the exit status is 101

### Requirement: Nullable Type Arguments Flatten at Run Time
An instance whose type argument for `T` is nullable MUST treat `T?` as that argument: a `T` wrapped into a `T?` is the same value, `null` included, a `T?` compared with `null` tests the argument's own tag, and `?:` on a `T` or a `T?` takes its fallback exactly when the value is `null`.

#### Scenario: Wrapping a nullable argument keeps null
- **WHEN** `fun <T> wrap(a: T): T? = a` and `fun <T> isNull(a: T?): Bool = a == null` are declared and `fun main() { println(isNull(wrap<Int?>(null))); println(isNull(wrap<Int?>(1))); println(isNull<Int>(null)); println(wrap<String?>("s") ?: "none") }` runs
- **THEN** the program prints `true`, `false`, `true` and `s`

### Requirement: Generic Default Values Run Per Instance
A default value of a generic function MUST be evaluated by an instance of its generator for the call's type arguments, with the earlier arguments the call passed.

#### Scenario: A default value of a generic function
- **WHEN** `fun <T : Copy> pad(x: T, y: T = x): T = y` is declared and `fun main() { println(pad(1)); println(pad(true, false)); println(pad('c')) }` runs
- **THEN** the program prints `1`, `false` and `c`

### Requirement: Generic Recursive Data Runs
Generic structs and enums that reach themselves through `Heap<T>` with the same type arguments MUST run through generic functions and extensions, with every box freed exactly once.

#### Scenario: A generic linked list
- **WHEN** `enum Chain<T> { Cons(T, Heap<Chain<T>>), Nil }`, `fun <T> Chain<T>.size(): Int = when (this) { Chain.Cons(_, val rest) -> 1 + rest.size(), Chain.Nil -> 0 }` and `fun <T> push(list: Chain<T>, x: T): Chain<T> = Chain.Cons(x, Heap(list))` are declared and `fun main() { val empty: Chain<String> = Chain.Nil; val names = push(push(empty, "a"), "b"); val none: Chain<Int> = Chain.Nil; val numbers = push(none, 1); println(names.size()); println(numbers.size()) }` runs under `prism run --check-allocations`
- **THEN** the program prints `2` and `1`, reports no live allocation and exits with status 0

### Requirement: Runtime Errors in an Instance Name the Generic's Source
A runtime error raised by an instance MUST be reported at the location in the generic's own file that raised it, whichever file called the instance.

#### Scenario: Division by zero in an imported generic
- **WHEN** `lib/math.prism` declares `public fun <T> ratio(x: T, a: Int, b: Int): Int = a / b` on line 2, with `a / b` starting at column 51, and `app/main.prism` imports `/lib/math` and declares `fun main() { println(ratio("x", 1, 0)) }`
- **THEN** stderr is exactly `panic: division by zero` and `  at lib/math.prism:2:51`, each followed by a newline, and the exit status is 101

### Requirement: Calling a Function Value Runs Its Closure
Calling a function value, also through references and boxes, MUST run the body of the closure, function or variant constructor it was made from, with the call's arguments, and give that body's result.

#### Scenario: Calling a closure passed to a function
- **WHEN** `fun apply(f: (Int, Int) -> Int): Int = f(3, 4)` is declared and `fun main() { println(apply { a, b -> a * b }) }` runs
- **THEN** it prints `12` and exits with status 0

#### Scenario: Calling a closure held in a local
- **WHEN** `fun main() { val inc: (Int) -> Int = { n -> n + 1 }; println(inc(1)); println(inc(inc(5))) }` runs
- **THEN** it prints `2` and then `7`

#### Scenario: A closure returning a string
- **WHEN** `fun make(f: () -> String): String = f()` is declared and `fun main() { println(make { "a" + "b" }) }` runs with `--check-allocations`
- **THEN** it prints `ab`, reports no live allocation and exits with status 0

#### Scenario: Calling a function value through a reference
- **WHEN** `enum Action { Run((Int) -> Int), Stop }`, `fun act(a: &Action): Int = when (a) { Action.Run(val f) -> f(5); Action.Stop -> 0 }` and `fun call(f: &(() -> Int)): Int = f()` are declared and `fun main() { println(act(Action.Run { n -> n * 3 })); val g: () -> Int = { 4 }; println(call(g)); println(call { 7 }); val h = Heap({ 6 }); println(h()) }` runs with `--check-allocations`
- **THEN** it prints `15`, `4`, `7` and `6`, reports no live allocation and exits with status 0

#### Scenario: Calling a function value given by an expression
- **WHEN** `fun main() { val opt: (() -> Int)? = null; println((opt ?: { 0 })()); val c = 1 > 0; val a: () -> Int = { 5 }; val b: () -> Int = { 6 }; println((if (c) a else b)()) }` runs with `--check-allocations`
- **THEN** it prints `0` and then `5`, reports no live allocation and exits with status 0: the callee is a temporary, which takes the value its `?:` or branch gives

### Requirement: Closures Use the Variables They Capture
A closure MUST read and write the captured variables themselves, not copies: it MUST see their values when it runs, and its writes MUST be seen by the enclosing body after the closure returns.

#### Scenario: Reading captured variables
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `fun main() { val a = 2; var b = 5; b = 6; println(run { a * 10 + b }) }` runs
- **THEN** it prints `26`

#### Scenario: Writing a captured variable
- **WHEN** `fun repeat(n: Int, f: () -> Unit) { var i = 0; while (i < n) { f(); i += 1 } }` is declared and `fun main() { var count = 0; repeat(3) { count += 1 }; println(count) }` runs
- **THEN** it prints `3`

#### Scenario: Writing a captured string
- **WHEN** `repeat` is declared as above and `fun main() { var s = "a"; repeat(2) { s = s + "b" }; println(s) }` runs with `--check-allocations`
- **THEN** it prints `abb`, reports no live allocation and exits with status 0

#### Scenario: Writing a field of a captured struct
- **WHEN** `repeat` is declared as above, `struct Counter { var n: Int }` is declared and `fun main() { var c = Counter(0); repeat(4) { c.n += 2 }; println(c.n) }` runs
- **THEN** it prints `8`

#### Scenario: Nested closures
- **WHEN** `repeat` is declared as above and `fun main() { var total = 0; repeat(2) { repeat(3) { total += 1 } }; println(total) }` runs
- **THEN** it prints `6`

#### Scenario: A closure returning a borrow of a capture
- **WHEN** `struct User { val name: String }` and `fun size(f: () -> &String): Int = f().length` are declared and `fun main() { val u = User("Ada"); println(size { &u.name }) }` runs with `--check-allocations`
- **THEN** it prints `3`, reports no live allocation and exits with status 0

### Requirement: Closures Use the Paths They Capture
A closure that borrows a captured path MUST read and write that place where it lives each time it is called, a closure that copies a captured path MUST read the value the path held when the closure was built, and one that captures a durable place as a pointer MUST reach that place each time it is called. None MUST take the path's binding, which its owner frees exactly once.

#### Scenario: A closure writes one field while another is written
- **WHEN** `struct P { var x: Int, var y: Int }` is declared and `fun main() { var p = P(1, 2); val bump = { p.x += 10 }; p.y += 1; bump(); bump(); println(p.x); println(p.y) }` runs with `--check-allocations`
- **THEN** stdout is `21` and then `3`, and the exit status is 0

#### Scenario: A copied path keeps the value it was built with
- **WHEN** `struct P { val x: Int }` and `fun make(p: &P): () -> Int = { p.x * 10 }` are declared and `fun main() { var p = P(1); val f = make(p); p = P(2); println(f()); println(p.x) }` runs with `--check-allocations`
- **THEN** stdout is `10` and then `2`, and the exit status is 0

#### Scenario: A closure copying a field leaves its binding to its owner
- **WHEN** `struct User { val id: Int, val name: String }` and `struct Button { val onClick: () -> Int }` are declared and `fun main() { val u = User(7, "a" + "b"); val b = Button({ u.id * 2 }); println(b.onClick()); println(u.name) }` runs with `--check-allocations`
- **THEN** stdout is `14` and then `ab`, no live allocation is reported, and the exit status is 0

#### Scenario: A handler writes a state field of a borrowed item
- **WHEN** `struct Todo { val id: Int, val done: MutableState<Bool> }`, `fun deliver(v: Bool, f: &(Bool) -> Unit) { f(v) }` and `fun toggle(todo: &Todo) { deliver(true, { todo.done.value = it }) }` are declared and `fun main() { val t = Todo(1, mutableStateOf(false)); toggle(t); println(t.done.value) }` runs with `--check-allocations`
- **THEN** stdout is `true`, and the exit status is 0: the closure, a temporary of its statement, borrows `todo`, and `t` frees the state once

### Requirement: Function Names and Variant Constructors Are Function Values
A top-level function, of the file or of an import, and a variant constructor used as a value MUST behave as a closure that calls the function, or builds the variant, with its arguments converted to the declared parameter types.

#### Scenario: A function passed as a value
- **WHEN** `fun double(n: Int): Int = n * 2` and `fun twice(f: (Int) -> Int, x: Int): Int = f(f(x))` are declared and `fun main() { println(twice(double, 3)) }` runs
- **THEN** it prints `12`

#### Scenario: An imported function passed as a value
- **WHEN** `lib/math.prism` declares `public fun triple(n: Int): Int = n * 3`, and `app/main.prism` imports `/lib/math` and declares `fun twice(f: (Int) -> Int, x: Int): Int = f(f(x))` and `fun main() { println(twice(triple, 1)) }`
- **THEN** `prism run app/main.prism` prints `9`

#### Scenario: A function taking a nullable used where an integer is passed
- **WHEN** `fun show(n: Int?) { println(n ?: 0) }` and `fun each(f: (Int) -> Unit) { f(4); f(5) }` are declared and `fun main() { each(show) }` runs
- **THEN** it prints `4` and then `5`

#### Scenario: A variant constructor passed as a value
- **WHEN** `enum Shape { Circle(Int), Dot }` and `fun build(f: (Int) -> Shape): Shape = f(3)` are declared and `fun main() { println(build(Shape.Circle) == Shape.Circle(3)) }` runs
- **THEN** it prints `true`

### Requirement: Function Values Are Held, Moved and Dropped Like Other Values
A function value MUST be storable in a struct field, an enum payload, a nullable, a local or a top-level `val`, and moved and returned like any value. Calling it after a move MUST run the same closure, and dropping it MUST release whatever it owns exactly once.

#### Scenario: A struct holding a function value
- **WHEN** `struct Task { val name: String, val run: () -> Int }` and `fun start(t: &Task): Int = t.run()` are declared and `fun main() { val t = Task("a".clone(), { 42 }); println(start(t)); val u = t; println(u.run()) }` runs with `--check-allocations`
- **THEN** it prints `42` twice, reports no live allocation and exits with status 0

#### Scenario: A nullable function value
- **WHEN** `fun call(f: (() -> Int)?): Int { val g = f ?: { 0 }; return g() }` is declared and `fun main() { println(call(null)); val f: () -> Int = { 5 }; println(call(f)) }` runs
- **THEN** it prints `0` and then `5`

#### Scenario: A function value in a top-level value
- **WHEN** `fun double(n: Int): Int = n * 2`, `val TWICE: (Int) -> Int = double`, `val SEVEN: () -> Int = { 7 }` and `fun main() { println(TWICE(4)); println(TWICE(5)); println(SEVEN()) }` are declared and run with `--check-allocations`
- **THEN** it prints `8`, `10` and `7`, reports no live allocation and exits with status 0

#### Scenario: Function values returned from a function
- **WHEN** `fun pick(big: Bool): (Int) -> Int { if (big) return { n -> n * 100 }; return { n -> n + 1 } }` is declared and `fun main() { val f = pick(true); val g = pick(false); println(f(2)); println(g(2)) }` runs
- **THEN** it prints `200` and then `3`

### Requirement: Closures Run in Generic Code and Default Values
A closure passed to a generic function, written inside a generic body or written in a parameter's default value MUST run as any closure does, at every instantiation.

#### Scenario: A generic function calling a closure
- **WHEN** `fun <T> apply(x: T, f: (T) -> T): T = f(x)` is declared and `fun main() { println(apply(2) { n -> n + 1 }); println(apply("a") { s -> s + "b" }) }` runs with `--check-allocations`
- **THEN** it prints `3` and then `ab`, reports no live allocation and exits with status 0

#### Scenario: A closure inside a generic body
- **WHEN** `fun run(g: () -> Int): Int = g()` and `fun <T : Copy> both(x: T, f: (T, T) -> Int): Int = run { f(x, x) }` are declared and `fun main() { println(both(4) { a, b -> a * b }) }` runs
- **THEN** it prints `16`

#### Scenario: A closure in a default value
- **WHEN** `fun greet(name: &String, format: (&String) -> String = { n -> "Hi " + n }): String = format(name)` is declared and `fun main() { println(greet("Ada")); println(greet("Bo") { n -> n + "!" }) }` runs with `--check-allocations`
- **THEN** it prints `Hi Ada` and then `Bo!`, reports no live allocation and exits with status 0

### Requirement: Runtime Errors Inside Closures Are Located in Them
A runtime error raised by a closure's body MUST report the location of the failing operation inside the closure, in the closure's file.

#### Scenario: Division by zero in a closure
- **WHEN** `app/main.prism` declares `fun run(f: () -> Int): Int = f()` on line 2 and `fun main() { val zero = 0; println(1); println(run { 10 / zero }) }` on line 3, with `10 / zero` starting at column 54
- **THEN** `prism run app/main.prism` prints `1` to stdout, stderr is exactly `panic: division by zero` and `  at app/main.prism:3:54`, each followed by a newline, and the exit status is 101

### Requirement: Closures That Own Their Captures Keep Them
A closure that owns its captures MUST keep the values it captured when it was built for as long as it lives, and each call MUST read those values, however many times it is called, wherever it is stored and after the function that built it has returned.

#### Scenario: A returned closure keeps what it captured
- **WHEN** `fun greeter(name: String): (String) -> String = { greeting -> greeting + ", " + name }` and `fun main() { val hello = greeter("Ada"); println(hello("Hello")); println(hello("Bye")) }` run with `--check-allocations`
- **THEN** it prints `Hello, Ada` and then `Bye, Ada`, reports no live allocation and exits with status 0

#### Scenario: A handler stored in a struct
- **WHEN** `struct Button { val label: String, val onClick: () -> Unit }`, `fun button(label: String, onClick: escaping () -> Unit): Button = Button(label, onClick)`, `fun click(b: &Button) { b.onClick() }` and `fun main() { val name = "Ada"; val b = button("Greet") { println("Hi " + name) }; click(b); click(b); println(b.label) }` run with `--check-allocations`
- **THEN** it prints `Hi Ada` twice and then `Greet`, reports no live allocation and exits with status 0

#### Scenario: A closure owning another closure
- **WHEN** `fun make(s: String): () -> Int = { s.length }`, `fun twice(g: escaping () -> Int): () -> Int = { g() * 2 }` and `fun main() { val h = twice(make("abc")); println(h()); println(h()) }` run with `--check-allocations`
- **THEN** it prints `6` twice, reports no live allocation and exits with status 0

#### Scenario: An owning closure in a default value
- **WHEN** `fun pick(a: Int, f: () -> Int = { a * 2 }): Int = f()` and `fun main() { println(pick(4)); println(pick(4) { 1 }) }` run with `--check-allocations`
- **THEN** it prints `8` and then `1`, reports no live allocation and exits with status 0

#### Scenario: Closures in generic and boxed values
- **WHEN** `struct Box<T>(val v: T)`, `fun <T> keep(x: T): T = x` and `fun main() { val s = "abc"; val b = Box(keep({ s.length })); println(b.v()); val t = "de"; val h = Heap({ t.length }); println(1) }` run with `--check-allocations`
- **THEN** it prints `3` and then `1`, reports no live allocation and exits with status 0

### Requirement: Owned Environments Are Freed Exactly Once
An owned environment MUST be freed exactly once, when the function value that owns it is dropped: at the end of its owner's scope, when the variable holding it is assigned another value, or with the struct, enum, box or nullable holding it, and its owned captures MUST be dropped with it.

#### Scenario: Reassigning a variable frees the old environment
- **WHEN** `fun make(s: String): () -> Int = { s.length }` and `fun main() { var h = make("a" + "b"); println(h()); h = make("cde"); println(h()) }` run with `--check-allocations`
- **THEN** it prints `2` and then `3`, reports no live allocation and exits with status 0

#### Scenario: A closure kept past its binding's block
- **WHEN** `fun main() { var h: () -> Int = { 0 }; var i = 0; while (i < 3) { val s = "a" + i.toString(); h = { s.length + 10 }; i += 1 }; println(h()) }` runs with `--check-allocations`
- **THEN** it prints `12`, reports no live allocation and exits with status 0

#### Scenario: A dropped struct frees its handler
- **WHEN** `struct Item { val name: String, val onSelect: () -> Int }` and `fun item(name: String): Item { val n = name.clone(); return Item(name, { n.length }) }` are declared and `fun main() { val a = item("x" + "yz"); println(a.onSelect()); val b = item("w"); println(b.name) }` run with `--check-allocations`
- **THEN** it prints `3` and then `w`, reports no live allocation and exits with status 0

### Requirement: Lists Hold Their Elements in Order
`listOf(e1, ..., en)` MUST evaluate its arguments left to right and give a list holding them in that order. `xs.size` MUST be the number of elements, `xs.indices` the range `0..<xs.size`, `isEmpty()` whether the size is 0 and `isNotEmpty()` its negation. `xs[i]` MUST read or write the element at index `i`, counting from 0, and an assignment to it MUST drop the old element.

#### Scenario: Reading a list
- **WHEN** `fun main() { val xs = listOf(5, 6, 7); println(xs.size); println(xs[2]); println(xs.isNotEmpty()); for (i in xs.indices) print(i); println() }` runs
- **THEN** it prints `3`, `7`, `true` and `012`

### Requirement: Mutating Members Keep the Other Elements in Order
`add(e)` MUST append `e`; `insert(i, e)` MUST place `e` at index `i`, moving the elements from `i` on one index up; `removeAt(i)` MUST give the element at `i`, moving the later elements one index down; `removeLast()` MUST give the last element; `reverse()` MUST reverse the order of the elements; and `clear()` MUST drop every element, leaving the list empty. Each MUST keep the relative order of the elements it does not move.

#### Scenario: Building and changing a list
- **WHEN** `fun show(xs: &List<Int>) { for (x in xs) print(x); println() }` is declared and `fun main() { var xs = listOf(1, 2, 3); xs.add(4); xs.insert(0, 0); show(xs); println(xs.removeAt(2)); println(xs.removeLast()); xs[0] = 9; xs[1] += 10; show(xs); xs.reverse(); show(xs); println(xs.size); xs.clear(); println(xs.isEmpty()) }` runs with `--check-allocations`
- **THEN** it prints `01234`, `2`, `4`, `9113`, `3119`, `3` and `true`, writes nothing to stderr and exits with status 0

#### Scenario: Lists of strings
- **WHEN** `fun main() { var names = listOf("a" + "da", "bob".clone()); names.add(3.toString()); names[1] = "eve".clone(); val first = names.removeAt(0); println(first); for (n in names) println(n); println(names[0].length) }` runs with `--check-allocations`
- **THEN** it prints `ada`, `eve`, `3` and `3`, writes nothing to stderr and exits with status 0

#### Scenario: Lists in structs and nested lists
- **WHEN** `struct Todo { val title: String, var done: Bool }` and `struct Model { var todos: List<Todo> }` are declared and `fun main() { var m = Model(listOf()); m.todos.add(Todo("write".clone(), false)); m.todos.add(Todo("test".clone(), false)); m.todos[1].done = true; for (t in m.todos) if (t.done) println(t.title); var grid = listOf(listOf(1), listOf<Int>()); grid[1].add(2); grid[0][0] = 3; println(grid[0][0] + grid[1][0]) }` runs with `--check-allocations`
- **THEN** it prints `test` and `5`, writes nothing to stderr and exits with status 0

### Requirement: List Indices Are Checked
An element access, `removeAt(i)` or `insert(i, e)` whose index is outside `0..<size` (for `insert`, outside `0..size`) MUST raise the runtime error "list index <i> out of range for size <n>", located at the access or the call, after the operands of the access or the call are evaluated and before the list changes. `removeLast()` on an empty list MUST raise the runtime error "removeLast() on an empty list".

#### Scenario: A list index out of range
- **WHEN** `fun main() { val xs = listOf(1, 2, 3); println(xs[0]); println(xs[3]) }` runs
- **THEN** stdout holds `1` and a newline, stderr holds `panic: list index 3 out of range for size 3` and the location of `xs[3]`, and the exit status is 101

#### Scenario: Negative indices and bad removals
- **WHEN** `fun main() { var xs = listOf(1); xs.removeAt(-1) }`, `fun main() { var xs = listOf(1); xs.insert(2, 5) }` or `fun main() { var xs = listOf<Int>(); xs.removeLast() }` runs
- **THEN** stderr holds `panic: list index -1 out of range for size 1`, `panic: list index 2 out of range for size 1` or `panic: removeLast() on an empty list` respectively, with the call's location, and the exit status is 101

### Requirement: Iterating a List Visits Each Element in Order
A `for` loop over a list MUST run its body once per element, in index order, with the variable referring to that element; `break` MUST leave the loop and `continue` go to the next element. Writes through a variable of a loop over `&mut xs` MUST change the elements of `xs`. A temporary list a loop iterates MUST be dropped after the loop ends.

#### Scenario: Summing, skipping and stopping
- **WHEN** `fun main() { val xs = listOf(1, 2, 3, 4, 5); var sum = 0; for (x in xs) { if (x == 2) continue; if (x == 5) break; sum += x }; println(sum) }` runs
- **THEN** it prints `8`

#### Scenario: Updating elements in a loop
- **WHEN** `fun main() { var xs = listOf(1, 2, 3); for (x in &mut xs) { *x *= 10 }; for (x in xs) print(x); println() }` runs with `--check-allocations`
- **THEN** it prints `102030`, writes nothing to stderr and exits with status 0

#### Scenario: Iterating a temporary list of strings
- **WHEN** `fun make(): List<String> = listOf(1.toString(), 2.toString())` is declared and `fun main() { for (s in make()) println(s) }` runs with `--check-allocations`
- **THEN** it prints `1` and `2`, writes nothing to stderr and exits with status 0

### Requirement: Lists Compare and Search by Element Equality
Two lists MUST be equal when they have the same size and their elements at each index are equal by `==` of the element type, and `!=` MUST be its negation. `indexOf(e)` MUST give the smallest index whose element equals `e`, or -1 when none does, and `contains(e)` whether there is one.

#### Scenario: Comparing and searching
- **WHEN** `struct P : Copy { val x: Int }` is declared and `fun main() { val a = listOf("a".clone(), "b".clone()); val b = listOf("a", "b"); println(a == b); println(a != listOf("a")); println(listOf(P(1), P(2)).indexOf(P(2))); println(a.contains("c")); println(listOf(listOf(1)) == listOf(listOf(1))) }` runs with `--check-allocations`
- **THEN** it prints `true`, `true`, `1`, `false` and `true`, writes nothing to stderr and exits with status 0

### Requirement: Lists Free Their Elements Exactly Once
Dropping a list MUST drop each of its elements once and free its buffer. Cloning a list MUST give a list of clones of its elements that shares no memory with the original, so that changing or dropping either leaves the other unchanged. Elements removed by `removeAt` or `removeLast` MUST be owned by the caller, and elements overwritten or cleared MUST be dropped when they are.

#### Scenario: Cloning a list is deep
- **WHEN** `fun main() { var a = listOf(listOf(1.toString())); val b = a.clone(); a[0][0] = 2.toString(); a[0].add(3.toString()); println(b[0][0]); println(b[0].size); println(a[0].size) }` runs with `--check-allocations`
- **THEN** it prints `1`, `1` and `2`, writes nothing to stderr and exits with status 0

#### Scenario: A tree of nodes with child lists
- **WHEN** `struct Node { val name: String, var children: List<Node> }` and `fun Node.count(): Int { var n = 1; for (c in children) n += c.count(); return n }` are declared and `fun main() { var root = Node("root".clone(), listOf()); root.children.add(Node("a".clone(), listOf(Node("b".clone(), listOf())))); root.children.add(Node("c".clone(), listOf())); println(root.count()) }` runs with `--check-allocations`
- **THEN** it prints `4`, writes nothing to stderr and exits with status 0

#### Scenario: Lists in generic code and top-level values
- **WHEN** `val primes = listOf(2, 3, 5)`, `fun <T> lastOf(xs: &List<T>): &T = &xs[xs.size - 1]` and `fun <T> pushAll(into: &mut List<T>, from: List<T>) { var source = from; source.reverse(); while (source.isNotEmpty()) into.add(source.removeLast()) }` are declared and `fun main() { var names = listOf("a".clone()); pushAll(&mut names, listOf("b".clone(), "c".clone())); println(lastOf(names)); println(lastOf(primes)); println(names.size) }` runs with `--check-allocations`
- **THEN** it prints `c`, `5` and `3`, writes nothing to stderr and exits with status 0

#### Scenario: A list of handlers
- **WHEN** `fun main() { var handlers = listOf<() -> Unit>(); handlers.add { println("one") }; handlers.add { println("two") }; for (h in handlers) h(); handlers.removeAt(0); handlers[0]() }` runs with `--check-allocations`
- **THEN** it prints `one`, `two` and `two`, writes nothing to stderr and exits with status 0

#### Scenario: Lists of enums and boxes
- **WHEN** `enum Shape { Circle(Int), Label(String) }` is declared and `fun main() { var shapes = listOf(Shape.Circle(1), Shape.Label("a".clone())); shapes.add(Shape.Label(2.toString())); var boxes = listOf(Heap(1), Heap(2)); boxes[0] = Heap(3); var total = 0; for (b in boxes) total += b; for (s in shapes) when (s) { Shape.Circle(val r) -> total += r; Shape.Label(val t) -> total += t.length }; println(total); println(shapes == listOf(Shape.Circle(1), Shape.Label("a"), Shape.Label("2"))) }` runs with `--check-allocations`
- **THEN** it prints `8` and `true`, writes nothing to stderr and exits with status 0

#### Scenario: Handlers that own their captures
- **WHEN** `fun makeHandler(label: String): () -> Unit = { println(label) }` is declared and `fun main() { var handlers = listOf<() -> Unit>(); for (i in 0..<3) handlers.add(makeHandler(i.toString())); val greeting = "hi".clone(); handlers.add { println(greeting) }; for (h in handlers) h(); handlers.clear(); println(handlers.size) }` runs with `--check-allocations`
- **THEN** it prints `0`, `1`, `2`, `hi` and `0`, writes nothing to stderr and exits with status 0, every closure's environment freed by `clear()`

### Requirement: Adding to a List Takes Amortized Constant Time
On a release build, `prism run` of a program that adds a million `Int`s to an empty list and then sums them MUST take under 20 ms of wall time, startup included, on a developer machine. A timing benchmark MUST report this time against the target; it MUST NOT fail a test run on the time alone.

#### Scenario: A million adds
- **WHEN** the ignored benchmark runs `prism run` on its program of a million `add`s on a release build
- **THEN** it reports the median and 90th percentile wall time over repeated runs against the 20 ms target, and fails on the time only when `PRISM_ASSERT_TIMING=1` is set

### Requirement: Closures With an Implicit Parameter Run Like Declared Ones
A closure using its implicit `it` MUST run exactly as the closure `{ it -> ... }`: each call binds `it` to the argument, a reference `it` reads and lends what the caller passed, an owned `it` is dropped when the call ends unless moved, and nested closures each read their own `it`.

#### Scenario: Iterating a list with an implicit parameter
- **WHEN** `fun <T> List<T>.forEach(f: (&T) -> Unit) { for (x in this) f(x) }` is declared and `fun main() { val xs = listOf(1, 2, 3); var total = 0; xs.forEach { total += it }; xs.forEach { println(it * 10) }; println(total) }` runs with `--check-allocations`
- **THEN** it prints `10`, `20`, `30` and then `6`, reports no live allocation and exits with status 0

#### Scenario: A generic higher-order function with an implicit parameter
- **WHEN** `fun <T, R> map(x: T, f: (T) -> R): R = f(x)` is declared and `fun main() { println(map(4) { it * it }); println(map("ab") { it + "!" }); println(map(7) { it.toString() + "?" }) }` runs with `--check-allocations`
- **THEN** it prints `16`, `ab!` and `7?`, reports no live allocation and exits with status 0

#### Scenario: An implicit reference parameter reads and lends its referent
- **WHEN** `struct Todo { val title: String; var done: Bool }`, `fun <T> List<T>.forEach(f: (&T) -> Unit) { for (x in this) f(x) }`, `mut fun <T> List<T>.edit(f: (&mut List<T>) -> Unit) { f(this) }` and `fun shout(s: &String): String = s + "!"` are declared, and `main` builds `var todos = listOf(Todo("a", false))`, runs `todos.edit { it.add(Todo("b", true)) }` and `todos.forEach { println(shout(it.title)); println(it.done) }`
- **THEN** it prints `a!`, `false`, `b!` and `true`, reports no live allocation and exits with status 0

#### Scenario: Nested closures with their own implicit parameters
- **WHEN** `fun <T> List<T>.forEach(f: (&T) -> Unit) { for (x in this) f(x) }` and `fun run(f: () -> Unit) { f() }` are declared and `fun main() { val rows = listOf("ab", "c"); val columns = listOf(1, 2); rows.forEach { val row = it; columns.forEach { println(row + it.toString()) }; run { println(it.length) } } }` runs with `--check-allocations`
- **THEN** it prints `ab1`, `ab2`, `2`, `c1`, `c2` and `1`, reports no live allocation and exits with status 0

### Requirement: A Run From Cached Code Behaves as a Cold Run
A program whose units and instances are loaded from the build cache MUST behave exactly as the same program compiled afresh: the same output, the same exit status, the same runtime errors at the same source locations, and the same result of the allocation check.

#### Scenario: A runtime error in a cached instance
- **WHEN** `lib/math.prism` declares `public fun <T> divide(x: T, n: Int): Int = 10 / n`, `app/main.prism` imports `/lib/math` and declares `fun main() { println(divide("a", 0)) }`, and `prism run app/main.prism` runs twice with the cache enabled
- **THEN** both runs print the same `panic: division by zero` diagnostic located in `lib/math.prism` at `10 / n` to stderr and exit with status 101

#### Scenario: Every executable fixture runs warm as cold
- **WHEN** each executable fixture is run with `prism run --check-allocations` on an empty cache and then again on the cache that run filled
- **THEN** the second run matches the same expected output and status, and writes no new entry

### Requirement: Runtime Errors in Library Code
A runtime error raised by code of a library module MUST name its location by the module path followed by `.prism` (`prism/collections.prism`) and the line and column of the failing operation in the library's source. Runtime errors raised by an intrinsic MUST be located at the call in the calling file.

#### Scenario: An overflow inside a library helper
- **WHEN** `fun main() { val xs = listOf(2147483647, 1); println(xs.sumOf { x -> x }) }` runs with `--check-allocations`
- **THEN** stdout is `-2147483648`, stderr is empty and the exit status is 0: the addition in `sumOf`'s body wraps, and library code raises no runtime error for it

#### Scenario: A division by zero inside a library module
- **WHEN** a Rust test adds the library module `prism/test`, whose line 3 declares `public fun half(n: Int, d: Int): Int = n / d`, and a program importing `/prism/test` runs `fun main() { println(half(1, 0)) }`
- **THEN** stderr holds `panic: division by zero` and `  at prism/test.prism:3:<column>`, the column of the division, and the exit status is 101

### Requirement: Receiver Lambdas Run as Closures Over Their Receiver
A lambda with a receiver MUST run as a closure whose first parameter is the receiver: each call binds `this` to the receiver passed, by `f(r, a)`, `r.f(a)` or `f(a)`, reads and writes through it as through an extension's `this`, and frees what it owns as any closure does.

#### Scenario: A builder with a mutable receiver
- **WHEN** `struct Builder { var lines: List<String> }`, `mut fun Builder.line(s: String) { lines.add(s) }` and `fun build(content: mut Builder.() -> Unit): List<String> { var b = Builder(listOf()); b.content(); content(&mut b); val (lines) = b; return lines }` are declared and `fun main() { var n = 0; val out = build { n += 1; line("a" + n.toString()); lines.add("b") }; out.forEach { println(it) } }` runs with `--check-allocations`
- **THEN** it prints `a1`, `b`, `a2` and `b`, reports no live allocation and exits with status 0

#### Scenario: Receiver function values called three ways
- **WHEN** `struct Counter { val n: Int }` and `fun Counter.twice(f: Counter.(Int) -> Int): Int = f(1) + f(this, 2)` are declared and `fun main() { val c = Counter(10); val f: Counter.(Int) -> Int = { n + it }; println(c.f(5)); println(f(c, 6)); println(c.twice(f)) }` runs with `--check-allocations`
- **THEN** it prints `15`, `16` and `23`, reports no live allocation and exits with status 0

#### Scenario: An escaping receiver lambda owns its captures
- **WHEN** `struct Scope : Copy { val depth: Int }`, `struct Section { val title: String, val content: Scope.() -> String }` and `fun section(title: String, content: escaping Scope.() -> String): Section = Section(title, content)` are declared and `fun main() { val mark = "!" + "?"; val s = section("intro") { "depth " + depth.toString() + mark }; println(s.title); println(s.content(Scope(2))); println(s.content(Scope(3))) }` runs with `--check-allocations`
- **THEN** it prints `intro`, `depth 2!?` and `depth 3!?`, reports no live allocation and exits with status 0

#### Scenario: A generic function with a receiver lambda
- **WHEN** `struct User { val name: String }` and `fun <T> with(receiver: &T, block: T.() -> String): String = block(receiver)` are declared and `fun main() { val u = User("Ada"); println(with(u) { name + "!" }); println(with(3) { (this * 2).toString() }) }` runs with `--check-allocations`
- **THEN** it prints `Ada!` and `6`, reports no live allocation and exits with status 0

### Requirement: Context Extensions Run the Extension of Their Context
A call of an extension with a context parameter MUST run the extension its context chose, with the candidate as its context parameter.

#### Scenario: A layout DSL with scoped modifiers
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct ColumnScope : Copy { val factor: Double }`, `struct RowScope : Copy {}`, `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)`, `context(scope: ColumnScope) fun Modifier.weight(w: Double): Modifier = Modifier(w * scope.factor)`, `fun Column(content: ColumnScope.() -> Unit) { println("column {"); content(ColumnScope(2.0)); println("}") }`, `fun Row(content: RowScope.() -> Unit) { println("row {"); RowScope().content(); println("}") }` and `fun Text(text: String, modifier: Modifier = Modifier(0.0)) { println(text + " " + modifier.fraction.toString()) }` are declared, and `fun main() { Column { Text("a", Modifier(0.0).weight(1.0)); Row { Text("b", Modifier(0.0).weight(1.0)); Text("c") }; listOf(3.0).forEach { Text("d", Modifier(0.0).weight(it)) } } }` runs with `--check-allocations`
- **THEN** it prints `column {`, `a 2.0`, `row {`, `b 1.0`, `c 0.0`, `}`, `d 6.0` and `}`, reports no live allocation and exits with status 0

### Requirement: Headless Runs
`prism run --headless[=<width>x<height>] [--events <script>] <file.prism>` MUST run the program with no window: `runApp` runs headless, in a window of the given size when one is given and of its own `width` and `height` otherwise. Without `--events`, `runApp` MUST compose and lay out its content and return. The options MUST come before the file, and `--events` without `--headless` MUST be a usage error with status 1.

#### Scenario: A headless run of the given size
- **WHEN** `prism run --headless=320x200 --events script main.prism` runs on `fun main() { runApp(width = 800, height = 600) { } }` with `import /prism/compose/ui`, and `script` holds `dump`
- **THEN** stdout is `window 320x200` and a newline, and the exit status is 0

#### Scenario: Events without headless mode
- **WHEN** `prism run --events script main.prism` runs
- **THEN** stderr holds the usage of `prism run`, nothing runs, and the exit status is 1

### Requirement: Event Scripts Are Parsed Before the Program Runs
`prism run` MUST read and parse the event script before it compiles or runs the program. A script it cannot read, or a line it cannot parse, MUST be reported on stderr as `Error: <script>:<line>: <message>`, with status 1 and without running the program.

#### Scenario: An unknown script command
- **WHEN** `prism run --headless --events events.txt main.prism` runs a program that prints before calling `runApp`, and `events.txt` holds `clik "+"` on its first line
- **THEN** stderr is exactly `Error: events.txt:1: unknown command 'clik'` and a newline, stdout is empty, and the exit status is 1

### Requirement: Screenshots of an App
`prism run --screenshot <file.png> <file.prism>`, in a build with the `window` feature, MUST write a PNG image of the app's final frame to `<file.png>` each time `runApp` returns, after the app's last event and before its composition is dropped. The image MUST be the final display list rasterized as a window draws it, at scale 1 in headless runs and at the window's scale factor otherwise, as 8-bit RGBA without premultiplied alpha. The option MUST come before the file.

#### Scenario: A headless screenshot
- **WHEN** `prism run --headless=40x30 --screenshot shot.png main.prism` runs on `fun main() { runApp { Box(modifier = Modifier.size(10.dp).background(Color.Red)) { } } }` with `import /prism/compose/ui`, `import /prism/compose/foundation` and `import /prism/compose/layout`
- **THEN** the exit status is 0, and `shot.png` is a 40 × 30 image whose pixels at columns 0 to 9 and rows 0 to 9 are `#FFFF0000` and whose other pixels are white

### Requirement: Screenshot Errors
`--screenshot` without a file name MUST be a usage error with status 1, and nothing MUST run. When the file cannot be written, the program MUST end with the runtime error `display error: cannot write the screenshot <file.png> (<reason>)`, without a location line and with status 101.

#### Scenario: A screenshot without a file name
- **WHEN** `prism run --screenshot` runs with nothing after the option
- **THEN** stderr holds the usage of `prism run`, nothing runs, and the exit status is 1

#### Scenario: A screenshot that cannot be written
- **WHEN** `prism run --headless --screenshot missing/shot.png main.prism` runs an app, and the directory `missing` does not exist
- **THEN** stderr ends with `panic: display error: cannot write the screenshot missing/shot.png (` followed by the platform's reason, `)` and a newline, and the exit status is 101

### Requirement: States Owned by Data Run
A state object held by a struct, a list element or a local MUST be created, read, written and borrowed in place like any value, and when its owner drops it, its value MUST be dropped and its observation record released exactly once.

#### Scenario: Items holding their own states
- **WHEN** `struct Todo { val id: Int, val done: MutableState<Bool> }` is declared and `main` builds `val todos = mutableStateListOf(Todo(1, mutableStateOf(false)), Todo(2, mutableStateOf(true)))`, runs `todos[0].done.value = true`, `val removed = todos.removeAt(1)`, `println(removed.done.value)`, `var left = 0`, `for (t in todos) { if (!t.done.value) { left += 1 } }` and `println(left)`, with `--check-allocations`
- **THEN** stdout is `true` and `0`, one per line, and the exit status is 0

#### Scenario: A state holding a composition
- **WHEN** `compose fun Empty() { }` and `fun main() { val s = mutableStateOf(composition { Empty() }) }` run with `--check-allocations`
- **THEN** the program exits with status 0: dropping the state disposes the composition before live compositions are counted

#### Scenario: A top-level state
- **WHEN** `val Count: MutableState<Int> = mutableStateOf(1)` and `fun main() { Count.value += 1; println(Count.value) }` run with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: Operator Functions Run as Calls
A program using arithmetic, unary, ordering, membership or `invoke` operators on types with operator functions MUST run each operator as a call of its function, with the result the function returns, and free every value it builds exactly once.

#### Scenario: Vector arithmetic runs
- **WHEN** a program declares `struct Vector2 : Copy { val x: Int, val y: Int }` with `operator` functions `plus`, `minus`, `times(k: Int)` and `unaryMinus` computing componentwise, and `fun Vector2.toString(): String = "($x, $y)"`, and prints `Vector2(1, 2) + Vector2(3, 4)`, `-Vector2(1, 2) * 3` and `Vector2(5, 5) - Vector2(1, 2)`
- **THEN** `prism run --check-allocations` prints `(4, 6)`, `(-3, -6)` and `(4, 3)` and exits with status 0

#### Scenario: Ordering, membership and invoke run
- **WHEN** a program declares a `Version` with `operator fun Version.compareTo(other: &Version): Int`, a `Tags` holding a `List<String>` with `operator fun Tags.contains(name: &String): Bool`, and a `Counter` with `operator mut fun Counter.invoke(step: Int = 1): Int`, and prints `Version(1, 2) < Version(1, 10)`, `Version(2, 0) <= Version(1, 9)`, `"b" in Tags(listOf("a", "b"))`, `"c" !in Tags(listOf("a"))`, `3 in 0..<3` and, for `var c = Counter(0)`, `c()` then `c(step = 5)`
- **THEN** `prism run --check-allocations` prints `true`, `false`, `true`, `true`, `false`, `1` and `6` and exits with status 0

#### Scenario: Compound assignment through an operator function runs
- **WHEN** a program declares a `struct Text { val s: String }` with `operator consuming fun Text.plus(other: &Text): Text = Text(s + other.s)` and runs `var t = Text("a"); for (part in listOf("b", "c")) { t += Text(part.clone()) }; println(t.s)`
- **THEN** `prism run --check-allocations` prints `abc`, frees each intermediate `Text` once and exits with status 0

### Requirement: Operator Operands Run Left to Right
The operands of an operator use MUST be evaluated left to right, whichever operand is the function's receiver, and each exactly once, also for the indices of a compound assignment through `get` and `set`.

#### Scenario: Evaluation order of operands
- **WHEN** a program declares `fun noisy(label: String, n: Int): Int { println(label); return n }`, a `Tags` with a `contains` operator, a `fun tags(): Tags` printing `tags`, a `Matrix` with `get` and `set` operators, and evaluates `noisy("left", 1) in tags()`, then `m[noisy("row", 0), noisy("column", 1)] += 2.0` on a `var m` holding one row of two cells
- **THEN** `prism run --check-allocations` prints `left` before `tags`, then `row` and `column` once each, and the cell holds its old value plus `2.0`

### Requirement: Index Operators Run Their Accessors
Reading, borrowing and writing `a[...]` on a type with index operators MUST run `get`, the `mut` `get` or `set` as `operators` says, reading and writing the element the accessor reaches, and dropping a replaced element exactly once.

#### Scenario: A matrix read and written by index
- **WHEN** a program declares `struct Matrix { val columns: Int, var cells: List<Double> }` with `operator fun Matrix.get(row: Int, column: Int): Double` and `operator mut fun Matrix.set(row: Int, column: Int, value: Double)` over `cells[row * columns + column]`, and runs `var m = Matrix(2, listOf(0.0, 0.0, 0.0, 0.0)); m[1, 0] = 2.5; m[1, 0] += 1.0; m[0, 1] = m[1, 0] * 2.0; println(m[1, 0]); println(m[0, 1]); println(m[0, 0])`
- **THEN** `prism run --check-allocations` prints `3.5`, `7.0` and `0.0` and exits with status 0

#### Scenario: Elements changed in place through the mutable get
- **WHEN** a program declares `struct Item { var name: String, var count: Int }` and `struct Bag { var items: List<Item> }` with a shared and a `mut` `get` borrowing `items[index]`, and runs `var b = Bag(listOf(Item("a", 0), Item("b", 0))); b[0].count += 2; b[1].name = "c"; b[0] = Item("d", 5); val first: &Item = &b[0]; println(first.name); println(b[0].count); println(b[1].name)`
- **THEN** `prism run --check-allocations` prints `d`, `5` and `c`, frees the replaced `Item("a", 2)` and the string `"b"` once each, and exits with status 0

### Requirement: Cursor Loops Run the Protocol
A `for` loop over a type with the cursor protocol MUST call `iterator` once, then `hasNext` before each iteration and `next` once per iteration, running the body with the element `next` returned, honour `break` and `continue`, and drop the cursor, the elements `next` produced by value, and a temporary iterable exactly once.

#### Scenario: Iterating a custom collection runs
- **WHEN** a program declares a `Bag` of `Item(name: String)` with the cursor protocol over an `Int` index (shared `next` returning `&Item`, `mut` `next` returning `&mut Item`), and runs `var b = Bag(listOf(Item("a"), Item("b"), Item("c"))); for (item in &mut b) { item.name += "!" }; for (item in b) { if (item.name == "b!") continue; println(item.name) }`
- **THEN** `prism run --check-allocations` prints `a!` and `c!` and exits with status 0

#### Scenario: A cursor producing owned values runs
- **WHEN** a program declares `struct Countdown : Copy { val from: Int }` whose protocol's `next` returns `n.toString()` for the cursor `n` and counts down to 1, and runs `for (s in Countdown(3)) { if (s == "1") break; println(s + "...") }`
- **THEN** `prism run --check-allocations` prints `3...` and `2...`, frees each string `next` returned once, the one the `break` left included, and exits with status 0

#### Scenario: Iterating a temporary collection runs
- **WHEN** a program declares the `Bag` protocol above and `fun make(): Bag = Bag(listOf(Item("x"), Item("y")))`, and runs `for (item in make()) println(item.name)`
- **THEN** `prism run --check-allocations` prints `x` and `y`, frees the temporary `Bag` after the loop, and exits with status 0

### Requirement: Equality Operators Run Wherever Values Are Compared
A program comparing values of a type with an `equals` operator MUST get that function's answer from `==` and `!=` on the values, on structs and enums holding them, on nullables and boxes of them, and from list equality, `contains`, `indexOf` and `in`.

#### Scenario: Equality through an equals operator runs
- **WHEN** a program declares `struct User { val id: Int, val name: String }` with `operator fun User.equals(other: &User): Bool = id == other.id` and `struct Team { val lead: User, val size: Int }`, and prints `User(1, "a") == User(1, "b")`, `User(1, "a") != User(2, "a")`, `Team(User(1, "a"), 3) == Team(User(1, "z"), 3)`, `Heap(User(2, "a")) == Heap(User(2, "b"))`, a `User?` holding `User(1, "a")` compared with `User(1, "c")`, `listOf(User(1, "a")) == listOf(User(1, "b"))`, `User(3, "q") in listOf(User(3, "r"))` and `listOf(User(1, "a"), User(2, "b")).indexOf(User(2, "x"))`
- **THEN** `prism run --check-allocations` prints `true`, `true`, `true`, `true`, `true`, `true`, `true` and `1`, and exits with status 0

### Requirement: Vararg Calls Run
A call MUST pass a vararg the list of its elements, evaluated left to right in their place among the call's arguments and moved or copied in, or the spread's list itself; the callee MUST own that list, and every element MUST be freed exactly once, by the callee or by whoever it gives the list or an element to.

#### Scenario: Summing elements and a spread list
- **WHEN** `fun sum(vararg xs: Int): Int { var total = 0; for (x in xs) total += x; return total }` is declared and `fun main() { val more = listOf(4, 5); println(sum()); println(sum(1, 2, 3)); println(sum(*more)) }` runs with `--check-allocations`
- **THEN** it prints `0`, `6` and `9`, each on its own line, reports no live allocation and exits with status 0

#### Scenario: Strings moved into a vararg are freed once
- **WHEN** `fun shout(vararg words: String, end: String = "!") { for (w in words) print(w); println(end) }` is declared and `fun main() { val a = "x".clone(); shout(a, "y" + "z", end = "?"); shout() }` runs with `--check-allocations`
- **THEN** it prints `xyz?` and `!`, each on its own line, frees every string exactly once and exits with status 0

#### Scenario: Taking an element out of a vararg
- **WHEN** `fun <T> lastOf(vararg xs: T): T { var list = xs; return list.removeLast() }` is declared and `fun main() { println(lastOf("a".clone(), "b".clone())); println(lastOf(1, 2, 3)) }` runs with `--check-allocations`
- **THEN** it prints `b` and `3`, frees `a` with its list and `b` after printing it, and exits with status 0

#### Scenario: Closures as vararg elements
- **WHEN** `fun runAll(vararg actions: () -> Unit) { for (a in actions) a() }` is declared and `fun main() { val n = 7; val s = "s".clone(); runAll({ println(n) }, { println(s) }) }` runs with `--check-allocations`
- **THEN** it prints `7` and `s`, each on its own line, frees the closure owning `s` exactly once and exits with status 0

#### Scenario: Vararg arguments run in source order
- **WHEN** `fun tag(n: Int): Int { println(n); return n }` and `fun f(a: Int, vararg xs: Int, last: Int = 0): Int = a * 100 + xs.size * 10 + last` are declared and `fun main() { println(f(tag(1), tag(2), tag(3), last = tag(4))); println(f(last = tag(5), tag(6), tag(7))) }` runs
- **THEN** it prints `1`, `2`, `3`, `4`, `124`, `5`, `6`, `7` and `615`, each on its own line

### Requirement: Field Defaults Run at Each Construction
A construction omitting fields with defaults MUST run each omitted field's default exactly once, after its given arguments and in field order, and the struct MUST own the values the defaults make, dropped once with it.

#### Scenario: Defaults run once per construction
- **WHEN** a program declares `struct Model { val name: String, val label: String = "model " + name, val count: Int = 3 }` and prints `Model("a").label`, `Model("b", count = 5).count` and `Model(name = "c", label = "x").label` with `--check-allocations`
- **THEN** stdout is `model a`, `5` and `x`, one per line, and the exit status is 0

#### Scenario: A generic field default
- **WHEN** a program declares `struct Bag<T> { val items: List<T> = listOf() }` and runs `val b = Bag<String>()`, `println(b.items.size)` with `--check-allocations`
- **THEN** stdout is `0`, and the exit status is 0

#### Scenario: Owned defaults are freed once
- **WHEN** a struct's fields `a` and `c` default to values whose type has a drop hook, after a field `b` without one, and a program run with `--check-allocations` builds it with `a` given and `b` holding a `return`, a `continue` or a `break`, then in a loop, then as a temporary read for one field
- **THEN** no default runs for a construction whose written argument left it, every hook runs exactly once, after the program's last use of its value, and the exit status is 0

### Requirement: Conflicting Field Accesses Are Runtime Errors
A conflicting access to a guarded field (references, "Writes of Guarded Fields Are Exclusive Accesses") MUST raise the runtime error `field accessed while borrowed`, located at the access that failed, which uncaught ends the program with status 101 ("Runtime Errors End the Program"). Each frame the error leaves MUST end the accesses it holds. A program whose accesses never conflict MUST run as it would without them and free every value once.

#### Scenario: Location of a conflicting write
- **WHEN** `app/main.prism` declares `struct Bag { var items: List<String> }` and `fun clear(a: &Bag, b: &Bag) { for (s in a.items) { b.items = listOf() } }`, with `b.items` starting at line 9, column 52, and `main` calls `clear(bag, bag)`
- **THEN** stderr is exactly `panic: field accessed while borrowed` and `  at app/main.prism:9:52`, each followed by a newline, and the exit status is 101

#### Scenario: Model objects changed through references
- **WHEN** a program declares `struct Todo { val id: Int, var title: String, var done: Bool }` and `fun Todo.toggle() { done = !done }`, `fun Todo.rename(t: String) { title = t }`, builds `val todos = listOf(Todo(1, "a", false), Todo(2, "b", false))`, runs `for (t in todos) { t.toggle() }`, `todos[1].rename("c")` and prints each item's title and `done` with `--check-allocations`
- **THEN** stdout is `a true` and `c true`, one per line, and the exit status is 0

#### Scenario: A conflict in an event handler ends its accesses
- **WHEN** `struct Bag { var items: List<String> }` is declared and a headless app remembers `Bag(listOf("a"))` as `bag` and composes `Button(onClick = { for (s in bag.items) { bag.items = listOf() } }) { Text("clear") }` and `Button(onClick = { bag.items = listOf("b", "c"); println(bag.items.size) }) { Text("set") }` under `--check-allocations`, with the script `click "clear"` and `click "set"`
- **THEN** stdout is `2`, stderr holds `panic: field accessed while borrowed`, the location of the write in the loop and `  uncaught in an event handler`, once, and the exit status is 101: the access the loop held ended with its handler

### Requirement: Shared Values Are Freed After Their Last Share
A value in an `Rc` MUST be dropped exactly once, with its hooks, when its last share is dropped or right after the destruction in which that happens, wherever the shares are held (locals, fields, list elements, closures, nullables, top-level values), and its allocation freed. A cycle of shares MUST NOT be freed, and `--check-allocations` MUST report its allocations, its objects and the cycle.

#### Scenario: Shares held by a list and a closure
- **WHEN** a program declares `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }`, builds `val t = Rc(Todo("a"))`, `val xs = listOf(t.clone(), t.clone())` and `val f = { println(t.title) }`, then prints `"start"`, calls `f()` and returns, with `--check-allocations`
- **THEN** stdout is `start`, `a` and `drop a`, one per line, and the exit status is 0

#### Scenario: A cycle is reported as a leak
- **WHEN** `main.prism` declares `struct Node { var next: Rc<Node>? }` and runs `val a = Rc(Node(null)); a.next = a.clone()` in `main`, `Rc(Node(null))` starting at line 6, column 13, with `--check-allocations`
- **THEN** stderr is exactly `allocation check: allocations still live at exit: 1 (24 bytes)`, `allocation check: objects still live at exit: 1`, `  main::Node, created at main.prism:6:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:6:13) -> main::Node (main.prism:6:13)`, one per line, and the exit status is 102

#### Scenario: Shares in nullables and top-level values
- **WHEN** a program declares `struct Counter { var n: Int }` and `val GLOBAL = Rc(Counter(5))`, and its `main` runs `GLOBAL.n += 1; val g: Rc<Counter>? = GLOBAL.clone(); val none: Rc<Counter>? = null; println(GLOBAL.n + (g?.n ?: 0) + (none?.n ?: 100))` with `--check-allocations`
- **THEN** stdout is `112`, and the exit status is 0: the top-level share is dropped by the allocation check with the others

### Requirement: Properties Are Written Through Their Setters
A program assigning writable extension properties MUST run each assignment as one call of the setter and each compound assignment as one call of the getter and one of the setter, in that order, and free every value it builds exactly once.

#### Scenario: Setters run in order
- **WHEN** a program declares `struct Log { var n: Int }` and `var Log.v: Int get() { println("get"); return n } set(value) { println("set $value"); n = value }`, and runs `val l = Log(1); l.v += 2; l.v = 7` with `--check-allocations`
- **THEN** stdout is `get`, `set 3` and `set 7`, one per line, and the exit status is 0

### Requirement: State Errors Are Located Where They Happen
`state created during composition outside remember` MUST be raised with the location of the program's call of `mutableStateOf` or `mutableStateListOf`. `state written during composition` from a write of a state's `value` MUST be located at the program's write: the setter is a member that tracks its caller (standard-library, "Library Annotations"). A change of a state list during a pass MUST be located at the check in the library's member until `MutableList`'s members track their caller. Uncaught, both MUST end the program as every runtime error does (execution, "Runtime Errors End the Program").

#### Scenario: Location of a write during composition
- **WHEN** `main.prism` declares `val Count: MutableState<Int> = mutableStateOf(0)`, `fun bump() { Count.value = 1 }` and `compose fun Screen() { bump() }`, and `fun main() { val c = composition { Screen() } }` runs
- **THEN** stderr is `panic: state written during composition` and `  at main.prism:` followed by the line and column of `Count.value = 1`, and the exit status is 101

#### Scenario: Location of a creation during composition
- **WHEN** `app/main.prism` creates a state during a pass outside `remember` with `val s = mutableStateOf(0)` in a composable on line 10, `mutableStateOf(0)` starting at column 13
- **THEN** stderr is exactly `panic: state created during composition outside remember` and `  at app/main.prism:10:13`, each followed by a newline, and the exit status is 101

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

### Requirement: The Allocation Check Fills Fresh and Freed Memory
Under `--check-allocations`, the runtime MUST fill an allocation with the byte `0xAA` before the program gets it and with the byte `0xDD` when the program frees it, and a reallocation MUST give a new address, fill what it adds with `0xAA` and the old allocation with `0xDD`. Without the option the runtime MUST fill nothing.

#### Scenario: Fresh and freed memory read as their fills
- **WHEN** a Rust test of `prism-runtime` allocates 40 bytes under the check, reads them, writes them, frees them and reads them again, then does the same with 4,000 bytes
- **THEN** every byte reads `0xAA` at first and `0xDD` after the free

#### Scenario: A reallocation under the check moves
- **WHEN** a Rust test of `prism-runtime` allocates 17 bytes under the check, writes them and reallocates them to 24 bytes, a size of the same class
- **THEN** the new address differs, its first 17 bytes are those written and the other 7 read `0xAA`, and the 17 bytes at the old address read `0xDD`

#### Scenario: A program reads only what it wrote
- **WHEN** `struct Pair { val a: Int, val label: String }` is declared and `fun main() { var xs = listOf<Pair>(); for (i in 0..<100) { xs.add(Pair(i, "p" + i.toString())) }; xs.removeAt(0); val h = Heap(Pair(xs[0].a, xs[0].label.clone())); val r = Rc(xs[1].label.clone()); var sum = 0; for (x in xs) sum += x.a + x.label.length; println(sum); println(h.a + h.label.length); println(r.length) }` runs with `--check-allocations` and the imports of `/prism/collections` and `/prism/core`
- **THEN** it prints `5238`, `3` and `2`, reports no live allocation and exits with status 0

### Requirement: Freed Memory Waits in a Quarantine Under the Check
Under `--check-allocations`, a freed allocation of at most 1 MiB MUST NOT be given to a later allocation while it is among the 1,024 allocations freed last and the memory freed since, itself included, is at most 1 MiB; a larger one is filled and freed at once. The quarantine MUST be emptied when the run ends, and its memory given back to the allocator.

#### Scenario: A freed block is not given again at once
- **WHEN** a Rust test of `prism-runtime` allocates 32 bytes, frees them and allocates 32 bytes again, under the check and then without it
- **THEN** the second allocation has another address under the check, and the same address without it

#### Scenario: The quarantine is bounded
- **WHEN** a Rust test of `prism-runtime` allocates and frees 5,000 blocks of 64 bytes one after another under the check, then ends the run
- **THEN** the pool obtained at most 128 KiB of chunks for them, and the run reports nothing

### Requirement: Writes to Freed Memory Are Reported
Under `--check-allocations`, a freed allocation whose fill was changed MUST be reported as `allocation check: freed memory was written` on stderr with status 102: when the allocation leaves the quarantine, by flushing the output and ending the program at once, and when `main` returns, as a line after the other reports of the check.

#### Scenario: A write to freed memory is reported when main returns
- **WHEN** a Rust test of `prism-runtime` runs a child process that allocates 32 bytes under the check, frees them, writes one byte of them and ends the run
- **THEN** the child's stderr holds `allocation check: freed memory was written` and its exit status is 102

#### Scenario: A write to freed memory is reported when it leaves the quarantine
- **WHEN** a Rust test of `prism-runtime` runs a child process that prints `7`, allocates 32 bytes under the check, frees them, writes one byte of them, and then allocates and frees 2,000 other blocks
- **THEN** the child's stdout holds `7`, its stderr holds `allocation check: freed memory was written`, and its exit status is 102

### Requirement: A Run After a Stopped Run Allocates Anew
Under `prism run --watch`, a run that a runtime error, fatal or not, or `exitProcess` ended MUST leave the allocator usable: the next run allocates and frees as a first run does, and its allocation check counts only its own allocations, not those the stopped run never freed.

#### Scenario: A run after a runtime error passes the allocation check
- **WHEN** `fun zero(): Int = 0` and `fun main() { var kept = listOf<String>(); for (i in 0..<2000) { kept.add("item " + i.toString()) }; println(kept.size); println(1 / zero()) }` run with `--check-allocations` under `after exit: edit main.prism main.prism.v2`, where `zero` returns `1`
- **THEN** stdout is `2000`, then `2000` and `1`, and stderr holds the runtime error, then `watch: the program stopped with a runtime error; waiting for changes`, `watch: running main again` and `watch: main returned with status 0; waiting for changes`

#### Scenario: An app's run after a runtime error passes the allocation check
- **WHEN** an app whose `Screen` remembers `mutableStateListOf<String>()` and shows, in a `Column`, three buttons and a `Text` per name (`fill` adds 300 names, `go` runs `val b = Bomb(1)` and adds `"last"`, and `count` prints the list's size), with `fun zero(): Int = 0`, `struct Bomb { val n: Int }` and `operator mut fun Bomb.drop() { val q = n / zero() }`, runs headless with `--check-allocations` and the script `click "fill"`, `click "count"`, `click "go"`, `click "fill"` and `click "count"`, under `after exit: edit main.prism main.prism.v2`, where `zero` returns `1`
- **THEN** stdout is `300`, then `300` and `601`, and stderr holds the runtime error, fatal since a hook raised it, then `watch: the program stopped with a runtime error; waiting for changes`, `watch: running main again` and `watch: main returned with status 0; waiting for changes`

### Requirement: Objects Are Destroyed One at a Time
Destruction of shared values MUST NOT nest. A shared value that has something to drop, whose last share is dropped while another one is being destroyed (during its drop hook or the drop of its parts), MUST be destroyed right after it, in the order in which their last shares were dropped, and all of them before the drop that began the first returns. So dropping shares that hold each other in a chain of any length MUST NOT overflow the stack.

#### Scenario: Dropping a long chain of shares
- **WHEN** `struct Node { val next: Rc<Node>? }` is declared and `fun main() { var list: Rc<Node>? = null; var i = 0; while (i < 1000000) { list = Rc(Node(list)); i += 1 }; println(i) }` runs with `--check-allocations`
- **THEN** stdout holds `1000000` and a newline, stderr is empty and the exit status is 0

#### Scenario: Shared values are destroyed after their holder, in order
- **WHEN** `struct Node { val name: String, val first: Rc<Node>?, val second: Rc<Node>? }` and `operator mut fun Node.drop() { println("drop $name") }` are declared and `fun main() { val d = Rc(Node("d", null, null)); val b = Rc(Node("b", d, null)); val c = Rc(Node("c", null, null)); val a = Rc(Node("a", b, c)); println("end") }` runs with `--check-allocations`
- **THEN** it prints `end`, `drop a`, `drop b`, `drop c` and `drop d`, and exits with status 0: `d`, held by `b`, waits for `c`, whose last share was dropped first

#### Scenario: A share dropped inside a hook waits for the hook's object
- **WHEN** `struct Noisy { val name: String }`, `operator mut fun Noisy.drop() { println("drop $name") }`, `fun make() { val t = Rc(Noisy("temp")) }`, `struct Outer { val inner: Rc<Noisy> }` and `operator mut fun Outer.drop() { make(); println("hook") }` are declared and `fun main() { val o = Rc(Outer(Rc(Noisy("inner")))); println("end") }` runs with `--check-allocations`
- **THEN** it prints `end`, `hook`, `drop temp` and `drop inner`, and exits with status 0

#### Scenario: A hook of a value that is not shared destroys what it drops at once
- **WHEN** the declarations of "A share dropped inside a hook waits for the hook's object" are used with `fun main() { val o = Outer(Rc(Noisy("inner"))); println("end") }`, run with `--check-allocations`
- **THEN** it prints `end`, `drop temp`, `hook` and `drop inner`, and exits with status 0: `o` is not a shared value, so nothing is being destroyed when `make` drops its share

### Requirement: Objects That Need No Drop Are Freed at Once
An object whose type descriptor has no drop entry runs no code when its last share is dropped: it holds nothing to release and has no hook, so nothing can observe when it goes. The runtime MUST free it before the release that dropped the last share returns, even while another object is being destroyed, and MUST NOT make it wait for that destruction.

#### Scenario: An object without a drop entry is freed at once
- **WHEN** a Rust test of the runtime releases, under the allocation check, the only reference to an object whose drop entry releases the only reference to an object without a drop entry, and then the only reference to an object with a recording drop entry
- **THEN** the first of the two is no longer a live allocation when its release returns, inside the holder's drop entry, the second is still live when that entry returns, its own drop entry runs once afterwards, and no allocation is live at the end

### Requirement: Leaked Objects Are Reported With Their Type and Creation Site
Under `--check-allocations`, objects still live when `main` returns MUST be listed after the line of live allocations: `allocation check: objects still live at exit: <n>`, then one line per type and creation site, `  <type>, created at <file>:<line>:<column>: <count>`, sorted by type name and then site, at most 20, then `  ... and <k> more`. The site MUST be where the share was constructed, or the call of the `@TrackCaller` function that constructed it.

#### Scenario: A leaked object names its type and creation site
- **WHEN** `main.prism` declares `struct Model { var n: Int, var onChange: (() -> Unit)? }` and `fun main() { val m = Rc(Model(1, null)); m.onChange = { println(m.n) }; println("end") }`, `Rc(Model(1, null))` starting at line 8, column 13, and runs with `--check-allocations`
- **THEN** stdout is `end`, stderr is exactly `allocation check: allocations still live at exit: 1 (48 bytes)`, `allocation check: objects still live at exit: 1` and `  main::Model, created at main.prism:8:13: 1`, one per line, and the exit status is 102: the closure's environment holds the share and is not traced, so no cycle is listed

#### Scenario: A state names the call that created it
- **WHEN** `main.prism` declares `struct Model { var me: Rc<Model>?, val count: MutableState<Int> }` and `fun main() { val m = Rc(Model(null, mutableStateOf(0))); m.me = m.clone(); println("end") }`, `Rc(` starting at line 9, column 13 and `mutableStateOf(0)` at column 28, and runs with `--check-allocations` and `import /prism/compose/runtime`
- **THEN** stderr holds, in this order, `allocation check: objects still live at exit: 2`, `  Int, created at main.prism:9:28: 1` and `  main::Model, created at main.prism:9:13: 1`, names no file of the library, and the exit status is 102

#### Scenario: Leaked objects are grouped and the list is cut
- **WHEN** a Rust test of the runtime leaves live, under the allocation check, three objects of the type `A` made at one site and one object of each of 22 other types whose names sort after `A`, and takes the finish report
- **THEN** the report holds `allocation check: objects still live at exit: 25`, the line of `A` ending in `: 3` first, 19 more lines in order of type name, and then `  ... and 3 more`

### Requirement: Objects Made by Foreign Code Are Reported
An object allocated through the runtime table MUST be reported like any other, by its descriptor's name and by the site its library gave, which is a place in that library's own source. An object allocated without a site MUST be listed as `  <type>, created by foreign code: <count>`, after the lines of its type that have a site.

#### Scenario: A leak of a foreign object names it
- **WHEN** a Rust test of the runtime allocates through the runtime table, under the allocation check, one object of a descriptor named `demo::Store` with the site `src/store.rs:3:9` and one without a site, releases neither and takes the finish report
- **THEN** the report holds `allocation check: objects still live at exit: 2`, `  demo::Store, created at src/store.rs:3:9: 1` and `  demo::Store, created by foreign code: 1`, in this order

### Requirement: References Held by Foreign Code Are Reported
Under `--check-allocations`, a reference taken through the table's `hold` entry MUST be recorded with its label until `unhold` gives it up. For objects still live when `main` returns, the report MUST add, after the objects and before the cycles, `allocation check: references held by foreign code: <n>` and one line per type, site and label, `  <type>, created at <site>, held by <label>: <count>`, sorted, at most 20, then `  ... and <k> more`.

#### Scenario: A reference foreign code still holds
- **WHEN** a Rust test of the runtime allocates an object of a descriptor named `main::Model` with the site `main.prism:8:13`, under the allocation check, holds it twice with the label `todo::Store` and once with `todo::Sync`, gives up the latter with `unhold`, releases its own reference and takes the finish report
- **THEN** the report holds `allocation check: objects still live at exit: 1`, `  main::Model, created at main.prism:8:13: 1`, `allocation check: references held by foreign code: 2` and `  main::Model, created at main.prism:8:13, held by todo::Store: 2`, in this order, and no line naming `todo::Sync`

### Requirement: An Object Is Used Only on the Thread That Made It
Under `--check-allocations`, the check MUST record the thread that allocated each object, and the runtime table's `retain`, `release`, `hold` and `unhold` entries MUST end the program with `allocation check: an object was used on another thread than its own` and status 102 when another thread calls them for it. Without the option they MUST NOT check.

#### Scenario: A release on another thread is reported
- **WHEN** a Rust test of the runtime allocates an object through the runtime table, under the allocation check, and calls the table's `release` for it on a thread it spawns
- **THEN** stderr holds `allocation check: an object was used on another thread than its own`, the object's drop entry never ran, and the exit status is 102

### Requirement: Reference Cycles Are Reported
When objects still live hold each other, which the check finds by calling each one's trace entry, it MUST add `allocation check: reference cycles: <c>` and one line per cycle, in order of their first-made objects: a shortest path from that object back to itself, `  <type> (<file>:<line>:<column>) -> ...`, ending with that object again. A path MUST be cut after 8 objects with ` -> ...`, and the list after 10 cycles with `  ... and <k> more`.

#### Scenario: A cycle of two objects and what they hold
- **WHEN** `main.prism` declares `struct Leaf { val id: Int }` and `struct Node { val leaf: Rc<Leaf>, var other: Rc<Node>? }`, and its `main` runs `val a = Rc(Node(Rc(Leaf(1)), null))` on line 7, `val b = Rc(Node(Rc(Leaf(2)), a.clone()))` on line 8 and `a.other = b.clone()`, the outer `Rc(` starting at column 13 and the inner ones at column 21, with `--check-allocations`
- **THEN** stderr is exactly `allocation check: allocations still live at exit: 4 (112 bytes)`, `allocation check: objects still live at exit: 4`, `  main::Leaf, created at main.prism:7:21: 1`, `  main::Leaf, created at main.prism:8:21: 1`, `  main::Node, created at main.prism:7:13: 1`, `  main::Node, created at main.prism:8:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:7:13) -> main::Node (main.prism:8:13) -> main::Node (main.prism:7:13)`, one per line, and the exit status is 102: the leaves are held by the cycle and are no part of it

#### Scenario: Long paths and many cycles are cut
- **WHEN** a Rust test of the runtime leaves live, under the allocation check, a ring of 12 objects each holding the next, made in ring order, and then 11 objects each holding itself, and takes the finish report
- **THEN** the report holds `allocation check: reference cycles: 12`, a first line naming the first 8 objects of the ring and ending in ` -> ...`, nine lines of one object each, and then `  ... and 2 more`

### Requirement: A Value Converted to Any and Cast Back Is Unchanged
A value converted to an `Any` and cast back to its type MUST be the value it was: the same number, character or boolean, and for a share the same object. Converting a `Boolean`, a `Char` or a number of at most 32 bits MUST allocate nothing; a 64-bit number is boxed, and its box freed when the last word holding it is dropped. An `Any` MUST print as the value it holds.

#### Scenario: Numbers, characters and booleans in a list of words
- **WHEN** `fun main() { val xs: List<Any> = listOf(true, 'c', 1.5, 7); for (x in xs) println(x); val d = (xs[2] as Double) + 1.0; println(d); println(xs[1] as Char); println(xs[0] as Boolean && xs[3] as Int == 7) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `c`, `1.5`, `7`, `2.5`, `c` and `true`, one per line, and the exit status is 0

#### Scenario: A share comes back as the same object
- **WHEN** `struct Counter { var n: Int }` is declared and `fun main() { val c = Rc(Counter(1)); val x: Any = c.clone(); val d = x as Rc<Counter>; d.n += 41; println(c.n) }` runs with `--check-allocations`
- **THEN** it prints `42` and exits with status 0

### Requirement: Type Tests Tell What a Word Holds
`e is T` MUST be `true` exactly when the word holds a value of the type `T`: a boolean, a character or a number of exactly that type, a share of exactly that contents type, for `Any` any value but `null`, and for a nullable type also `null`. `e !is T` MUST be its negation. A test MUST change nothing: no count, no value.

#### Scenario: Telling words apart
- **WHEN** `struct Todo { val id: Int }` and `fun kind(x: Any?): String = if (x is Boolean) "boolean" else if (x is Char) "char" else if (x is Double) "double" else if (x is Rc<Todo>) "todo" else if (x !is Any) "null" else "other"` are declared and `fun main() { println(kind(true)); println(kind('c')); println(kind(1.5)); println(kind(Rc(Todo(1)))); println(kind(null)); println(kind(Rc(1.5))) }` runs with `--check-allocations`
- **THEN** stdout is `boolean`, `char`, `double`, `todo`, `null` and `other`, one per line, and the exit status is 0

#### Scenario: A share of a number is not a number
- **WHEN** `fun main() { val boxed: Any = 7; val shared: Any = Rc(7); println(boxed is Int); println(shared is Int); println(boxed is Rc<Int>); println(shared is Rc<Int>); println(boxed == shared) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `false`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: An Int and a Long are different words
- **WHEN** `fun main() { val i: Any = 7; val l: Any = 7L; println(i is Int); println(i is Long); println(l is Long); println(l is Int); println(i == l) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `true`, `false` and `false`, one per line, and the exit status is 0

### Requirement: A Failed Cast Is a Runtime Error
A cast `e as T` of a word that does not hold a `T` MUST raise the runtime error `class cast: <found> cannot be cast to <type>`, located at the cast, where `<found>` is `null`, the name of the type of the number, character or boolean held, or the name of the object's type. A cast to a nullable type MUST accept `null`. This is the error that becomes Kotlin's `ClassCastException` when errors become exceptions.

#### Scenario: Casting a word to another type
- **WHEN** `struct Todo { val id: Int }` is declared and a `main` prints `before` and then runs `val x: Any = 'c'; println(x as Double)`, or `val y: Any? = null; println(y as Char)`, or `val z: Any = Rc(Todo(1)); println(z as Double)`, or `val w: Any = 1.5; println((w as Rc<Todo>).id)`
- **THEN** stdout holds `before` and a newline, stderr holds `panic: class cast: Char cannot be cast to Double`, `panic: class cast: null cannot be cast to Char`, `panic: class cast: main::Todo cannot be cast to Double` or `panic: class cast: Double cannot be cast to Rc<main::Todo>` respectively, with the location of the cast, and the exit status is 101

#### Scenario: A cast to a nullable type accepts null
- **WHEN** `fun main() { val y: Any? = null; val c = y as Char?; println(c == null); val d = y as? Double; println(d ?: 0.5) }` runs with `--check-allocations`
- **THEN** it prints `true` and `0.5` and exits with status 0

### Requirement: A Safe Cast Gives Null Instead of an Error
`e as? T` MUST give the value `e as T` gives when the word holds a `T`, and `null` otherwise, raising no error. A failed safe cast MUST drop at once what it consumed: a temporary it held alone is destroyed there, and the share it took of a word place is released, the place keeping its value.

#### Scenario: A failed safe cast drops what it consumed
- **WHEN** `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }`, `struct Other { val n: Int }` and `fun make(): Any = Rc(Todo("a"))` are declared and `fun main() { val x: Any = Rc(Todo("b")); val o = x as? Rc<Other>; val p = make() as? Rc<Other>; println(o == null && p == null); val y: Any = 1.5; println((y as? Char) == null); println(y as? Double ?: 0.0) }` runs with `--check-allocations`
- **THEN** stdout is `drop a`, `true`, `true`, `1.5` and `drop b`, one per line, and the exit status is 0

### Requirement: Words Compare as the Values They Hold
`==` on two words MUST be `true` exactly when both are `null`, or both hold values of one type that are equal: two booleans, characters or integers of the same value; two `Float`s or two `Double`s with the same bits, every NaN counting as one value; two shares whose contents are equal by their type's `==`. Values of different types MUST differ, whatever their values. `!=` MUST be its negation.

#### Scenario: Comparing numbers, characters and null as words
- **WHEN** `fun same(a: Any?, b: Any?): Boolean = a == b` is declared and `fun main() { println(same(1.5, 1.5)); println(same('a', 'a')); println(same(true, 'a')); println(same(7, 7.0)); println(same(null, null)); println(same(null, false)); val nan = 0.0 / 0.0; println(nan == nan); println(same(nan, nan)); println(0.0 == -0.0); println(same(0.0, -0.0)) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false`, `false`, `true`, `false`, `false`, `true`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: Shares compare as words as they compare as shares
- **WHEN** `struct P { val x: Int, val name: String }` and `fun same(a: Any, b: Any): Boolean = a == b` are declared and `fun main() { println(Rc(P(1, "a")) == Rc(P(1, "a"))); println(same(Rc(P(1, "a")), Rc(P(1, "a")))); println(same(Rc(P(1, "a")), Rc(P(2, "a")))); println(same(Rc(P(1, "a")), Rc(1))) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false` and `false`, one per line, and the exit status is 0

#### Scenario: A word compared with a number
- **WHEN** `fun main() { val x: Any = 1.5; println(x == 1.5); println(x == 2.5); println('c' != x) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false` and `true`, one per line, and the exit status is 0: each number compared is boxed for the comparison and freed after it

#### Scenario: Floats compare as words by their bits
- **WHEN** `fun same(a: Any, b: Any): Boolean = a == b` is declared and `fun main() { val nan = 0f / 0f; println(nan == nan); println(same(nan, nan)); println(0f == -0f); println(same(0f, -0f)); println(same(1.5f, 1.5)) }` runs with `--check-allocations`
- **THEN** stdout is `false`, `true`, `true`, `false` and `false`, one per line, and the exit status is 0

### Requirement: Words Have Kotlin's Hash Codes and Texts
`hashCode()` of an `Any` MUST be Kotlin's for the value held: 1231 for `true` and 1237 for `false`, the code of a `Char`, an `Int`, `Short` or `Byte` itself, a `Long`'s value folded to 32 bits (`(v xor (v ushr 32)).toInt()`), a `Float`'s bits, a `Double`'s bits folded to 32 bits. Two words that are equal MUST have the same hash. `toString()` MUST be the text `print` writes for a number, character or boolean, and for an object its type's text, by default its name, `@` and its hash in hexadecimal.

#### Scenario: Hash codes and texts of words
- **WHEN** `fun main() { val xs: List<Any> = listOf(true, false, 'a', 1.5, 7); for (x in xs) println(x.hashCode()); val d: Any = 1.5; println(d.toString() + xs[0].toString() + xs[2].toString()); println("$d") }` runs with `--check-allocations`
- **THEN** stdout is `1231`, `1237`, `97`, `1073217536`, `7`, `1.5truea` and `1.5`, one per line, and the exit status is 0

#### Scenario: Equal shares have equal hashes
- **WHEN** `struct P { val x: Int }` is declared and `fun main() { val a: Any = Rc(P(1)); val b: Any = Rc(P(1)); println(a == b); println(a.hashCode() == b.hashCode()); println(a.toString() == b.toString()) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true` and `true`, one per line, and the exit status is 0

#### Scenario: Hash codes of a Long and a Float
- **WHEN** `fun main() { val xs: List<Any> = listOf(7L, 8589934593L, -1L, 1.5f, -7); for (x in xs) println(x.hashCode()) }` runs with `--check-allocations`
- **THEN** stdout is `7`, `3`, `0`, `1069547520` and `-7`, one per line, and the exit status is 0

### Requirement: Words Are Counted Like Shares
A word that holds an object MUST count as one reference to it: `x.clone()` takes another, dropping a word gives one up, and the object is destroyed with its last reference, wherever the words are held (locals, fields, nullables, list elements, boxes, shares, closures, top-level values). A word that holds a boolean, a character or a number of at most 32 bits owns nothing.

#### Scenario: A shared value held by two words is dropped once
- **WHEN** `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }` is declared and `fun main() { val a: Any = Rc(Todo("a")); val b = a.clone(); val n: Any = 1.5; val m = n.clone(); println(a == b); println(n == m); println("end") }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `end` and `drop a`, one per line, and the exit status is 0

#### Scenario: Words in fields, lists, closures and top-level values
- **WHEN** `struct Slot { val value: Any, var next: Any? }` and `val KEPT: Any = 2.5` are declared and `fun main() { val s = Slot(1.5, null); var t = Slot('c', Rc(s)); t.next = 3.5; val xs: List<Any?> = listOf(t.value.clone(), null, KEPT.clone()); val f = { println(xs.size) }; f(); println(KEPT) }` runs with `--check-allocations`
- **THEN** it prints `3` and `2.5` and exits with status 0: the boxes of `1.5`, `3.5` and `2.5`, and the share of `s`, are each freed once

### Requirement: Leaked Boxes and Cycles Through Words Are Reported
Under `--check-allocations`, a box still live when `main` returns MUST be listed among the leaked objects by the name of its number type and the place where the number was converted, and an object that a live object holds through a word MUST be found through it, so that a cycle through a field of type `Any` or `Any?` is reported as a cycle.

#### Scenario: A cycle through a word and the box it holds
- **WHEN** `main.prism` declares `struct Node { var other: Any?, val weight: Any }` and `fun main() { val a = Rc(Node(null, 1.5)); a.other = a.clone(); println("end") }`, `Rc(` starting at line 6, column 13 and `1.5` at column 27, and runs with `--check-allocations`
- **THEN** stderr is exactly `allocation check: allocations still live at exit: 2 (56 bytes)`, `allocation check: objects still live at exit: 2`, `  Double, created at main.prism:6:27: 1`, `  main::Node, created at main.prism:6:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:6:13) -> main::Node (main.prism:6:13)`, one per line, and the exit status is 102

### Requirement: Boxes Are Counted by Type
While `--check-allocations` or `--frame-stats` is on, the runtime MUST count, per thread, the boxes made of each number type, and give the counts by type name to the code that asks for them, so that a test can bound the boxes a stretch of a program makes. Counting MUST allocate nothing, and without either option nothing MUST be counted.

#### Scenario: Counting the boxes of a function
- **WHEN** a Rust test compiles `fun box(d: Double): Any = d` and `fun tag(b: Boolean, c: Char): Any = if (b) c else b`, resets the box counts under the allocation check, calls `box` three times and `tag` twice, releasing each result, and reads the counts
- **THEN** the counts are `Double`: 3 and nothing else

#### Scenario: Nothing is counted without the options
- **WHEN** the same test runs the same calls with the allocation check and frame statistics off
- **THEN** the counts are empty

### Requirement: Word Coercions Meet Their Targets
On a release build on a developer machine, converting a `Char` to an `Any`, casting it back and dropping the word MUST cost at most 0.3 ns more than passing the `Char`, and converting a `Double`, casting it back and releasing its box at most 2.4 ns more than passing the `Double`. A timing benchmark MUST report both against their targets, with the costs of a word cloned and dropped, compared and tested; it MUST NOT fail a test run on the time alone.

#### Scenario: The word benchmark
- **WHEN** the ignored benchmark `word_timing` runs `prism run` on its programs of 100 million tags and 10 million boxes, and on their typed baselines, on a release build
- **THEN** it reports the cost of one tag and checked untag and of one box, checked unbox and release, as medians over repeated runs, against the 0.3 ns and 2.4 ns targets, and fails on a time only when `PRISM_ASSERT_TIMING=1` is set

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

### Requirement: Objects Are Destroyed With Their Last Reference
An object of a class MUST be destroyed exactly once, when its last reference is released or right after the destruction in which that happens, wherever its references are held (locals, properties, list elements, struct fields, closures, nullables, states, top-level values, values of type `Any`). Destroying it MUST release what its properties hold, in declaration order, a property never initialized holding nothing. A program whose objects form no cycle MUST pass `--check-allocations`.

#### Scenario: Objects shared through every kind of holder
- **WHEN** `class Todo(val id: Int, var title: String)`, `class Holder(var current: Todo?)` and `struct Row { val todo: Todo }` are declared and `fun main() { val t = Todo(1, "a" + "b"); val h = Holder(t); val r = Row(t); val xs = listOf(t, Todo(2, "c" + "d")); val any: Any = t; val f = { t.id }; h.current = null; println(f() + xs.size + r.todo.id) }` runs with `--check-allocations`
- **THEN** stdout is `4`, the exit status is 0, and no leak or invalid free is reported

#### Scenario: Objects built from other objects release what they hold
- **WHEN** `class Pair(val a: String) { val n: Int = a.length; val b: String = "x" + a }` and `class Wrap(p: Pair) { val first: Pair = p; val second: Pair? = null }` are declared and `fun main() { val w = Wrap(Pair("k" + "l")); println(w.first.n) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: Reading an Uninitialized Property Is a Runtime Error
A checked read of a property that construction has not initialized MUST raise the runtime error `uninitialized property: '<name>' of <module>::<Class> was read before it was initialized`, located at the read, which uncaught ends the program with status 101 ("Runtime Errors End the Program"). In a body annotated `@TrackCaller` the location MUST be the one the body received.

#### Scenario: The error and its location
- **WHEN** `main.prism` declares `class Greeting { val length: Int = size(); val text: String = "hello"; fun size(): Int = text.length }` on line 1 and `fun main() { println(Greeting().length) }` on line 2, and runs
- **THEN** stdout is empty, stderr is `panic: uninitialized property: 'text' of main::Greeting was read before it was initialized` and `  at main.prism:1:` followed by the column of `text` in `size`, and the exit status is 101

### Requirement: Leak Reports Name Classes
Under `--check-allocations`, an object of a class still live when `main` returns MUST be listed as `  <module>::<Class>, created at <file>:<line>:<column>: <count>`, the site being the construction expression that made it. Objects of classes that hold each other through properties MUST be listed as a cycle.

#### Scenario: A cycle of two classes
- **WHEN** `main.prism` declares `class Parent { var child: Child? = null }`, `class Child(val parent: Parent)` and, on line 3, `fun main() { val p = Parent(); p.child = Child(p) }`, and runs with `--check-allocations`
- **THEN** stderr holds `allocation check: objects still live at exit: 2`, `  main::Child, created at main.prism:3:42: 1`, `  main::Parent, created at main.prism:3:22: 1`, `allocation check: reference cycles: 1` and `  main::Parent (main.prism:3:22) -> main::Child (main.prism:3:42) -> main::Parent (main.prism:3:22)`, and the exit status is 102

### Requirement: Objects Held Through Stored Function Values Are Listed Without a Cycle
An object kept alive only through a function value stored in a property MUST be listed as live, without a cycle line, until closure environments are traced.

#### Scenario: A callback stored in the object it captures
- **WHEN** `class Model { var n: Int = 0; var onDone: (() -> Unit)? = null }` is declared and `fun main() { val m = Model(); m.onDone = { m.n += 1 } }` runs with `--check-allocations`
- **THEN** stderr holds `allocation check: objects still live at exit: 1` and a line for `main::Model`, lists no cycle, and the exit status is 102

### Requirement: Class Operations Are Measured Against Targets
On a release build, a timing benchmark (`class_timing`) MUST report, each against a baseline program: a read of a stored property of another file's class (target: 0.4 ns over the read in its own file); a checked read of a `String` and of a class property (0.3 ns over a proved read); a member call (1.2 ns over an extension on a struct reference); an object of two properties made and dropped (1.5 ns over `Rc` of a struct); and a class value passed down five calls, without a target.

#### Scenario: Running the class benchmark
- **WHEN** `cargo test --release -p prism-cli --test class_timing -- --ignored --nocapture` runs on a developer machine
- **THEN** it prints each figure as the difference of the medians of 15 interleaved runs of a program and its baseline, beside its target, and fails on a time only when `PRISM_ASSERT_TIMING=1` is set

### Requirement: Division by Zero Stands for ArithmeticException
Until errors can be caught (`exceptions-surface`), `/` or `%` of any integer type by zero MUST be the located runtime error `division by zero` of "Runtime Errors End the Program". It is the error Kotlin reports as `ArithmeticException` with the message `/ by zero`, which it MUST become when exceptions exist.

#### Scenario: Division by zero of a Long
- **WHEN** `main.prism` imports `/prism/core` on line 1 and declares `fun zero(): Long = 0` on line 2 and `fun main() { println(7L % zero()) }` on line 3, with `7L % zero()` starting at column 22
- **THEN** stderr is exactly `panic: division by zero` and `  at main.prism:3:22`, each followed by a newline, and the exit status is 101

### Requirement: Conversions Between Number Types
A conversion between integer types MUST keep the low bits of the value, sign-extending when it widens. An integer to `Float` or `Double` MUST give the nearest value, ties to even. `Float` or `Double` to `Int` or `Long` MUST truncate toward zero, giving `0` for NaN and the type's limit beyond it. `Float` to `Double` MUST be exact, and `Double` to `Float` the nearest value. None MUST raise a runtime error.

#### Scenario: Converting between number types
- **WHEN** `fun main() { println(300.toByte()); println((-1).toLong()); println(3000000000.toInt()); println(1e10.toLong()); println(1e19.toLong()); println(16777217.toFloat()); println(0.1f.toDouble()); println(0.1.toFloat()); println((0f / 0f).toLong()); println(70000.toShort()) }` runs with `--check-allocations`
- **THEN** stdout is `44`, `-1`, `-1294967296`, `10000000000`, `9223372036854775807`, `1.6777216E7`, `0.10000000149011612`, `0.1`, `0` and `4464`, one per line, and the exit status is 0

### Requirement: Float Arithmetic
`Float` arithmetic MUST follow IEEE 754 binary32 with rounding to nearest, each operation's result being a `Float`, and MUST never raise a runtime error. `%` and comparisons with NaN MUST behave as "Double Arithmetic" states for `Double`.

#### Scenario: Float results
- **WHEN** a program prints `0.1f + 0.2f`, `1f / 3f`, `16777216f + 1f`, `-7.5f % 2f`, `1f / 0f` and, for `val n = 0f / 0f`, `n == n`
- **THEN** it prints `0.3`, `0.33333334`, `1.6777216E7`, `-1.5`, `Infinity` and `false`

#### Scenario: Mixed operands run at the wider type
- **WHEN** a program prints `1 + 2.5f`, `2 * 1.5`, `3000000000 + 1`, `7 / 2`, `7 / 2.0` and `1L + 1.5f`
- **THEN** it prints `3.5`, `3.0`, `3000000001`, `3`, `3.5` and `2.5`

### Requirement: Float Text Form
A `Float` MUST be written as Kotlin writes it (Java's `Float.toString`): the shortest decimal that reads back as the same `Float` (of two equally close, the one whose last digit is even), with at least one digit after the point, in scientific notation when its magnitude is at least 10^7 or below 10^-3, and as `NaN`, `Infinity`, `-Infinity` and `-0.0` for those values.

#### Scenario: Printing floats
- **WHEN** a program prints `1f`, `0.1f`, `1.1f`, `10000000f`, `0.0001f`, `3.4028235e38f`, `1.4e-45f` and `-0f`, each with `println`
- **THEN** stdout holds the lines `1.0`, `0.1`, `1.1`, `1.0E7`, `1.0E-4`, `3.4028235E38`, `1.4E-45` and `-0.0`

#### Scenario: A float halfway between two shortest decimals
- **WHEN** a program prints `-2814685.25f` and `2814685.75f`, each exactly halfway between two decimals of the fewest digits that read back as it, with `println`
- **THEN** stdout holds the lines `-2814685.2` and `2814685.8`, the even of the two, as Java writes them

### Requirement: Bit Operations
`and`, `or` and `xor` MUST combine the bits of their operands, and `inv()` MUST flip every bit. `shl` MUST shift left, `shr` right copying the sign bit, and `ushr` right filling with zeros, by the low 5 bits of the count for an `Int` and the low 6 for a `Long`. On `Boolean`s, `and`, `or` and `xor` MUST evaluate both operands.

#### Scenario: Bit functions
- **WHEN** `fun main() { println(1 shl 33); println(1L shl 33); println(-8 shr 1); println(-8 ushr 28); println(-1L ushr 60); println(0xFF and 0x0F); println(1 or 6 xor 2); println(0.inv()); println(5.shl(1)) }` runs
- **THEN** stdout is `2`, `8589934592`, `-4`, `15`, `15`, `15`, `5`, `-1` and `10`, one per line

#### Scenario: Boolean bit functions evaluate both sides
- **WHEN** `fun t(): Boolean { println("t"); return true }` is declared and `fun main() { println(false and t()); println(true or t()); println(true xor t()) }` runs
- **THEN** stdout is `t`, `false`, `t`, `true`, `t` and `false`, one per line

### Requirement: Character Codes
`c.code` MUST be the UTF-16 unit that the `Char` `c` holds (`strings`, "A Char Is One UTF-16 Unit"). `n.toChar()` MUST be the `Char` whose code is the low 16 bits of `n`; `c + n` and `c - n` the `Char` whose code is the low 16 bits of the sum or difference; and `c - d` the difference of the codes. A `Char` whose code is a surrogate (`0xD800` to `0xDFFF`) MUST be a value like any other, written as U+FFFD wherever it becomes text.

#### Scenario: Codes of characters
- **WHEN** `fun main() { println('a'.code); println(97.toChar()); println('a' + 1); println('z' - 'a'); println('7' - '0'); println(65601.toChar()); println(0xD800.toChar().code); println(0xD800.toChar()) }` runs with `--check-allocations`
- **THEN** stdout is `97`, `a`, `b`, `25`, `7`, `A`, `55296` and the replacement character U+FFFD, one per line, and the exit status is 0

### Requirement: Lists and Strings Hold at Most the Largest Int
A list MUST hold at most 2,147,483,647 elements and a string at most 2,147,483,647 bytes of text, so that `size` and `length` are exact `Int`s. An operation that would pass the limit (`add`, `insert`, a call building a vararg's list, a concatenation, a template) MUST raise the runtime error "out of memory".

#### Scenario: A list at the limit
- **WHEN** a Rust test of the runtime asks for the growth of a list of zero-sized elements whose size is 2,147,483,647, and for a list of capacity 2,147,483,648
- **THEN** each request raises "out of memory", and neither list is given a size or capacity beyond the limit

#### Scenario: A string at the limit
- **WHEN** a Rust test of the runtime asks for the concatenation of two strings whose recorded lengths total 2,147,483,648 bytes
- **THEN** the request raises "out of memory" before any byte is copied

### Requirement: Kotlin's Numeric Lines Run Unchanged
The numeric lines of the study programs (`docs/design/studies/user-code-samples/*.kt`), with `Long` identifiers and timestamps, `Long` arithmetic on `Int` literals, increments of a `Long`, and a `Double` divided by an `Int`, MUST compile as Kotlin writes them and print what Kotlin prints.

#### Scenario: The study programs' numeric lines
- **WHEN** a program runs chat.kt's `formatTime` (`sentAt / 60000 % (24 * 60)` of a `Long`) on 1731715500000, `var id = 1000L; id++` and `nextId += 1` for `var nextId = 1L`, feed.kt's `requests % 3 == 0` and `id * 37 % 500`, and calc.kt's average (`sum / args.size`), guarded division and `1 / (radius - 2)`, under `--check-allocations`
- **THEN** it prints `1003`, `0:5`, `true`, `17`, `2.5`, `-1.0`, `14.137166941154069` and `1.0`, and the exit status is 0

### Requirement: Casts Across Units and Hierarchies
A test or cast to a class MUST pass for an object of that class or of a subclass of it, whichever unit declares the classes and whichever unit made the object; one to an interface MUST pass for an object of a class that implements it, directly, through a superclass or through another interface. A failed `as` MUST be the runtime error `class cast: <found> cannot be cast to <type>`, `<found>` being the qualified name of the object's class, and a failed `as?` MUST give `null`.

#### Scenario: A cast to another unit's class
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int)` and `public fun make(): Any = Todo(5)`, and `app/main.prism`, importing it, declares `fun main() { val a = make(); println(a is Todo); println((a as Todo).id) }` and runs with `--check-allocations`
- **THEN** stdout is `true` and `5`, and the exit status is 0

#### Scenario: Tests through a superclass and an inherited interface
- **WHEN** `lib/shape.prism` declares `public interface Named`, `public interface Tagged : Named`, `public open class Shape : Tagged` and `public fun make(): Any = Shape()`, and `app/main.prism`, importing it, declares `class Circle : Shape()`, `class Other` and `fun main() { val a: Any = Circle(); val b = make(); println(a is Shape); println(a is Named); println(b is Circle); println(b is Tagged); println((b as? Circle) == null); println(a is Other) }` and runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false`, `true`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: Failed casts down and to an interface
- **WHEN** `main.prism` declares `interface Named`, `open class Shape`, `class Circle : Shape()` and `fun main() { val s: Shape = Shape(); val c = s as Circle }`, or the same with `val n = s as Named`, and runs
- **THEN** stderr is `panic: class cast: main::Shape cannot be cast to main::Circle`, or `... to main::Named`, with the location of the cast, and the exit status is 101

### Requirement: Objects of Subclasses Are Destroyed Whole
Destroying an object of a class with a superclass MUST release what the superclass's properties hold, in declaration order from the outermost class down, then what its own hold, exactly once each, whichever units declare the classes and through whichever type the last reference was held. An object expression's object MUST also release its captures. A program whose objects form no cycle MUST pass `--check-allocations`.

#### Scenario: A hierarchy holding strings and objects
- **WHEN** `class Tag(val text: String)`, `interface Named`, `open class Base(val name: String) { val tag: Tag = Tag("t" + "1") }` and `class Sub(val extra: String) : Base("b" + "c"), Named` are declared and `fun main() { val n: Named = Sub("x" + "y"); val a: Any = n; val l = object : Named { val held: Tag = Tag("o" + "k") }; println(a is Base) }` runs with `--check-allocations`
- **THEN** stdout is `true`, the exit status is 0, and no leak or invalid free is reported

### Requirement: Leak Reports Name Object Expressions
Under `--check-allocations`, a live object of an object expression MUST be listed under the name `<module>::<enclosing declaration>#object<index>` with the location of the expression as its creation site, and a cycle through it MUST be listed as one.

#### Scenario: A listener that holds its holder
- **WHEN** `main.prism` declares `interface Listener { fun fire(): Int }`, `class Button { var listener: Listener? = null }` and, on line 3, `fun main() { val b = Button(); b.listener = object : Listener { override fun fire(): Int { b.listener = null; return 1 } } }`, and runs with `--check-allocations`
- **THEN** stderr holds `allocation check: objects still live at exit: 2`, a line for `main::Button` and one for `main::main#object0`, both created on line 3, and `allocation check: reference cycles: 1`, and the exit status is 102

### Requirement: Dispatch Is Measured Against Targets
On a release build, a benchmark (`dispatch_timing`) MUST report, each against a baseline program: a call of an open member (target: 0.3 ns over a final member's); a call through an interface (0.6 ns); `is` and `as` to a subclass (0.3 ns over a property read) and to an interface (0.5 ns); `==` on an open class that nothing overrides (0.3 ns over a final class's); an own property of a subclass of another file's class (0.4 ns); and, without targets, calls over four classes in a fixed shuffle.

#### Scenario: Running the dispatch benchmark
- **WHEN** `cargo test --release -p prism-cli --test dispatch_timing -- --ignored --nocapture` runs on a developer machine
- **THEN** it prints each figure as the difference of the medians of 15 interleaved runs of a program and its baseline, beside its target, and fails on a time only when `PRISM_ASSERT_TIMING=1` is set

### Requirement: Construction and Object Expressions Are Measured
`dispatch_timing` MUST also report an object of a subclass two levels deep constructed and dropped (target: 2.5 ns over an object of a final class with the same properties), and an object expression that captures one object, evaluated and called once (1.0 ns over a lambda that owns the same capture, called once).

#### Scenario: The construction figures
- **WHEN** the benchmark runs
- **THEN** it prints both figures beside their targets, in the same form as the others

### Requirement: Strings Are Freed With Their Last Reference
A string made at run time MUST be freed when the last reference to it is released, at once and exactly once, whichever holder releases it: a binding at the end of its scope, a field with its owner, an element with its list, a word, a kept slot, a text node. A literal MUST never be freed. Under the allocation check a string still referenced when `main` returns MUST be reported with the objects of type `String`.

#### Scenario: One string held by many
- **WHEN** `struct Tag { val text: String }` and `fun make(): List<Tag> { val s = 77.toString(); val xs = listOf(Tag(s), Tag(s)); return xs }` are declared and `fun main() { val xs = make(); val a: Any = xs[0].text; println(xs[1].text + a.toString()) }` runs with `--check-allocations`
- **THEN** it prints `7777`, reports no live allocation and no invalid free, and the exit status is 0

#### Scenario: A literal outlives every holder
- **WHEN** `fun pick(n: Int): String = if (n > 0) "yes" else "no"` is declared and `fun main() { var s = ""; for (i in 0..<1000) { s = pick(i % 2); val t = s }; println(s) }` runs with `--check-allocations`
- **THEN** it prints `yes`, and the exit status is 0

### Requirement: Runtime Errors Propagate to the Code That Called the Program
A runtime error that is raised MUST return through the function that raised it and through each of its callers, running no further statement of any of them, until it reaches code of the runtime that called the program: the program's entry, or a boundary of the compose and UI runtimes (`compose`, `ui`). What the program did before the error (output, assignments, state writes) MUST stand.

#### Scenario: An error leaves three functions
- **WHEN** `fun zero(): Int = 0`, `fun inner(): Int { println("inner"); val n = 1 / zero(); println("lost"); return n }`, `fun middle(): Int { val n = inner(); println("lost"); return n }` and `fun main() { println("start"); println(middle()); println("lost") }` run with `--check-allocations`
- **THEN** stdout is `start` and `inner`, stderr is `panic: division by zero` and the location of `1 / zero()`, and the exit status is 101

#### Scenario: An error leaves a closure, a default generator and a top-level initializer
- **WHEN** `fun zero(): Int = 0` is declared and a `main` prints `start` and then runs `apply { 1 / zero() }` with `fun apply(f: () -> Int): Int = f() + 1`, or calls `pick()` with `fun pick(n: Int = 1 / zero()): Int = n`, or prints `V` with `val V: Int = 1 / zero()`, each with `--check-allocations`
- **THEN** each form prints `start`, writes `panic: division by zero` and the location of its division to stderr, and exits with status 101

### Requirement: A Raised Error Frees What Its Frames Hold
Each function a raised error leaves MUST drop every value it holds there, exactly once and newest first, as a `return` at that point would: locals, temporaries, the arguments it owns, owned closure environments, boxes and shares, with their drop hooks. A value moved away before the error MUST NOT be dropped by it. A run that ends with an uncaught error MUST pass the allocation check.

#### Scenario: Hooks run newest first on the way out
- **WHEN** with the `Noisy` of "Locals run their hooks in reverse order", `fun zero(): Int = 0` and `fun work(a: Noisy): Int { val b = Noisy("b"); val c = Noisy("c"); return 1 / zero() }` are declared and `fun main() { val m = Noisy("m"); println(work(Noisy("a"))) }` runs with `--check-allocations`
- **THEN** stdout is `drop c`, `drop b`, `drop a` and `drop m`, one per line, stderr holds only the runtime error, and the exit status is 101

#### Scenario: A moved value is dropped by its new owner only
- **WHEN** with that `Noisy`, `fun zero(): Int = 0`, `fun keep(n: Noisy): Int = 1 / zero()` and `fun main() { val a = Noisy("a"); val b = Noisy("b"); println(keep(a)) }` run with `--check-allocations`
- **THEN** stdout is `drop a` and `drop b`: `keep` drops the value it was given, and `main`, on its way out, drops only `b`

#### Scenario: Every kind of owner is freed
- **WHEN** `struct Todo { val title: String }` and `fun zero(): Int = 0` are declared and `fun main() { val s = "a" + "b"; val xs = listOf("c" + "d", "e" + "f"); val h = Heap(Todo("g" + "h")); val r = Rc(Todo("i" + "j")); val r2 = r.clone(); val n: String? = "k" + "l"; val f: () -> Int = { r2.title.length }; println(f()); println(xs[2]) }` runs with `--check-allocations`
- **THEN** stdout is `2`, stderr holds only `panic: list index 2 out of range for size 2` with its location, and the exit status is 101: nothing is reported as leaked or freed twice

#### Scenario: A value moved in one branch before the error
- **WHEN** with that `Noisy`, `fun zero(): Int = 0`, `fun take(n: Noisy) {}` and `fun work(c: Bool): Int { val a = Noisy("a"); val b = Noisy("b"); if (c) take(a); return 1 / zero() }` are declared, and a `main` prints `work(true)`, or `work(false)`, with `--check-allocations`
- **THEN** the first prints `drop a` and `drop b`, the second `drop b` and `drop a`, and both exit with status 101 and no leak

#### Scenario: Hooks run in a return's order
- **WHEN** with that `Noisy` and `fun zero(): Int = 0`, `fun work(fail: Bool): Int { var a = Noisy("a1"); val b = Noisy("b"); a = Noisy("a2"); val c = Noisy("c"); return if (fail) 1 / zero() else 0 }` is declared and a `main` calls `work(false)` and then `work(true)` with `--check-allocations`
- **THEN** stdout is `drop a1` and the three hooks `work(false)`'s return runs, then `drop a1` and the same three hooks in the same order, and the exit status is 101: the error drops what a `return` there drops, in its order

#### Scenario: An argument that raises beside a moved one
- **WHEN** with that `Noisy`, `fun take(n: Noisy, k: Int): Int = k` and `fun main() { val xs = listOf(1); val a = Noisy("a"); println(take(a, xs[3])) }` run with `--check-allocations`
- **THEN** stdout is `drop a`, stderr holds only `panic: list index 3 out of range for size 1` with its location, and the exit status is 101: `a` was still `main`'s when the element read failed

#### Scenario: A closure that owns a capture built before a raising argument
- **WHEN** `fun run(f: () -> Int, x: Int): Int = f() + x`, `fun boom(x: Int): Int = 10 / x` and `fun main() { val s = "abc" + "d"; println(run({ s.length }, boom(1))); val t = "abcd" + "e"; println(run({ t.length }, boom(0))) }` run with `--check-allocations`
- **THEN** stdout is `14`, stderr holds only `panic: division by zero` with its location, and the exit status is 101: the closure holding `t` was freed once

#### Scenario: A value moved on one branch before a raising call
- **WHEN** `fun take(s: String): Int = s.length`, `fun boom(x: Int): Int = 10 / x` and `fun f(c: Boolean, z: Int): Int { val s = "x" + "y"; var n = 0; if (c) n = take(s); return n + boom(z) }` are declared and `main` prints `f(true, 1)`, `f(false, 1)` and `f(true, 0)` with `--check-allocations`
- **THEN** stdout is `12` and `10`, stderr holds only the division's error, and the exit status is 101: `s`, moved on the path that raises, is not released by `f`

#### Scenario: A destructured value and a raising call
- **WHEN** `struct Pair { val a: String, val b: String }`, that `take` and that `boom` are declared and `fun main() { val (a, b) = Pair("a" + "1", "b" + "2"); val n = take(a); println(n + boom(0) + b.length) }` runs with `--check-allocations`
- **THEN** stderr holds only the division's error and the exit status is 101: `b` is released once and `a`, moved, by `take`

#### Scenario: A closure built before a raising argument
- **WHEN** with the `Noisy` of "Locals run their hooks in reverse order", `fun run(f: () -> Int, x: Int): Int = f() + x` and that `boom`, `fun main() { val n = Noisy("kept"); val m = Noisy("captured"); println(run({ m.name.length }, boom(0))) }` runs with `--check-allocations`
- **THEN** each hook runs once, stderr holds only the division's error, and the exit status is 101

#### Scenario: A replacement through a reference before a raise
- **WHEN** with that `Noisy`, `struct Holder { var n: Noisy }` and `mut fun Holder.change(v: Noisy, z: Int): Int { n = v; return boom(z) }`, `fun main() { var h = Holder(Noisy("first")); println(h.change(Noisy("second"), 1)); println(h.change(Noisy("third"), 0)) }` runs with `--check-allocations`
- **THEN** each of the three values' hooks runs once, stderr holds only the division's error, and the exit status is 101: the write through the receiver moved `v`, which the raise does not release again

#### Scenario: A field dropped before its write and a raise
- **WHEN** with that `Noisy` and `struct Pair { var a: Noisy, var b: Noisy }`, `fun main() { var p = Pair(Noisy("a1"), Noisy("b")); p.a = Noisy("a2"); println(boom(0)) }` runs with `--check-allocations`
- **THEN** stdout is `drop a1` and then the hooks of `a2` and `b`, stderr holds only the division's error, and the exit status is 101: the assignment's drop of a field leaves `p` recorded

#### Scenario: An access held below the protected call
- **WHEN** a headless app's handler holds an access to a remembered struct's list while it reads a top-level value whose initializer divides by zero, and the script clicks it, then a button that assigns the list, then the first again, under `--check-allocations`
- **THEN** each click of the first reports the error with `  uncaught in an event handler`, the assignment is not a conflicting access, and the exit status is 101: the raise ended the accesses of the frames it left, and only those

#### Scenario: A substring out of range is raised
- **WHEN** with that `Noisy`, `fun cut(s: String, end: Int): String { val n = Noisy("cut"); return s.substring(1, end) }` and `fun main() { val m = Noisy("main"); val s = "ab" + "c"; println(cut(s, 3)); println(cut(s, 5)) }` run with `--check-allocations`
- **THEN** stdout is `drop cut`, `bc`, `drop cut` and `drop main`, stderr holds only `panic: string range 1..5 out of range for length 3` and the location of the call, and the exit status is 101: the entry raised after freeing what it made, and the error object, released at `main`, is not reported

#### Scenario: A superclass initializer that raises
- **WHEN** `open class Base(d: Int)` initializes a `Part` property, then `val n: Int = 10 / d`, then another `Part`, `class Derived(d: Int) : Base(d)` adds a `Part` of its own, and `main` makes a thousand `Derived(1)` and then a `Derived(0)` under `--check-allocations`
- **THEN** stderr holds only the division's error and the exit status is 101: the half-built object is released with the part written before the error, and nothing is released for the rest

### Requirement: Fatal Errors End the Program Without Cleanup
The fatal errors MUST end the program where they happen, printed as "Runtime Errors End the Program" states, with status 101, no further code and no drop: out of memory; an error raised in a drop hook, a clone hook, or an `equals` operator that glue or a comparison runs; a stack overflow or a conflicting field access inside glue; composition and UI misuse; event script and display failures. The allocation check MUST NOT run.

#### Scenario: An equals operator that raises inside a list search
- **WHEN** `fun zero(): Int = 0`, `struct Key { val k: Int }` and `operator fun Key.equals(other: &Key): Bool = k / zero() == other.k` are declared and `fun main() { val s = "a" + "b"; val xs = listOf(Key(1)); val key = Key(1); println(xs.contains(key)); println("lost") }` runs with `--check-allocations`
- **THEN** stdout is empty, stderr holds only `panic: division by zero` and the location of `k / zero()`, and the exit status is 101: `s` and `xs` are never freed and no leak is reported

#### Scenario: A clone hook that raises
- **WHEN** `fun zero(): Int = 0`, `struct Tag : Clone { val n: Int }` and `operator fun Tag.clone(): Tag = Tag(n / zero())` are declared and `fun main() { val t = Tag(1); val u = t.clone(); println("lost") }` runs
- **THEN** stderr holds `panic: division by zero` located in the hook, and the exit status is 101

### Requirement: A Top-Level Initializer That Raises Runs Again
When a top-level value's initializer raises, the value MUST stay uninitialized and the error MUST continue in the code whose read ran the initializer. The next read of the value MUST run the initializer again.

#### Scenario: Two reads of a value whose initializer raises
- **WHEN** `fun zero(): Int = 0`, `fun make(): Int { println("init"); return 10 / zero() }` and `val V: Int = make()` are declared, and a headless app composes `Button(onClick = { println(V) }) { Text("read") }` under `--check-allocations` with the script `click "read"` and `click "read"`
- **THEN** stdout is `init` and `init`, stderr holds the division's error twice, each with `  uncaught in an event handler`, and the exit status is 101

### Requirement: The Exit Status of a Run That Reported an Error
When `main` returns after an uncaught error was reported at a boundary where the program went on (`ui`), `prism run` MUST run the end-of-run steps as for any return, the allocation check included, and exit with status 101, or with 102 when the check fails.

#### Scenario: An app that reported an error and was closed
- **WHEN** `fun zero(): Int = 0` is declared and a headless app composes `Button(onClick = { println(1 / zero()) }) { Text("boom") }`, calls `println("after")` once `runApp` returns, and runs under `--check-allocations` with the script `click "boom"`
- **THEN** stdout is `after`, stderr holds `panic: division by zero`, its location and `  uncaught in an event handler`, and the exit status is 101

### Requirement: Injecting an Error
`prism run --inject-error=<n>`, before the file, MUST make the n-th entry into a function of the program, counting `main`'s as the first, raise the runtime error `injected error` located at that function's declaration, and MUST change nothing else. `--inject-error=count` MUST run the program unchanged and then write `inject: <count> function entries` to stderr.

#### Scenario: Injecting at the second entry
- **WHEN** `fun size(s: String): Int = s.length` and `fun main() { val a = "x" + "y"; val n = size("p" + "q") }` run with `prism run --check-allocations --inject-error=2 main.prism`
- **THEN** stderr is `panic: injected error` and the location of the declaration of `size`, and the exit status is 101: `size` freed its argument and `main` freed `a`

#### Scenario: Counting the entries
- **WHEN** the same program runs with `--inject-error=count`
- **THEN** stderr is `inject: 2 function entries`, and the exit status is 0

#### Scenario: Every executable fixture balances under injection
- **WHEN** the fixture suite runs an executable case or an app session with `--check-allocations` and an error injected at its first entry, at its last, and at two entries chosen from the case's name
- **THEN** no run reports a leak, an invalid free or an internal error, or ends on a signal, whatever its status and output

### Requirement: A Raise Never Leaves a Frame of the Runtime
Under `--check-allocations`, before an error unwinds, the runtime MUST check the frames it is about to leave: those of the runtime entry that raised, if any, then only frames of generated code, down to the protected call. A frame of the runtime below a frame of generated code MUST end the program with `panic: internal error: a raise would leave a frame of the runtime` and the name of that frame's function, with status 101.

#### Scenario: A runtime frame between two Prism frames
- **WHEN** a Rust test, with the check armed, calls through the protected call a Rust function that calls a generated function directly, and that function divides by zero
- **THEN** the run ends with `panic: internal error: a raise would leave a frame of the runtime`, naming the Rust function, and no record is released

#### Scenario: The checked suite
- **WHEN** the fixture suite and the example sessions run, each under `--check-allocations`
- **THEN** no run reports that internal error

### Requirement: Errors Are Measured Against Targets
On a release build, a timing benchmark (`error_timing`) MUST report, against figures recorded in it before errors were raised: naive `fib(40)`, a loop of 500 million small calls and a loop of 300 million calls of a function value (within 2% each); a loop that allocates and calls (6%); a protected call that does not raise (50 instructions over a direct call); and an error raised and released through 2 and through 22 frames (20 ns, and 2.5 ns per frame).

#### Scenario: Running the error benchmark
- **WHEN** `cargo test --release -p prism-cli --test error_timing -- --ignored --nocapture` runs on a developer machine
- **THEN** it prints each program's instructions, the fewest of 16 runs, beside the figure recorded with errors fatal and its target, with its fastest time; the protected call's cost in instructions; the raise's figures as the fastest of 16 rounds; and fails on a figure only when `PRISM_ASSERT_TIMING=1` is set

### Requirement: Values Read Through a Type-Parameter Position Are Checked
A value read from a property, parameter or result declared with a type parameter, where it meets a position of another type, MUST be checked as a cast is: a word that does not hold a value of that type, such as one an unchecked cast (`x as Box<Int>`) let in, MUST be the runtime error `class cast: <found> cannot be cast to <type>`, located at the read, never a value of another type.

#### Scenario: A box of a pet read as a box of numbers
- **WHEN** `class Box<T>(val value: T)` and `class Pet(val id: Int)` are declared and a `main` prints `before` and then runs `val any: Any = Box(Pet(1)); val b = any as Box<Int>; println(b.value + 1)`
- **THEN** stdout holds `before` and a newline, stderr holds `panic: class cast: main::Pet cannot be cast to Int`, located at `b.value`, and the exit status is 101: the cast checked the class only

### Requirement: Objects of a Generic Class Are Named Without Arguments
The leak report, a failed cast and the default `toString()` MUST name an object of a generic class by the class alone, without type arguments, since none exists at run time.

#### Scenario: A cycle of generic nodes
- **WHEN** `main.prism` declares `class Node<T>(val value: T) { var next: Node<T>? = null }` and its `main` runs `val a = Node(1)` on line 3, the call starting at column 13, and then `a.next = a`, with `--check-allocations`
- **THEN** stderr holds `  main::Node, created at main.prism:3:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:3:13) -> main::Node (main.prism:3:13)`, and the exit status is 102

### Requirement: Generic Classes Are Measured Against Targets
On a release build, `generic_timing` MUST report, each against a baseline: a `Box<Int>` property read (target: 0.2 ns over a final class's `Int`); a call through `Comparator<Int>` (1.2 ns over a final member of two `Int`s); a direct call of an override in the generic form (0.9 ns over the same); a `Box<Int>` made and dropped (0.3 ns over a final class holding an `Any?`); and, without targets, the same of `Box<Long>` and a call through a thunk.

#### Scenario: Running the generic benchmark
- **WHEN** `cargo test --release -p prism-cli --test generic_timing -- --ignored --nocapture` runs on a developer machine
- **THEN** it prints each figure as the difference of the medians of 15 interleaved runs of a program and its baseline, beside its target, and fails on a time only when `PRISM_ASSERT_TIMING=1` is set

### Requirement: The Errors of Enum Classes and Exhaustive Whens
`valueOf` of an unknown name MUST raise the run-time error `IllegalArgumentException` with the message `No enum constant <package>.<Enum>.<name>`, and a `when` that matches nothing at run time MUST raise `NoWhenBranchMatchedException`; each is located, reported and recovered at its boundary as any run-time error until `exceptions-surface` makes them classes.

#### Scenario: A bad name in a handler
- **WHEN** a headless app's click handler calls `Mode.valueOf("Up")` for `enum class Mode { On, Off }` of `package app`, and the session clicks twice
- **THEN** stderr reports `No enum constant app.Mode.Up` twice, each as uncaught in an event handler, and the app goes on

### Requirement: Objects and Entries Are Freed by the Allocation Check
Under `--check-allocations`, objects and enum entry tables MUST be dropped when `main` returns with the top-level values, in reverse order of initialization, so that no leak is reported for them.

#### Scenario: An object holding a string
- **WHEN** `object Names { val first: String = "a" + "b" }` and `fun main() { println(Names.first) }` run with `--check-allocations`
- **THEN** stdout is `ab` and the exit status is 0, with no leak reported

### Requirement: Data Classes Are Measured Against Targets
`data_timing.rs` MUST report, on a release build, each over its baseline: a data class of three properties made and dropped over a plain class (target +0.2 ns), `copy` over construction (+1.5 ns), `==` of equal distinct objects of three properties (2.0 ns) and of ten `Int`s (2.5 ns), `==` of an object with itself (0.5 ns), `hashCode()` of ten `Int`s (2.5 ns) and an object's member access over a local's (+0.5 ns).

#### Scenario: The data class figures
- **WHEN** `cargo test --release -p prism-cli --test data_timing -- --ignored --nocapture` runs
- **THEN** it prints each figure beside its target, failing on a miss only with `PRISM_ASSERT_TIMING=1`

### Requirement: A Rust Panic Is a Run-Time Error
A panic caught by a shim MUST be raised at the Prism call as the run-time error `RustPanicException: <message>`, where the message is the panic's `&str` or `String` payload, or `Box<dyn Any>` for any other, and MUST unwind and be reported like any other run-time error ("Runtime Errors End the Program"). Rust's own panic report MUST NOT be written.

#### Scenario: A panic with a formatted message
- **WHEN** an exported function runs `panic!("no user {}", 7)` from `main`
- **THEN** stderr is exactly `panic: RustPanicException: no user 7` and `  at <the call's location>`, and the status is 101

#### Scenario: A panic whose payload is not text
- **WHEN** an exported function runs `std::panic::panic_any(7)`
- **THEN** the message is `Box<dyn Any>`

### Requirement: Counting Modes Run the Same Program
`prism run` MUST accept the counting mode in `PRISM_COUNTS`: `all` (the default), `naive`, or `all` less the listed rules (`-lent`, `-fusion`, `-immediates`, `-last-use`). Every mode MUST give the same output, exit status and allocation report for a program whose output does not depend on destruction order, since the modes differ only inside bodies. The mode MUST be part of every code cache key, and bodies of different modes MUST link and run together.

#### Scenario: Naive and optimized runs agree
- **WHEN** an executable fixture runs with `--check-allocations`, once with `PRISM_COUNTS=naive` and once with the default mode
- **THEN** both runs print the same output, exit with the same status and report no leak or invalid free

#### Scenario: A mode does not reuse another mode's code
- **WHEN** a program runs with the default mode on a build cache, then with `PRISM_COUNTS=naive` on the same cache
- **THEN** the second run compiles the program's units anew and writes their entries under another key

#### Scenario: A naive library under an optimized program
- **WHEN** `PRISM_COUNTS=naive PRISM_COUNTS_LIBRARY=1` runs a program that adds to and reads from a `mutableListOf` of objects, with `--check-allocations`
- **THEN** it prints what the default mode prints, and the allocation check reports nothing

### Requirement: A Removal That Changes a Program Is Named
`PRISM_COUNTS_LIMIT=<n>` MUST apply only the first `n` removals of the run, numbered in the order of units, bodies and statements. When a program behaves differently in the default mode and in the naive one, the fixture harness MUST find by bisection the first removal that makes the difference and report its rule, body, source location and statement.

#### Scenario: The limit at zero is the naive mode
- **WHEN** a program runs with `PRISM_COUNTS_LIMIT=0`
- **THEN** its generated code removes no count, as with `PRISM_COUNTS=naive`

#### Scenario: A wrong removal is named
- **WHEN** a test build makes the fusion rule ignore calls in its window and the fixture harness runs `replace(h, h.child)` of "A value read from a var property is retained for the call"
- **THEN** the harness reports `counts: removal <k> (fusion) in main::main at main.prism:<line>:<column>` with the statement, and the run with the limit just below it passes

### Requirement: Counts Are Measured Against Bounds
On a release build, `count_timing` MUST report the instructions per operation, over each operation's baseline, of `ArrayList.add` of an `Int`, `xs[i]` through `MutableList<Int>`, the index loop over an `ArrayList`, a map `get` with `Int` and `String` keys, a class value passed down five calls, a member call, a direct call in the generic form, a call through `Comparator<Int>`, a two-level construction and a read of a `var` property of class type, each beside its bound.

#### Scenario: Running the count benchmark
- **WHEN** `cargo test --release -p prism-cli --test count_timing -- --ignored --nocapture` runs
- **THEN** it prints each row's fewest instructions per operation over its baseline, in both counting modes, beside its bound (`add` 125, `xs[i]` 48, the loop 36, `get` 400 and 705, the chain 6, the member call 4, the generic-form call 18, `Comparator<Int>` 50, the construction 55, the `var` read 10), and fails on a bound only when `PRISM_ASSERT_TIMING=1` is set

#### Scenario: Every executable fixture balances under injection in both modes
- **WHEN** the nightly workflow runs every executable fixture and example session with `PRISM_INJECT=all`, in the default mode and with `PRISM_COUNTS=naive PRISM_COUNTS_LIBRARY=1`
- **THEN** no run reports a leak, an invalid free, a write to freed memory or an internal error, or ends on a signal
