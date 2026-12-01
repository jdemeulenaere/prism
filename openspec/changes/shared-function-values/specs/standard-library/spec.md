# Spec Delta: standard-library

## MODIFIED Requirements

### Requirement: Library Annotations
The library MAY use nine annotations: `@ExplicitGroupsComposable` on a `compose fun`, `@Keeper` on a struct, `@DrivesComposition`, `@Asserts` and `@TrueForNull` on a function, `@Embedded` on a `val` field, `@TrackCaller` on a function, external or property, a member function or a member property of a class or an interface included, `@ObservableRead` on a property lending a reference, and `@IterationList` on one member function of a final class. An `@IterationList` member MUST be final, have a body, no parameters and no type parameters, not be composable, and have a written return type that is an `ArrayList`; any other use, a second one in a class, or one on anything but a member of a final class MUST be `E4029`. A `for` loop over an object of the class, through the class or any interface it implements, MUST call that member once, when the loop starts, and walk the `ArrayList` it gives in place of the class's iterator (compose, "A Loop Over a State List Walks Its List"). A `@Keeper` struct MUST hold the borrows of the arguments of the call returning it; calling a `@DrivesComposition` function in composable code MUST be `E4030`. A member that tracks its caller MUST receive its call's location through every call of it, a call through a class or an interface table included: `@TrackCaller` on a member marks the function, or the getter and the setter of a property, that the declaration introduces (the first declaration of it in its hierarchy), and every override of a marked member tracks its caller, whatever it writes, its default accessors included; a mark on an override of a member that does not track its caller changes nothing.

#### Scenario: A keeper declared by its annotation
- **WHEN** a library test module `/prism/test` declares `@Keeper public struct Holder(private val n: Int)` and `public fun <T> hold(target: &T): Holder = Holder(1)`, and a workspace file importing it declares `struct Counter(val n: Int, val name: String)`, `fun consume(s: Counter) {}` and `fun main() { val s = Counter(0, "c"); val h = hold(s); consume(s); val k = h }`
- **THEN** the borrow checker emits `E5005` at `s` in `consume(s)`, labelling the borrow of `s` and the later use of `h`

#### Scenario: A function that drives compositions
- **WHEN** a library test module `/prism/test` declares `@DrivesComposition public fun drive(): Unit {}`, and a workspace file importing it declares `compose fun Screen() { drive() }` and `fun later() { drive() }`
- **THEN** the type checker emits `E4030` at `drive` in `Screen`, and accepts `later`

#### Scenario: Iteration list misused in the library
- **WHEN** a library test module declares `@IterationList` on a top-level function, on a member of an open class, on a member with a parameter, on a member returning a `List<Int>`, on a member of an interface, or on two members of one class
- **THEN** the type checker emits `E4029` for each, naming the rule
