# Spec Delta: classes

## RENAMED Requirements

- FROM: `### Requirement: Equality of Class Values Is Identity`
- TO: `### Requirement: Equality of Class Values Calls equals`

## MODIFIED Requirements

### Requirement: Equality of Class Values Calls equals
`==` and `!=` on two values of class types related by subtyping, or of their nullables, MUST give what `equals` of the left object gives for the right one, `null` being equal only to `null`; unless a class overrides it, that is identity. `===` and `!==` MUST compare the references whatever `equals` says, and MUST be accepted on class and interface values and on values of type `Any`; on any other operands they MUST be rejected with `E4002`, with help naming `==`.

#### Scenario: Equal contents are not the same object
- **WHEN** `class Point(val x: Int)` is declared and `fun main() { val a = Point(1); val b = Point(1); val c = a; val n: Point? = null; println(a == b); println(a == c); println(a === c); println(a !== b); println(n == null); println(n == a) }` runs with `--check-allocations`
- **THEN** stdout is `false`, `true`, `true`, `true`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: Identity on numbers rejected
- **WHEN** `fun f(a: Int, b: Int): Boolean = a === b` is checked
- **THEN** the type checker emits `E4002`, with help suggesting `a == b`

#### Scenario: An override decides equality and leaves identity alone
- **WHEN** `open class Money(val cents: Int) { override fun equals(other: Any?): Boolean = other is Money && other.cents == cents; override fun hashCode(): Int = cents }` and `class Price(cents: Int) : Money(cents)` are declared and `fun main() { val a: Money = Price(5); val b = Money(5); val n: Money? = null; println(a == b); println(a != b); println(a === b); println(n == a); println(a == n) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `false`, `false` and `false`, one per line, and the exit status is 0

#### Scenario: Unrelated classes are not compared
- **WHEN** `class A` and `class B` are declared and `fun f(a: A, b: B): Boolean = a == b` is checked
- **THEN** the type checker emits `E4002`, since neither class is a supertype of the other

### Requirement: Property and Member Declarations Are Checked
The type checker MUST reject with `E4044`, at the declaration: an initializer on a property without a backing field; a setter on a `val`; and a setter more visible than its property. Two members of one name MUST be `E4010`, unless overloading tells them apart. A member function named `toString`, `hashCode` or `equals` with the parameters of that member of `Any` is an override like any other (`inheritance`, "Overriding Is Marked").

#### Scenario: An initializer without a backing field
- **WHEN** a class `A` declaring `val size: Int = 0` followed on the next line by `get() = 1`, and `class B { val size: Int get() = 1 }`, are checked
- **THEN** the type checker accepts `B` and emits `E4044` for `size` in `A`, saying that the initializer is not allowed because the property has no backing field

#### Scenario: A member that hides a member of Any
- **WHEN** `class Todo(val id: Int) { fun toString(): String = "todo" }` and `class Done(val id: Int) { override fun toString(): String = "done" }` are checked
- **THEN** the type checker emits `E4046` at `toString` in `Todo`, saying that it hides a member of `Any`, with help suggesting `override fun toString`, and accepts `Done`

#### Scenario: Two properties of one name
- **WHEN** `class Todo(val id: Int) { val id: Int = 2 }` is checked
- **THEN** the type checker emits `E4010` for the second `id`

### Requirement: A Class Value Is an Any
A value of class type MUST be assignable to `Any`, and its nullable to `Any?`, without allocating and as the same reference. `is`, `!is`, `as` and `as?` MUST accept a class type as their target and test whether the operand is an object of that class or of a subclass of it.

#### Scenario: Through Any and back
- **WHEN** `class Todo(val id: Int)` and `class Other` are declared and `fun main() { val t = Todo(3); val a: Any = t; println(a is Todo); println(a is Other); println((a as Todo).id); println((a as? Other) == null); println(a == t); println((a as Todo) === t) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `3`, `true`, `true` and `true`, one per line, and the exit status is 0

#### Scenario: A failed cast to a class
- **WHEN** `class Todo(val id: Int)` and `class Other` are declared and `fun main() { val a: Any = Other(); println((a as Todo).id) }` runs
- **THEN** stderr is `panic: class cast: main::Other cannot be cast to main::Todo` with its location, and the exit status is 101

#### Scenario: An object of a subclass passes
- **WHEN** `open class Shape`, `class Circle(val r: Int) : Shape()` and `class Square : Shape()` are declared and `fun main() { val a: Any = Circle(2); println(a is Shape); println(a is Circle); println(a is Square); println((a as Shape) === a) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false` and `true`, one per line, and the exit status is 0
