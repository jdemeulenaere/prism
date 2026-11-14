# Spec Delta: standard-library

## MODIFIED Requirements

### Requirement: Library Annotations
The library MAY use eight annotations: `@ExplicitGroupsComposable` on a `compose fun`, `@Keeper` on a struct, `@DrivesComposition`, `@Asserts` and `@TrueForNull` on a function, `@Embedded` on a `val` field, `@TrackCaller` on a function, external or property, and `@ObservableRead` on a property lending a reference. A `@Keeper` struct MUST hold the borrows of the arguments of the call returning it; calling a `@DrivesComposition` function in composable code MUST be `E4030`.

#### Scenario: A keeper declared by its annotation
- **WHEN** a library test module `/prism/test` declares `@Keeper public struct Holder(private val n: Int)` and `@DrivesComposition public fun hold(content: () -> Unit): Holder = Holder(1)`, and a workspace file importing it and `/prism/compose/runtime` declares `fun consume(s: MutableState<Int>) {}` and `fun main() { val s = mutableStateOf(0); val h = hold { println(s.value) }; consume(s); val k = h }`
- **THEN** the borrow checker emits `E5005` at `s` in `consume(s)`, labelling the content's borrow of `s` and the later use of `h`

#### Scenario: A function that drives compositions
- **WHEN** a library test module `/prism/test` declares `@DrivesComposition public fun drive(): Unit {}`, and a workspace file importing it declares `compose fun Screen() { drive() }` and `fun later() { drive() }`
- **THEN** the type checker emits `E4030` at `drive` in `Screen`, and accepts `later`

## ADDED Requirements

### Requirement: Fact Annotations
`@Asserts` MUST be accepted on a library function whose first parameter is a `Boolean`, a nullable or a reference to a nullable, and `@TrueForNull` on one returning `Boolean` whose first parameter is a nullable or a reference to one; any other use in the library MUST be `E4029`, and either in a workspace file `E3002`. What a call of each gives is the rule of `type-system` ("Functions Annotated With Facts"). The compiler MUST NOT know any function by its name for this.

#### Scenario: Misused fact annotations in the library
- **WHEN** a library test module declares `@Asserts public fun a(n: Int): Unit {}`, `@Asserts public fun b(): Unit {}`, `@TrueForNull public fun c(s: &String?): Int = 1` and `@TrueForNull public fun d(s: String): Boolean = true`
- **THEN** the type checker emits `E4029` for each of the four, naming the rule

#### Scenario: Fact annotations outside the bundled library rejected
- **WHEN** a workspace file declares `@Asserts fun require(value: Boolean) {}`
- **THEN** `prism check` reports `E3002` at the `@`

#### Scenario: A function named require gives nothing by its name
- **WHEN** a workspace file declares `fun require(value: Boolean) {}` and `fun f(s: String?): Int { require(s != null); return s.length }`
- **THEN** the type checker emits `E4006` for `s.length`
