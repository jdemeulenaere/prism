## MODIFIED Requirements

### Requirement: Mutable State Handles Convert to Read-Only Ones
A borrow of a struct whose field is annotated `@Embedded` (standard-library, "Embedded Fields") MUST convert to a borrow of that field where the field's type is expected, and an argument of the struct's type MUST be borrowed implicitly for such a parameter: so `&MutableState<T>` converts to `&State<T>`, its embedded field, with no rule naming either type. The conversion MUST NOT apply by value, nor from the field's type back to the struct, and `MutableState<A>` MUST NOT convert to `State<B>` for another `B`.

#### Scenario: Passing a mutable handle as a read-only one
- **WHEN** `fun show(s: &State<Int>): Int = s.value` and `fun main() { val m = mutableStateOf(7); println(show(m)) }` run
- **THEN** stdout is `7`

#### Scenario: Type arguments inferred through the conversion
- **WHEN** `fun <T : Copy> get(s: &State<T>): T = s.value` and `fun main() { println(get(mutableStateOf(5))) }` run
- **THEN** stdout is `5`: the `MutableState<Int>` argument, borrowed as a temporary, solves `T` as `Int`

#### Scenario: A read-only handle does not become mutable
- **WHEN** `fun f(s: &State<Int>): &MutableState<Int> = s` is checked
- **THEN** the type checker emits `E4005`

### Requirement: Lookups on a Mutable Handle Fall Back to State
A member or extension looked up on a receiver whose struct has an `@Embedded` field, and not found for that struct, MUST be looked up for the field's type, with the receiver converted to a borrow of the field, so the members and extensions of `State<T>` apply to `MutableState<T>`.

#### Scenario: Reading through a mutable handle
- **WHEN** `fun <T> State<T>.describe(): String = "state"` and `fun main() { val m = mutableStateOf(2); println(m.value + 1); println(m.describe()) }` run
- **THEN** stdout is `3` and `state`

