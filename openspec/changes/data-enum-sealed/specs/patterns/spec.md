## REMOVED Requirements

### Requirement: Destructuring Takes Only Structs
**Reason**: any value whose type has `componentN` functions is destructured by position, as in Kotlin; only a struct keeps destructuring by field names.
**Migration**: "Destructuring a Struct Names Its Fields" and "Destructuring Through componentN".

## ADDED Requirements

### Requirement: When Conditions Test Types and Membership
A branch of a `when` with a subject MUST accept, beside patterns and values, the conditions `is T` and `!is T`, testing the subject's type with the rules of type tests, and `in e` and `!in e`, true when `e.contains(subject)` (an operator member or extension) is, or for a range literal when the subject is in the range. Conditions are separated by commas and MAY be followed by a guard.

#### Scenario: Kotlin's conditions in one when
- **WHEN** `interface Shape`, `class Circle(val r: Int) : Shape` and `class Square(val s: Int) : Shape` are declared and `fun f(x: Any, n: Int): String = when (x) { is Circle -> "circle"; !is Shape -> "other"; else -> "square" }` and with `class Odd { operator fun contains(n: Int): Boolean = n % 2 == 1 }`, `fun g(n: Int, odd: Odd): String = when (n) { in odd -> "odd"; !in 0..9 -> "big"; else -> "small" }` print `f(Circle(1), 0)`, `f(1, 0)`, `f(Square(2), 0)`, `g(3, Odd())`, `g(12, Odd())` and `g(4, Odd())`
- **THEN** stdout is `circle`, `other`, `square`, `odd`, `big` and `small`, one per line

#### Scenario: A guard after a type test
- **WHEN** `sealed interface S { data class Success(val refreshing: Boolean) : S; data object Loading : S }` is declared and `fun f(s: S): String = when (s) { is S.Success if s.refreshing -> "refreshing"; is S.Success -> "ok"; S.Loading -> "loading" }` prints `f(S.Success(true))`, `f(S.Success(false))` and `f(S.Loading)`
- **THEN** stdout is `refreshing`, `ok` and `loading`

### Requirement: A Branch's Type Tests Narrow Its Subject
In a branch whose conditions are all `is` tests, a subject that is a stable path, or the `val` of `when (val x = e)`, MUST have the facts those tests give, joined as type facts are at a join, in its guard and its body.

#### Scenario: A sealed state read in its branches
- **WHEN** with that `S`, `fun f(state: S): S = when (state) { is S.Success -> state.copy(refreshing = true); else -> S.Loading }` and `fun g(make: () -> S): Boolean = when (val s = make()) { is S.Success -> s.refreshing; S.Loading -> false }` are checked
- **THEN** both typecheck, `state` and `s` being an `S.Success` in the first branch

### Requirement: Exhaustiveness Over Sealed Types and Enum Classes
A sealed type MUST be covered by covering each direct subtype: an object by its value or `is`, a sealed subtype by `is` or by covering its subtypes, any other subtype by `is`. An enum class MUST be covered by naming each entry. A subtype another file cannot see MUST need `else` there. A guarded branch covers nothing. `E4009` MUST name what is missing as Kotlin does: `is Expr.Call`, `Color.Blue`.

#### Scenario: A missing subtype named
- **WHEN** `sealed interface Expr { data class Num(val v: Int) : Expr; data class Neg(val e: Expr) : Expr; sealed interface Op : Expr; data class Add(val a: Expr, val b: Expr) : Op; data object Zero : Op }` is declared and `fun f(e: Expr): Int = when (e) { is Expr.Num -> 1; is Expr.Neg -> 2; is Expr.Add -> 3 }` and `fun g(e: Expr): Int = when (e) { is Expr.Num -> 1; is Expr.Neg -> 2; is Expr.Op -> 3 }` are checked
- **THEN** the type checker emits `E4009` for `f`, stating that `Expr.Zero` is not covered, and accepts `g`

#### Scenario: Objects of a sealed class matched by value
- **WHEN** `sealed class Expr { data class Num(val value: Int) : Expr(); object Zero : Expr() }` is declared and `fun eval(e: Expr): Int = when (e) { is Expr.Num -> e.value; Expr.Zero -> 0 }` prints `eval(Expr.Num(3))` and `eval(Expr.Zero)`, run with `--check-allocations`
- **THEN** stdout is `3` and `0`, and no allocation is reported

#### Scenario: A missing entry named
- **WHEN** `enum class Color { Red, Green, Blue }` is declared and `fun f(c: Color?): Int = when (c) { Color.Red -> 1; Green -> 2; null -> 0 }` is checked
- **THEN** the type checker emits `E4009`, stating that `Color.Blue` is not covered

### Requirement: When Statements Over Sealed Types and Enum Classes Are Exhaustive
A `when` used as a statement whose subject's type is a sealed type or an enum class, or the nullable of one, MUST be exhaustive as a `when` used as a value is, with `E4009` otherwise, as in Kotlin since 1.7. A statement over any other subject, a `Boolean` or a Prism `enum` included, MUST still need no coverage.

#### Scenario: A statement over an enum class
- **WHEN** `enum class Plain { A, B, C }` and `enum Old { X, Y }` are declared and `fun f(p: Plain) { when (p) { Plain.A -> println("a") } }` and `fun g(o: Old, b: Boolean) { when (o) { Old.X -> println("x") }; when (b) { true -> println("t") } }` are checked
- **THEN** the type checker emits `E4009` in `f`, stating that `Plain.B` is not covered, and accepts `g`

### Requirement: A When That Matches Nothing at Run Time Raises
An exhaustive `when` without `else` over a sealed type or an enum class MUST end its fall-through, the path where no branch matched, in MIR's `unreachable` terminator, which is a raise site and is lowered to the raise of the run-time error `NoWhenBranchMatchedException`, recovered at its boundary as any run-time error,, never to undefined behaviour or an abort. No program reaches it today, since every reload that changes a type a `when` tests runs `main` again.

#### Scenario: The fall-through of an exhaustive when is a raise
- **WHEN** `sealed interface S { data class A(val n: Int) : S; data object B : S }` and `fun f(s: S): Int = when (s) { is S.A -> 1; S.B -> 2 }` are dumped with `prism dump-mir`
- **THEN** the block reached when neither branch matches ends in `unreachable`, the terminator the code generator lowers to the raise of `NoWhenBranchMatchedException`

### Requirement: Destructuring a Struct Names Its Fields
The value of a destructuring declaration whose entries name fields, as "Destructuring Declarations Name Fields" says, MUST be a struct or a reference to one; an enum MUST be `E4024`, with help suggesting a `when`.

#### Scenario: Destructuring an enum rejected
- **WHEN** `enum Box { Of(Int) }` is declared and `fun f(b: Box) { val (x) = b }` is checked
- **THEN** the type checker emits `E4024`

### Requirement: Destructuring Through componentN
A destructuring declaration whose value is not a struct MUST declare one local per entry from the calls `component1()`, `component2()`, … of the value, in order, each an `operator` member or extension. `_` MUST call nothing, an entry's written type MUST be checked against its component's, and an entry with no `componentK` MUST be `E4024`, naming the missing function; a value of a nullable type MUST be `E4024` once, saying that it may be null.

#### Scenario: Destructuring a data class
- **WHEN** `data class Todo(val id: Int, val title: String, val done: Boolean)` is declared and `fun main() { val (id, title) = Todo(1, "a", false); val (_, _, done: Boolean) = Todo(2, "b", true); println("$id $title $done") }` runs with `--check-allocations`
- **THEN** stdout is `1 a true`, and the exit status is 0

#### Scenario: A missing component
- **WHEN** with that `Todo`, `fun f(t: Todo) { val (a, b, c, d) = t }` is checked
- **THEN** the type checker emits `E4024`, saying that `Todo` has no `component4()`

#### Scenario: Destructuring a nullable value
- **WHEN** with that `Todo`, `fun f(t: Todo?) { val (a, b) = t }` is checked
- **THEN** the type checker emits `E4024` once, with Kotlin's words that a value that is not nullable is required to call `component1()`, and help to test it for `null` first

#### Scenario: An operator extension gives the components
- **WHEN** `class Point(val x: Int, val y: Int)`, `operator fun Point.component1(): Int = x` and `operator fun Point.component2(): Int = y` are declared and `fun main() { val (a, b) = Point(3, 4); println(a + b) }` runs
- **THEN** stdout is `7`

### Requirement: Destructuring in Loops and Lambdas
`for ((a, b) in xs)` MUST destructure each element through `componentN`, and a lambda parameter written `(a, b)` MUST destructure its argument the same way, beside plain parameters (`{ i, (k, v) -> }`). Each entry follows "Destructuring Through componentN".

#### Scenario: Pairs in a loop and a lambda
- **WHEN** `data class Count(val author: String, val n: Int)` is declared and a `main` loops `for ((author, n) in listOf(Count("ada", 2), Count("bob", 1))) { println("$author $n") }` and calls `listOf(Count("cy", 3)).forEach { (author, n) -> println("$author=$n") }`
- **THEN** stdout is `ada 2`, `bob 1` and `cy=3`, one per line

## MODIFIED Requirements

### Requirement: Destructuring Declaration Syntax
The grammar MUST accept `val (entries) = value` and `var (entries) = value` wherever a local declaration is accepted, with one or more comma-separated entries, each `_`, an identifier optionally followed by `:` and a type, or an identifier followed by `as` and an identifier, and an optional trailing comma. A type annotation after the list, an empty list or any other entry MUST be `E2001`. `as` is a keyword only inside the list.

#### Scenario: Parsing destructuring declarations
- **WHEN** parsing `fun f(u: User) { val (name as n, email,) = u; var (age) = u; val (_, b: Int) = u; val as = 1 }`
- **THEN** the body holds three destructuring declarations, the first binding `n` and `email`, the second a `var` binding `age`, the third skipping its first component and binding `b` of type `Int`, and a local named `as`

#### Scenario: Malformed destructuring declarations rejected
- **WHEN** parsing `val (a, b): Pair = p`, `val () = p` or `val (a.b) = p` inside a function body
- **THEN** the parser reports `E2001` for each

### Requirement: Exhaustiveness Over Nested Patterns
A `when` in value position MUST be exhaustive: every value of its subject's type matches some unguarded pattern or condition. Enums, structs, `Bool` and nullables are covered by their constructors, nested to any depth, and sealed types and enum classes as "Exhaustiveness Over Sealed Types and Enum Classes" says. A wildcard or binding covers anything. A guarded branch, a range, a value that is neither a literal, a payload-free variant, an object nor an entry, and a literal other than `true`, `false` and `null` cover nothing on their own.

#### Scenario: Nested coverage
- **WHEN** `enum Inner { A, B }` and `enum Outer { Wrap(Inner), Empty }` are declared and `fun f(o: Outer): Int = when (o) { Outer.Wrap(Inner.A) -> 1; Outer.Wrap(Inner.B) -> 2; Outer.Empty -> 3 }` is checked
- **THEN** the `when` is exhaustive without `else`

#### Scenario: A literal sub-pattern does not cover its variant
- **WHEN** `enum Box { Of(Int), Empty }` is declared and `fun f(b: Box): Int = when (b) { Box.Of(0) -> 1; Box.Empty -> 2 }` is checked
- **THEN** the type checker emits `E4009`, stating that `Box.Of(_)` is not covered

#### Scenario: A guarded branch covers nothing
- **WHEN** `enum Box { Of(Int), Empty }` is declared and `fun f(b: Box): Int = when (b) { Box.Of(val n) if n > 0 -> 1; Box.Empty -> 2 }` is checked
- **THEN** the type checker emits `E4009`, stating that `Box.Of(_)` is not covered

#### Scenario: Boolean payloads are covered by both literals
- **WHEN** `enum Flag { On(Bool), Off }` is declared and `fun f(x: Flag): Int = when (x) { Flag.On(true) -> 1; Flag.On(false) -> 2; Flag.Off -> 3 }` is checked
- **THEN** the `when` is exhaustive without `else`

#### Scenario: A when statement needs no coverage
- **WHEN** `enum Box { Of(Int), Empty }` is declared and `fun f(b: Box) { when (b) { Box.Of(0) -> println(0) } }` is checked
- **THEN** the file typechecks

### Requirement: Uncovered Values Are Named
A non-exhaustive `when` MUST be reported as `NonExhaustiveWhen` (`E4009`), naming one value that no branch covers as a pattern (`Shape.Rect(_, _)`, `Outer.Wrap(Inner.B)`, `null`, `false`, `_` for an open type) or, for a sealed type or an enum class, as Kotlin names it (`is Expr.Call`, `FeedUiState.Loading`, `Color.Blue`), with help suggesting a branch for it or an `else` branch.

#### Scenario: The missing variant is named
- **WHEN** `enum Shape { Circle(Double), Rect(Double, Double) }` is declared and `fun f(s: Shape): Double = when (s) { Shape.Circle(val r) -> r }` is checked
- **THEN** the type checker emits `E4009`, stating that `Shape.Rect(_, _)` is not covered

#### Scenario: An open type needs a catch-all
- **WHEN** `fun f(x: Int): Int = when (x) { 0 -> 1; 1 -> 2 }` is checked
- **THEN** the type checker emits `E4009`, stating that `_` is not covered

#### Scenario: A missing class of a sealed type is named
- **WHEN** `sealed interface S { class A : S; class B : S }` is declared and `fun f(s: S): Int = when (s) { is S.A -> 1 }` is checked
- **THEN** the type checker emits `E4009`, stating that `is S.B` is not covered
