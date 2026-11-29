# vararg-parameters Specification

## Purpose
Defines Kotlin-style variadic parameters: the `vararg` modifier on a function's parameter, the parameter as an owned `List<T>` the caller builds, how a call's arguments fill it (elements, the parameters after it, empty calls), how its elements are typed with the existing generic inference, spread arguments passing a whole list, trailing lambdas never binding to it, vararg as a property of the declaration rather than of function types, elements as stored list values, which operator functions may take one, and the compile-time cost of a vararg call. The syntax is in `syntax`, `listOf` in `collections`, and how vararg calls are represented and run in `typed-tree`, `mir`, `compilation-and-abi` and `execution`.

## Requirements

### Requirement: Positional Arguments Fill the Vararg
A call MUST bind positional arguments to the parameters before the vararg in order, then every further positional argument, in order, as an element of the vararg. Parameters after the vararg MUST be given by name, by the trailing lambda, or by their default. A call with no element MUST pass an empty list, so a vararg parameter is never missing.

#### Scenario: Elements and later parameters
- **WHEN** `fun line(prefix: String, vararg words: String, separator: String = " "): Int = words.size` is declared and `fun f(): Int = line("a", "b", "c") + line("a") + line("a", "b", separator = "-")` is checked
- **THEN** the file typechecks: the calls pass two, zero and one elements, and the third gives `separator` by name

#### Scenario: A parameter after the vararg needs a name
- **WHEN** `fun f(vararg xs: Int, last: Int): Int = last` is declared and `fun g(): Int = f(1, 2)` and `fun h(): Int = f(1, 2, last = 3)` are checked
- **THEN** the type checker emits `E4004` for `g`, saying that `last` is missing, and accepts `h`

### Requirement: A Vararg's Elements Are Written Together
The elements of a vararg MUST be consecutive positional arguments: a named argument written between two of them MUST be rejected with `E4004`. The vararg's list MUST be evaluated as one argument, at the position of its first element, its elements left to right.

#### Scenario: A named argument between elements rejected
- **WHEN** `fun f(vararg xs: Int, last: Int = 0): Int = last` is declared and `fun g(): Int = f(1, last = 2, 3)` is checked
- **THEN** the type checker emits `E4004` at `3`, saying that the elements of `xs` must be written together

### Requirement: Elements Are Typed as Parameters of the Element Type
A call with `n` elements MUST be checked as a call of the declaration with the vararg replaced by `n` by-value parameters of its element type. For a generic element type, the written type arguments, the expected type and the elements' joined types MUST give the type arguments as for any generic call; a conflicting element MUST be `E4004` at it, and an unsolved type parameter `E4013`.

#### Scenario: Inferring the element type
- **WHEN** `fun <T> bag(vararg xs: T): List<T> = xs` is declared and `fun f(a: String, b: String) { val x = bag(1, 2); val y = bag(1, null); val z: List<String> = bag(); val w = bag<Double>(); val v = bag(a, b) }` is checked
- **THEN** the file typechecks: `x` is a `List<Int>`, `y` a `List<Int?>`, `z` a `List<String>`, `w` a `List<Double>` and `v` a `List<String>`, and `a` and `b` are moved into the call

#### Scenario: Conflicting or unsolved element types rejected
- **WHEN** `fun <T> bag(vararg xs: T): List<T> = xs` is declared and `fun f() { val a = bag(1, 2.0) }` and `fun g() { val b = bag() }` are checked
- **THEN** the type checker emits `E4004` at `2.0` and `E4013` for `b`, naming `T`

#### Scenario: Elements of a declared type
- **WHEN** `fun sum(vararg xs: Int): Int = xs.size` is declared and `fun f(r: &Int): Int = sum(1, r, "a")` is checked
- **THEN** the type checker emits `E4004` at `"a"` only: `r` is copied out of its borrow as an `Int` argument

### Requirement: Trailing Lambdas Never Bind to a Vararg
A trailing lambda whose callee's last parameter is a vararg MUST be rejected with `E4004`, with help saying to pass it inside the parentheses. A function-typed parameter after the vararg MUST take the trailing lambda as any last parameter does.

#### Scenario: A trailing lambda for a vararg rejected
- **WHEN** `fun <T> bag(vararg xs: T): List<T> = xs` is declared and `fun f() { val actions = bag({ 1 }) { 2 } }` is checked
- **THEN** the type checker emits `E4004` at the trailing lambda, saying that a vararg's elements are passed inside the parentheses

#### Scenario: A trailing lambda after a vararg
- **WHEN** `fun on(vararg keys: Int, action: () -> Unit) { action() }` is declared and `fun f() { on(1, 2) { println("run") } }` is checked
- **THEN** the file typechecks, `keys` taking two elements and `action` the trailing lambda

### Requirement: Vararg Belongs to the Declaration
Whether a parameter is a vararg MUST be a property of the function's declaration, like its parameter names and defaults, not of its type: the function's type MUST have a `List<E>` parameter in its place, and a call of a function value MUST never pack elements.

#### Scenario: A vararg function as a value
- **WHEN** `fun sum(vararg xs: Int): Int = xs.size` is declared and `fun f(): Int { val g = sum; return g(listOf(1, 2)) }` and `fun h(): Int { val g = sum; return g(1, 2) }` are checked
- **THEN** the type checker accepts `f`, where `g` has type `(List<Int>) -> Int`, and emits `E4004` for the call in `h`

#### Scenario: Reloading a vararg function
- **WHEN** a program runs under `prism run --watch` with `--check-allocations`, its `main` calls `sum(1, 2, 3)` twice, and between the calls the body of `lib/math.prism`'s `public fun sum(vararg xs: Int): Int` changes from summing its elements to `xs.size * 10`
- **THEN** the reload applies `lib/math.prism` alone, since the machine signature takes the same list, and the program prints `6` then `30` and frees every list once

### Requirement: Operator Functions Take a Vararg Only for Indices and Calls
As in Kotlin, only `get`, `set` and `invoke` operator functions MAY declare a vararg parameter, and `set` only among its indices, before its value parameter. Any other convention with a vararg, and a `set` whose value parameter is the vararg, MUST be rejected with `E4035`. An indexed assignment through a `set` whose indices end with a vararg MUST pass the written indices as the vararg's elements and the assigned value to the last parameter.

#### Scenario: Vararg operator shapes
- **WHEN** `struct V : Copy { val x: Int }` is declared with, in turn, `operator fun V.plus(vararg o: Int): Int = 0`, `operator fun V.contains(vararg o: Int): Bool = true`, `operator mut fun V.set(i: Int, vararg value: Int) {}`, and with `operator fun V.get(vararg i: Int): Int = 0` and `operator fun V.invoke(vararg o: Int): Int = 0`
- **THEN** the type checker emits `E4035` for each of the first three, saying which conventions may have a vararg or that `set`'s value parameter cannot be one, and accepts `get` and `invoke`

#### Scenario: Indexing with vararg indices
- **WHEN** `struct Grid { var cells: List<Int> }` is declared with `operator fun Grid.get(vararg at: Int): Int` and `operator mut fun Grid.set(vararg at: Int, value: Int)` over `cells[at.size]`, and `fun main() { var g = Grid(listOf(0, 0, 0)); g[1, 1] = 5; g[1, 1] += 2; g[9] = 3; println(g[1, 1]); println(g[4]) }` runs with `--check-allocations`
- **THEN** it prints `7` and `3`, each on its own line, and exits with status 0

### Requirement: Vararg Calls Cost Linear Compile Time
Typing a call with a vararg MUST cost time linear in its arguments, using the existing generic call inference over the expanded parameters, with no search over candidate types and no analysis beyond the call.

#### Scenario: Many vararg calls check in linear time
- **WHEN** `compile_timing`'s `vararg-calls` shape generates files of 256, 1,024 and 4,096 functions, each calling a generic and a non-generic vararg function with eight elements, a spread and a named argument after the vararg, and runs under `PRISM_ASSERT_TIMING=1`
- **THEN** checking time grows by at most 4.6 times per fourfold growth

### Requirement: A Vararg Candidate Comes After a Fixed One
Among overloads, a candidate's `vararg` parameter MUST accept the positional arguments from its position on as its elements, each of the element type, or one spread, as a call of that function alone does. When a candidate without a `vararg` and one with a `vararg` both accept a call and their parameter types do not decide, the one without MUST be chosen. A spread MUST be accepted only by a candidate with a `vararg`.

#### Scenario: A fixed parameter before a vararg
- **WHEN** `fun join(a: Int): Int = 1`, `fun join(vararg xs: Int): Int = 2` and a `main` that prints `join(7)`, `join(7, 8)`, `join()` and `join(*listOf(7))` run in a file importing `/prism/core` and `/prism/collections`
- **THEN** it prints `1`, `2`, `2` and `2`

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
