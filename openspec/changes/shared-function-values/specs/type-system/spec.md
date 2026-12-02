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
A member of a generic class or interface MAY have a function type over its type parameter (`class Button<T>(val onClick: (T) -> Unit)`). A lambda written where such a type is expected MUST compile directly in that word form, direct calls MUST invoke it in place without an adapter, and a function value crossing between differing calling forms MUST be wrapped in a shared adapter closure (one body per calling-form pair, preserving `null` and checking unboxes).

#### Scenario: A generic class holding a callback
- **WHEN** `class Button<T>(val item: T, val onClick: (T) -> Unit) { fun click() { onClick(item) } }` is declared and `fun main() { Button(41) { n -> println(n + 1) }.click() }` runs
- **THEN** it prints `42`

## MODIFIED Requirements

### Requirement: Function Values Convert Only Without Changing Representation
A function value MUST convert to another function type only when parameters and result are equal or convert by `&mut T` to `&T` (also inside a nullable or function type), or when crossing a generic class/interface word-form boundary (adapted per D13), and compose flags are equal; otherwise its site's mismatch code (`E4002`, `E4004`, `E4005`) MUST be reported, with help suggesting a calling closure. A named function or variant constructor MAY convert its non-function parameters and result through any step.

#### Scenario: Converting a function value through a nullable parameter
- **WHEN** `fun show(n: Int?) {}` and `fun each(f: (Int) -> Unit) { f(1) }` are declared, and a body runs `val g: (Int?) -> Unit = show; each(g)`
- **THEN** the type checker emits `E4004` at `g` in `each(g)`, with help suggesting `{ x -> g(x) }`

#### Scenario: Converting a function value to a nullable result
- **WHEN** a body runs `val k = { 2 }; val m: () -> Int? = k`
- **THEN** the type checker emits `E4002` at `k` in the second declaration

#### Scenario: Branches joining function values of different representations
- **WHEN** `fun show(n: Int?) {}` and `fun count(n: Int) {}` are declared, and a body runs `val g: (Int?) -> Unit = show; val h = if (c) g else count` for a `Bool` `c`
- **THEN** the type checker emits `E4002` at `g`, since the branches join to `(Int) -> Unit`

#### Scenario: Named functions and closure literals still convert
- **WHEN** `fun show(n: Int?) {}`, `fun each(f: (Int) -> Unit) { f(1) }` and `fun pick(f: () -> Int?): Int? = f()` are declared, and a body runs `each(show)`, `val h: (Int) -> Unit = show` and `pick { 1 }`
- **THEN** the file passes `prism check`

#### Scenario: A named function's function-typed parameter converts as a value
- **WHEN** `fun each(f: (Int) -> Unit) { f(1) }` and `fun all(g: ((Int?) -> Unit) -> Unit) {}` are declared, and a body runs `all(each)`
- **THEN** the type checker emits `E4004` at `each`, because its parameter of type `(Int) -> Unit` would have to receive a `(Int?) -> Unit`

#### Scenario: A mutable reference parameter accepts a shared one
- **WHEN** `fun read(r: &Int): Int = r` is declared, and a body runs `val f: (&Int) -> Int = read; val g: (&mut Int) -> Int = f`
- **THEN** the file passes `prism check`

#### Scenario: A function value lent to a reference parameter
- **WHEN** `fun call(f: &(() -> Int)): Int = f()` is parsed
- **THEN** the parser emits `E2001`, because function values are shared and written without `&`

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
