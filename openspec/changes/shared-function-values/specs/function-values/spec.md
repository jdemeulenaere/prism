## ADDED Requirements

### Requirement: A Function Value Is a Shared Object
A value of function type MUST be a reference to a counted object, one word: it MUST be usable after it was assigned or passed, storable in a property, a data class, a collection and an `Any`, and a parameter of function type without a modifier MUST be keepable by its function, as in Kotlin.

#### Scenario: Used after it was given away
- **WHEN** `val f = { println("hi") }; val g = f; g(); f()` runs
- **THEN** it prints `hi` twice

#### Scenario: Stored by a class
- **WHEN** `class Row(val onClick: () -> Unit)` is declared and `Row({ println("picked") }).onClick()` runs
- **THEN** it prints `picked`

#### Scenario: In a list
- **WHEN** `val actions = listOf({ 1 }, { 2 })` is declared and `actions[1]()` is printed
- **THEN** it prints `2`

### Requirement: A Lambda That Is Only Called Allocates Nothing
A lambda passed to a parameter MUST be built in its caller's frame and MUST become a heap object only when the callee keeps it. A lambda that captures nothing MUST be a static object.

#### Scenario: Called and dropped
- **WHEN** `fun twice(f: () -> Unit) { f(); f() }` is called with a lambda that captures a local `Int`, under the allocation check
- **THEN** the call allocates nothing

#### Scenario: Kept
- **WHEN** `fun keep(f: () -> Unit) { saved = f }` is called with the same lambda
- **THEN** one object is allocated, and `saved()` runs after the caller returned

### Requirement: A Captured Variable Is Shared
A `var` captured by a lambda that may be kept MUST be one variable for the lambda and its scope, as in Kotlin, for as long as either lives.

#### Scenario: A counter
- **WHEN** `fun counter(): () -> Int { var n = 0; return { n += 1; n } }` is declared, `val next = counter()` is bound, and `next()` is printed twice
- **THEN** it prints `1` and `2`

#### Scenario: Seen from both sides
- **WHEN** `var n = 0; val bump = { n += 1 }; bump(); n += 10; bump(); println(n)` runs
- **THEN** it prints `12`

### Requirement: Inline Parameters Are Called, Not Kept
In an `inline fun`, a parameter of function type that is neither `noinline` nor `crossinline` MUST only be called or passed as the argument of such a parameter of another `inline fun`; another use MUST be `E5007`. A lambda given to such a parameter MUST read and write its caller's variables in place.

#### Scenario: A written variable without a cell
- **WHEN** `var sum = 0; xs.forEach { sum += it }` runs with `forEach` an `inline fun`, under the allocation check
- **THEN** `sum` holds the total and nothing was allocated for it

#### Scenario: An inline parameter stored
- **WHEN** `inline fun later(f: () -> Unit) { saved = f }` is checked
- **THEN** it is `E5007`, and its help names `noinline`

### Requirement: Function Values Compare by Their Code and Captures
`==` on two function values MUST be true when they are one object, or come from the same lambda with equal captures. `===` on operands of function type MUST be an error whose help names `==`.

#### Scenario: The same lambda made twice
- **WHEN** `fun make(n: Int): () -> Int = { n }` is declared and `make(1) == make(1)` and `make(1) == make(2)` are printed
- **THEN** it prints `true` and `false`

### Requirement: The Composition Keeps an Unchanged Lambda As It Is
A lambda that is an argument in a composable body MUST be compared with the one kept from the last pass before anything is allocated, and the kept object MUST be the argument when their captures are equal. A parameter of function type MUST NOT prevent a composable from being skipped.

#### Scenario: A callback parameter
- **WHEN** `@Composable fun Row(onPick: () -> Unit) { Button(onClick = { onPick() }) { Text("x") } }` is composed, its parent recomposes with an unchanged `onPick`, and the button is then clicked
- **THEN** `Row` is skipped, the pass allocates nothing for the lambdas, and the click runs `onPick`

### Requirement: A Lambda Stored in the Object It Captures Is Part of It
A lambda that captures `this` and is written to a property of `this` MUST NOT keep the object alive through that property, and every other holder of the lambda MUST keep the object alive (D-024).

#### Scenario: Freed together
- **WHEN** `class Model { var n = 0; val bump: () -> Unit = { n += 1 } }` is declared and a function makes a `Model`, calls `bump` and returns, under the allocation check
- **THEN** nothing is live at exit

#### Scenario: Held from outside
- **WHEN** a function returns `Model().bump` and its caller calls the result twice
- **THEN** both calls run, and the model is freed when the caller drops the lambda

### Requirement: Function Types Over Class and Interface Type Parameters
A generic class or interface MAY declare constructor parameters, properties, and member functions whose types are function types (or nullable, nested, or receiver function types where no type parameter is under a borrow) mentioning its own type parameters. Variance (`E4049`) MUST treat function parameters (and receivers) as contravariant (`in`) positions and return types as covariant (`out`) positions. A lambda literal written directly where an erased generic function form is expected MUST compile directly in that erased form without allocating an adapter; a direct call of an adapted generic function value MUST invoke the underlying erased function value without allocating an adapter; and any other crossing between concrete and erased function forms MUST adapt through one shared adapter body per `(from_form, to_form)` pair, preserving `null` for nullable function types and checking every unbox so heap pollution or `@UnsafeVariance` raises `ClassCastException`.

#### Scenario: A generic button and mapper
- **WHEN** `class Button<T>(val item: T, val onClick: (T) -> Unit)` and `class Mapper<A, B>(val f: (A) -> B)` are used with `Int`, `Long`, `Double`, `Float`, `Boolean`, `Char`, `String`, class, interface, `enum class`, nullable `T?`, and function type arguments using direct lambdas and direct calls under `--check-allocations`
- **THEN** every call produces the expected output with zero leaks and zero adapter bodies emitted for direct lambdas and direct calls

#### Scenario: Adapted across generic and concrete forms
- **WHEN** a pre-existing typed function value flows into a generic class member (`(Int) -> Int` into `Mapper<Int, Int>`), a generic member's function value flows out into a typed binding (`val g: (Int) -> Int = m.f`), nullable `((T) -> R)?` values cross both directions, and heap pollution or `@UnsafeVariance` passes a wrong runtime value
- **THEN** valid calls adapt cleanly through one shared adapter body per calling-form pair with zero leaks, `null` stays `null` without allocating an adapter, coinciding forms emit no adapter, and mismatched runtime values raise `ClassCastException`

#### Scenario: Generic interfaces and overrides with function types
- **WHEN** generic interfaces, subclasses, property overrides, joining-class thunks, anonymous `object :` expressions, `fun interface` SAM conversions, and cross-file imports use function types over class/interface type parameters under `--check-allocations`
- **THEN** every dispatch and override executes with the expected output and zero leaks
