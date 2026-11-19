## ADDED Requirements

### Requirement: An Exit May Leave a Lambda Given to an Inline Parameter
In a lambda that is the argument of an inline parameter, a `return` without a label MUST return from the enclosing function, and a `break` or `continue` MUST act on the enclosing loop, as in Kotlin, releasing what the frames in between hold; a call whose lambdas contain no such exit MUST NOT pay for it.

#### Scenario: Found in a forEach
- **WHEN** `fun has(xs: List<Int>, target: Int): Boolean { xs.forEach { if (it == target) return true }; return false }` is called with `listOf(1, 2, 3)` and `2`
- **THEN** it returns `true` and the lambda is not called for `3`

#### Scenario: Through a finally
- **WHEN** an inline function calls its lambda inside `try { … } finally { println("closed") }` and the lambda returns from its enclosing function
- **THEN** `closed` is printed before the enclosing function returns, and no `catch` of the inline function runs

#### Scenario: Not from a kept lambda
- **WHEN** `button.onClick = { return }` is checked
- **THEN** it is an error whose help says the lambda may run after its function returned and names `return@`

### Requirement: A Reified Type Parameter Can Be Tested
In an `inline fun` with a `reified` type parameter `T`, `x is T`, `x as T` and `x as? T` MUST test against the type argument of the call, in the function's one compiled body.

#### Scenario: Filtering by type
- **WHEN** `inline fun <reified T> Iterable<Any>.only(): List<T>` keeps the elements for which `it is T`, and `listOf(1, "a", 2).only<Int>()` is printed
- **THEN** it prints `[1, 2]`

#### Scenario: From a plain type parameter
- **WHEN** `fun <T> pass(xs: List<Any>): List<T> = xs.only<T>()` is checked
- **THEN** it is an error that says `T` is not reified
