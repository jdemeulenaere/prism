# exceptions Specification

## Purpose
Kotlin's exception surface over Prism's unwinding runtime (D-018, D-030): `throw`, `try`/`catch`/`finally`, `/prism/core/exceptions` (`Throwable` and Kotlin's 16 standard subclasses), lazy materialization of compact runtime error records, `/prism/core/preconditions` (`require`, `requireNotNull`, `check`, `checkNotNull`, `error`, `TODO`, `Closeable`, `use`), fatal error boundaries, and Compose's rejection of composable calls inside `try`.

## Requirements

### Requirement: Throw Is an Expression of Type Nothing
`throw e` MUST be an expression of type `Nothing` whose operand is an object of a class under `Throwable`, and MUST end the enclosing code as a raised error does.

#### Scenario: Thrown and reported
- **WHEN** `fun main() { throw IllegalStateException("boom") }` runs
- **THEN** stderr's first line is `IllegalStateException: boom`, its second names the line of the `throw`'s constructor call, and the exit status is 101

#### Scenario: In an Elvis
- **WHEN** `val name: String = input ?: throw IllegalArgumentException("no name")` is checked with `input` a `String?`
- **THEN** it is accepted, and `name` is a `String`

### Requirement: Try Catches by Class and Is an Expression
A `try` MUST run its block; when the block raises, the first `catch` whose class the error is or is under MUST run with the error bound, and an error no clause matches MUST go on unwinding. A `try` MUST be an expression of the type its block and its clauses join.

#### Scenario: Caught by a parent class
- **WHEN** `val n = try { parse(text) } catch (e: IllegalArgumentException) { -1 }` runs and `parse` throws a `NumberFormatException`
- **THEN** `n` is `-1`

#### Scenario: Not matched
- **WHEN** the same `parse` throws an `IllegalStateException`
- **THEN** the error leaves the `try` unchanged

#### Scenario: A return inside the block
- **WHEN** `fun first(xs: List<Int>): Int { for (x in xs) { try { if (x > 1) return x } catch (e: Exception) { } } return 0 }` is called with `listOf(1, 2, 3)`
- **THEN** it returns `2`

### Requirement: Finally Runs However the Try Ended
A `finally` block MUST run after its `try` and clauses end normally, by a `return`, `break` or `continue`, or by a raise, before that exit or raise is performed; a `return` or a throw in the `finally` block MUST replace it.

#### Scenario: After a return
- **WHEN** `fun f(): Int { try { return 1 } finally { println("done") } }` is called
- **THEN** it prints `done` and returns `1`

#### Scenario: After a raise
- **WHEN** `try { xs[9] } finally { println("done") }` runs with a list of three elements
- **THEN** it prints `done`, and the index error goes on unwinding

### Requirement: Run-Time Errors Are Kotlin's Exceptions
An error the runtime raises MUST be caught by a `catch` of the class Kotlin gives it or of an ancestor, MUST read as an object of that class with Kotlin's message when bound, and MUST NOT make the program construct an object or link the exception classes when nothing binds it.

#### Scenario: An index error caught
- **WHEN** `try { listOf(1)[5] } catch (e: IndexOutOfBoundsException) { println(e.message) }` runs
- **THEN** it prints `Index 5 out of bounds for length 1`

#### Scenario: A division by zero
- **WHEN** `try { 1 / zero } catch (e: ArithmeticException) { println(e) }` runs with `zero` an `Int` holding 0
- **THEN** it prints `ArithmeticException: / by zero`

### Requirement: Some Failures Stay Fatal
Running out of stack and passing the memory ceiling MUST end the program and MUST NOT be seen by any `catch`.

#### Scenario: Unbounded recursion inside a try
- **WHEN** `try { forever() } catch (e: Throwable) { println("caught") }` runs with `forever` calling itself
- **THEN** the program ends with the stack error's report and does not print `caught`

### Requirement: A Composable Call Inside a Try Is Rejected
A call of a composable function inside the block of a `try` MUST be an error whose help says to catch in a function that is not composable.

#### Scenario: Compose's rule
- **WHEN** `@Composable fun Screen() { try { Text("x") } catch (e: Exception) { } }` is checked
- **THEN** it is an error at the call of `Text`
