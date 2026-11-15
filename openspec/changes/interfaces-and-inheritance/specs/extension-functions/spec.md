# Spec Delta: extension-functions

## ADDED Requirements

### Requirement: Inherited Members Take Precedence Over Extensions
A member access or call on a value of class or interface type MUST resolve to a visible member of the type, then of its superclasses, nearest first, then of its interfaces, then to a member of `Any`, before any receiver function value or extension is considered. Resolving a member on a type MUST walk its supertypes at most once per name.

#### Scenario: An inherited member wins
- **WHEN** `open class Base { fun size(): Int = 1 }`, `interface Tagged { fun tag(): Int = 2 }`, `class Item : Base(), Tagged`, `fun Item.size(): Int = 10` and `fun Item.tag(): Int = 20` are declared in one file and `fun main() { val i = Item(); println(i.size() + i.tag()) }` is checked
- **THEN** the type checker emits `E4010` for each extension, which a member of `Item` hides and no call can reach

### Requirement: Extensions Apply to Subtypes and Are Chosen by the Static Type
An extension declared for a class or an interface MUST be callable on a value of any subtype, the receiver being converted. Among extensions of one name, the one whose receiver type is the nearest supertype of the receiver's static type MUST be chosen, and the choice MUST NOT depend on the class of the object: an extension is never dispatched.

#### Scenario: The static type chooses
- **WHEN** `open class Shape`, `class Circle : Shape()`, `fun Shape.name(): Int = 1` and `fun Circle.name(): Int = 2` are declared and `fun main() { val c = Circle(); val s: Shape = c; println(c.name()); println(s.name()) }` runs with `--check-allocations`
- **THEN** stdout is `2` and `1`, one per line, and the exit status is 0

### Requirement: Members of Supertypes Are Implicit on This
In a member of a class, an interface or an object expression, a bare name that is no local MUST resolve to a member the type inherits as it resolves to one it declares, and before the members of an enclosing receiver.

#### Scenario: A bare inherited name
- **WHEN** `open class Base { var count: Int = 0; fun bump() { count += 1 } }` and `class Sub : Base() { fun twice(): Int { bump(); bump(); return count } }` are declared and `fun main() { println(Sub().twice()) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0
