## ADDED Requirements

### Requirement: Generic Functions Over Words Are Compiled Once
A generic function whose type parameters are all word parameters, and whose signature holds no borrow of one and no `Copy` or `Clone` bound, MUST be compiled once, in its file's unit, with every value of a type parameter's type a word. A program MUST NOT compile an instance of it.

#### Scenario: A library operator
- **WHEN** a program calls `listOf(1, 2).first()` and `listOf("a").first()` and runs with `--explain-cache`
- **THEN** it prints `1` and `a`, and no line says `instantiate` for `first` or `listOf`

#### Scenario: A body edit
- **WHEN** `lib/pick.prism` exports `fun <T : Any?> pick(a: T, b: T): T = a`, `app/main.prism` calls it with two `Int`s and two `String`s, and the body is edited to `= b`
- **THEN** the next run compiles `lib/pick.prism` alone, reuses `app/main.prism`, and prints the second argument of each call

### Requirement: Callers Convert at a Type Parameter's Position
At a call of a function compiled once, an argument whose parameter type is a type parameter MUST be converted to a word and a result whose type is one MUST be converted back with its check, by the declared position alone. Other arguments MUST pass as they are.

#### Scenario: A scalar through a type parameter
- **WHEN** `val n: Int = pick(1, 2)` runs under the allocation check
- **THEN** `n` is `1` and nothing was allocated

#### Scenario: A collection is not converted
- **WHEN** `fun <T : Any?> size(xs: List<T>): Int = xs.size` is called with a `List<Int>`
- **THEN** the list is passed as it is, and the typed tree shows no coercion on the argument

### Requirement: A Type Parameter Cannot Be Tested
`x is T` and `x as? T`, with `T` a type parameter of the enclosing function, MUST be `E4039`. `x as T` MUST check nothing where it is written, and the typed code that reads the value MUST check it.

#### Scenario: A test for a type parameter
- **WHEN** `fun <T : Any?> isOne(x: Any?): Boolean = x is T` is checked
- **THEN** it is `E4039`, and its help says a type parameter is not known when the program runs

#### Scenario: A wrong cast is reported where it is read
- **WHEN** `fun <T : Any?> force(x: Any?): T = x as T` is declared and `val s: String = force(1)` runs
- **THEN** the program raises a class-cast error at the line of `val s`

### Requirement: Unit Is a Type Argument
`Unit` MUST be accepted as a type argument of a function compiled once, as a word of its own.

#### Scenario: A lambda that returns nothing
- **WHEN** `fun <R : Any?> twice(block: () -> R): R { block(); return block() }` is called with `{ println("x") }`
- **THEN** it prints `x` twice
