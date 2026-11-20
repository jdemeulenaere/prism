# Spec Delta: type-system

## ADDED Requirements

### Requirement: Function Types Have a Word Form
A function type MUST have a word form: it MUST be assignable to `Any` and `Any?` by a share, and be a type argument of a class, an interface, a collection and a state (`List<() -> Unit>`, `MutableState<(() -> Unit)?>`). `E4048` and the `Any` mismatch codes MUST NOT name a function type.

#### Scenario: A list of functions
- **WHEN** `fun main() { val actions = listOf({ 1 }, { 2 }); println(actions[1]()) }` runs with `--check-allocations`
- **THEN** it prints `2`, reports no live allocation and exits with status 0

#### Scenario: A function as a state's value
- **WHEN** `fun main() { val s = mutableStateOf<(() -> Int)?>(null); s.value = { 3 }; println(s.value?.invoke()) }` is checked
- **THEN** the file typechecks

### Requirement: Identity of Function Values Is Rejected
`===` and `!==` with an operand whose static type is a function type MUST be rejected with `E4002` (`IdentityOfValue`), with help naming `==`, as for a `String`: whether two evaluations of one lambda are one object is not specified. Through `Any` the operators MUST compare words.

#### Scenario: Identity on two lambdas rejected
- **WHEN** `fun f(a: () -> Unit, b: () -> Unit): Boolean = a === b` is checked
- **THEN** the type checker emits `E4002` at `===`, with help writing `a == b`

### Requirement: A Function Type Over a Class's Type Parameter Is Called in Its Word Form
A member of a generic class MAY have a function type over the class's type parameter (`class Button<T>(val onClick: (T) -> Unit)`). A lambda written where such a type is expected MUST be compiled to take words; a function value of a typed form given there MUST be wrapped in an adapter, so that one compiled body of the class calls either.

#### Scenario: A generic class holding a callback
- **WHEN** `class Button<T>(val item: T, val onClick: (T) -> Unit) { fun click() { onClick(item) } }` is declared and `fun main() { Button(41) { n -> println(n + 1) }.click() }` runs
- **THEN** it prints `42`

## MODIFIED Requirements

### Requirement: Types Without a Word Form Do Not Convert to Any
A struct, an enum, a `List<T>`, a `Heap<T>`, `Unit`, a reference or a type parameter that is not a word MUST NOT be assignable to `Any` or `Any?`: the mismatch code of its site (`E4002`, `E4004`, `E4005`) MUST be reported, with help saying that a value of the type is not an object yet and can be shared with `Rc(...)`, or, for a reference or a type parameter, that it has no such form. A function type has a word form.

#### Scenario: A string given for Any rejected
- **WHEN** `struct P { val x: Int }` and `fun show(x: Any) {}` are declared and `fun f(s: String, p: P) { val a: Any = s; show(p) }` is checked
- **THEN** the type checker accepts `val a: Any = s`, a string being an object, and emits `E4004` at `p`, with help saying that a `P` is not an object yet and suggesting `Rc(p)`

#### Scenario: A type parameter given for Any rejected
- **WHEN** `fun <T> f(x: T): Any = x` is checked
- **THEN** the type checker emits `E4005`, with help saying that a `T` is not known to have a word form, and no suggestion of `Rc(...)`

#### Scenario: A class's type parameter given for Any
- **WHEN** `class Box<T>(val value: T) { fun word(): Any? = value }` and `fun <T : Any?> g(x: T): Any? = x` are checked
- **THEN** the file typechecks: both type parameters are words

#### Scenario: A function given for Any
- **WHEN** `fun f(g: () -> Unit): Any = g` is checked
- **THEN** the file typechecks: the conversion takes a share of `g`

## REMOVED Requirements

### Requirement: Escaping Parameters Are Part of Function Types
**Reason**: `escaping` leaves the language (D-025); a function type says nothing about keeping. `inline` marks a declaration, not a type.
**Migration**: Remove `escaping` from function types.

### Requirement: Composable Callbacks Are Function References
**Reason**: The function reference type `&F` leaves the language: a callback parameter is a function value, shared like any object.
**Migration**: Write `onClick: () -> Unit` for `onClick: &() -> Unit`.
