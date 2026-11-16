## ADDED Requirements

### Requirement: A Lambda Prefers a Function Type to a fun interface
When the candidates of a call that remain after the choice by types and by a lambda's result differ only in that one gives a lambda argument a function type and another a `fun interface` whose function has the same parameter types, the call MUST choose the function type, as Kotlin does. Before that, for the most specific candidate, a `fun interface` parameter MUST take a lambda as its function's type does, so that another argument decides first.

#### Scenario: A function type and a fun interface
- **WHEN** `fun interface F { fun f(x: Int): Int }`, `fun g(f: F): String = "F"` and `fun g(f: (Int) -> Int): String = "fn"` are declared and `fun main() { println(g { it }); println(g(F { it })) }` runs with `--check-allocations`
- **THEN** stdout is `fn` and `F`, one per line, and the exit status is 0

#### Scenario: Another argument decides before the lambda
- **WHEN** `fun interface F { fun f(x: Int): Int }`, `fun interface G<T> { fun g(x: T): T }`, `fun pick(f: F, n: Int): String = "F"`, `fun pick(f: (Int) -> Int, n: Long): String = "fn"`, `fun take(f: G<Int>, n: Int): String = "G"` and `fun take(f: (Int) -> Int, n: Long): String = "fn"` are declared and `fun main() { println(pick({ it }, 1)); println(pick({ it }, 2L)); println(take({ it }, 1)); println(take({ x: Int -> x }, 2L)) }` runs with `--check-allocations`
- **THEN** stdout is `F`, `fn`, `G` and `fn`, one per line, and the exit status is 0, as Kotlin 2.1.10 prints: the literal `1` makes the `fun interface` candidate the more specific

## MODIFIED Requirements

### Requirement: A Narrowed Path Has the Type It Was Tested For
A read of a path with type facts MUST have the one known type that is a subtype of its declared type and of every other type known of it; when no known type is a subtype of the others, the type tested last. A narrowed read to a class or interface type MUST be the same object, with no test of its own; one to a scalar type MUST be the value the word holds. A member that the narrowed type does not have MUST be looked up in the other types known of the path, the last tested first, then in its declared type, and accessed on the path read as the type that has it, as Kotlin's intersection types do.

#### Scenario: Narrowing a word to an object and to a number
- **WHEN** `interface Named { fun id(): Int }` and `class Todo(val n: Int) : Named { override fun id(): Int = n }` are declared and `fun show(x: Any?): Int = if (x is Todo) x.n else if (x is Named) x.id() else if (x is Int) x + 1 else if (x is Double) x.toInt() else 0` and `fun main() { println(show(Todo(4))); println(show(41)); println(show(2.5)); println(show(null)) }` run with `--check-allocations`
- **THEN** stdout is `4`, `42`, `2` and `0`, one per line, and the exit status is 0

#### Scenario: Two unrelated facts
- **WHEN** `interface Named { fun id(): Int }`, `open class Shape { fun area(): Int = 1 }`, `class Square : Shape(), Named { override fun id(): Int = 5 }` and `fun f(x: Any): Int = if (x is Shape && x is Named) x.id() + x.area() else 0` and `fun main() { println(f(Square())) }` run with `--check-allocations`
- **THEN** stdout is `6`, and the exit status is 0: `area` is found in `Shape`, the other type known of `x`

#### Scenario: A member of the declared type after a test
- **WHEN** `interface Named { fun name(): String }`, `open class Shape { fun area(): Int = 1 }`, `class Sq : Shape(), Named { override fun name(): String = "sq" }` and `fun h(x: Shape): Int = if (x is Named) x.area() + x.name().length else 0` are declared and `fun main() { println(h(Sq())) }` runs with `--check-allocations`
- **THEN** stdout is `3`, and the exit status is 0

#### Scenario: A property of the declared type written after a test
- **WHEN** `interface Named { fun id(): Int }`, `class Child(val k: Int)`, `open class Shape { var count: Int = 4; var child: Child = Child(0) }`, `class Sq : Shape(), Named { override fun id(): Int = 5 }` and `fun f(x: Shape): Int { if (x is Named) { x.count += 1; x.child = Child(x.child.k + x.count); return x.count + x.child.k + x.id() }; return 0 }` are declared and `fun main() { println(f(Sq())); println(f(Shape())) }` runs with `--check-allocations`
- **THEN** stdout is `15` and `0`, one per line, and the exit status is 0: a property of the declared type is written through the narrowed path as it is read
