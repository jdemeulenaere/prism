# Spec Delta: classes

## ADDED Requirements

### Requirement: An Object Whose Construction Raises Is Freed Whole
An object whose construction raises before every one of its stored properties is written MUST be freed once, releasing exactly the properties already written, whatever the memory it was given held before. A property not yet written MUST read as zero to the object's drop, which then releases nothing for it, also when the object escaped during construction and is freed later.

#### Scenario: A property initializer that raises
- **WHEN** `class Child(val k: Int)`, `fun compute(d: Int): Int = 10 / d` and `class Holder(d: Int) { val c: Child = Child(d); val n: Int = compute(d); val s: String = "a" + "b"; val t: Child = Child(d) }` are declared and a `main` makes and drops `Holder(1)` a thousand times, then makes `Holder(0)`, with `--check-allocations`
- **THEN** stderr holds only `panic: division by zero` with its location, and the exit status is 101: the `Child` made before the error was freed with the object, and nothing else was released

## MODIFIED Requirements

### Requirement: Mutable Properties of Single-Owner Types Keep the Field Guard
A `mut fun` of a `List` MUST be callable on a `var` property and MUST be `E4003` on a `val` one. A `var` property of a single-owner type that is assigned or changed while a borrow of it is live MUST raise the runtime error `field accessed while borrowed`.

#### Scenario: A list property changed while it is iterated
- **WHEN** `class Model { var items: List<Int> = listOf(1, 2) }` is declared and `fun main() { val m = Model(); for (x in m.items) { m.items.add(x) } }` runs
- **THEN** stderr is `panic: field accessed while borrowed` with its location, and the exit status is 101

#### Scenario: A val list property is not changed in place
- **WHEN** `class Model(val tags: List<Int>) { var items: List<Int> = listOf() }` is declared and `fun c(m: Model) { m.tags.add(1) }` and `fun d(m: Model) { m.items.add(1) }` are checked
- **THEN** the type checker emits `E4003` in `c`, with help saying that a list is changed through a `var`, and accepts `d`
