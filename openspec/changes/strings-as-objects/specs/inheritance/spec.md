# Spec Delta: inheritance

## MODIFIED Requirements

### Requirement: Properties Are Overridden Through Their Accessors
A property MAY be `open` or `abstract` and MAY be overridden by a stored or a computed property, in the class body or as a constructor property (`override val name: Int`). A read or an assignment through any supertype MUST use the accessor of the object's class; each stored property MUST keep its own backing field, which `super.name` reads.

#### Scenario: Stored, computed and constructor overrides
- **WHEN** `interface Named { val name: Int }`, `open class Base { open val level: Int = 1 }`, `class A(override val name: Int) : Named, Base()`, `class B : Named, Base() { override val name: Int get() = 20; override val level: Int = 5; fun below(): Int = super.level }` are declared and `fun show(n: Named, b: Base): Int = n.name + b.level` and `fun main() { val b = B(); println(show(A(7), A(7))); println(show(b, b)); println(b.below()) }` run with `--check-allocations`
- **THEN** stdout is `8`, `25` and `1`, one per line, and the exit status is 0

#### Scenario: An open property of a lent type
- **WHEN** `open class Base { open val items: List<Int> = listOf(1) }` is checked, importing the list library
- **THEN** the type checker emits `E4044` at `items`, saying that an open or overriding property of a type that is not `Copy` is not supported yet and suggesting to make it final

#### Scenario: An open string property is overridden
- **WHEN** `open class Animal(val id: Int) { open val name: String = "animal"; open fun describe(): String = "$name $id" }` and `class Dog(id: Int) : Animal(id) { override val name: String = "dog " + id.toString() }` are declared and `fun main() { val a: Animal = Dog(3); println(a.name); println(a.describe()); val b = Animal(1); println(b.name + "!"); val n = a.name; println(n.length) }` runs with `--check-allocations`
- **THEN** stdout is `dog 3`, `dog 3 3`, `animal!` and `5`, one per line, and the exit status is 0: a string is one word, read through the accessor as another reference to it, so its property is not `E4044` (D10 of `strings-as-objects`)
