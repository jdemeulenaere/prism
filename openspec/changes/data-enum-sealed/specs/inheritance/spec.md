## ADDED Requirements

### Requirement: Sealed Classes and Interfaces
`sealed class` and `sealed interface` MUST declare an abstract class or an interface whose direct subtypes are exactly the classes, data classes, objects, interfaces and enum classes that list it as a supertype in the same file, at top level or nested. A sealed class MUST NOT be constructed (`E4047`), and its constructors MUST be `protected` or `private`, `protected` unless written.

#### Scenario: A sealed UI state
- **WHEN** `sealed interface FeedUiState { data object Loading : FeedUiState; data class Success(val count: Int, val isRefreshing: Boolean = false) : FeedUiState; data class Error(val message: String) : FeedUiState }` is declared and a `main` prints a `List` of `FeedUiState.Loading`, `FeedUiState.Success(3)` and `FeedUiState.Error("x")`, each as `FeedUiState`
- **THEN** stdout is `Loading`, `Success(count=3, isRefreshing=false)` and `Error(message=x)`, one per line

#### Scenario: A sealed class is not constructed
- **WHEN** `sealed class Shape { class Dot : Shape() }` is declared and `fun f(): Shape = Shape()` is checked
- **THEN** the type checker emits `E4047`

### Requirement: A Sealed Type's Subtypes Are Declared in Its File
A class, interface or object in another file that lists a sealed type as a direct supertype MUST be `E4045`, saying that the sealed type's subtypes are declared in its file. A subtype of a sealed type's subtype that is not sealed MAY be declared anywhere it could be otherwise.

#### Scenario: A subtype in another file
- **WHEN** `model/state.prism` declares `public sealed interface State` and `public open class Base : State`, and `app/main.prism` imports `/model/state` and declares `class Other : State` and `class Leaf : Base()`
- **THEN** the type checker emits `E4045` at `State` in `Other`, naming the sealed type's file, and accepts `Leaf`

### Requirement: The Study Programs' Sealed Hierarchies Are Expressible
The sealed hierarchies of the study programs (`FeedUiState` of `feed.kt`, `Expr` of `calc.kt`) MUST be writable as their Kotlin text, and the `when`s over them as Kotlin writes them, differing only in what other packets bring (collections, exceptions, coroutines), and MUST run under `--check-allocations`.

#### Scenario: The calculator's evaluator
- **WHEN** a file declares `sealed interface Expr` with the nested data classes `Num(val value: Double)`, `Var(val name: String)`, `Neg(val operand: Expr)` and `Binary(val op: Char, val left: Expr, val right: Expr)`, and `fun evaluate(expr: Expr, x: Double): Double = when (expr) { is Expr.Num -> expr.value; is Expr.Var -> x; is Expr.Neg -> -evaluate(expr.operand, x); is Expr.Binary -> ... }` with `calc.kt`'s operator `when`, and a `main` evaluates `Expr.Binary('+', Expr.Num(1.0), Expr.Neg(Expr.Var("x")))` at 0.5 and prints it and the tree
- **THEN** stdout is `0.5` and `Binary(op=+, left=Num(value=1.0), right=Neg(operand=Var(name=x)))`, and the exit status is 0
