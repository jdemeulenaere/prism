## ADDED Requirements

### Requirement: Any Is a Built-In Type
`Any` MUST be a built-in type name in scope in every file, the type of a value of any type that has a word form, and `Any?` its nullable. A top-level function, struct, enum or `val`, or a type parameter, named `Any` MUST be rejected with `E4010`. An `Any` MUST have no fields, and no members but `clone()` and those the library's member file `kotlin/Primitives.prism` declares for it (`standard-library`).

#### Scenario: Any names a built-in type
- **WHEN** a file without imports declares `struct Slot { val value: Any, var next: Any? }` and `fun pick(a: Any, b: Any?): Any? = b ?: a.clone()`
- **THEN** the file typechecks

#### Scenario: A declaration named Any rejected
- **WHEN** a file declares `struct Any { val x: Int }`, or `fun <Any> f(x: Any) {}`
- **THEN** the type checker emits `E4010`, saying that the declaration would hide the built-in `Any`

### Requirement: Values With a Word Form Convert to Any
`Boolean`, `Char`, every number type and `Rc<T>` MUST be assignable to `Any`, and they, their nullables and `Any` to `Any?`, wherever a value is checked against an expected type. No other conversion involving `Any` is implicit: an `Any` MUST NOT be assignable to any other type, nor an `Any?` to `Any`, and generic types stay invariant (`List<Double>` is not a `List<Any>`).

#### Scenario: Scalars and shares given for Any
- **WHEN** `struct Todo { val id: Int }` and `fun show(x: Any) {}` are declared and `fun f(t: Rc<Todo>, n: Int?, s: String): Any? { val a: Any = true; val b: Any = 'c'; val c: Any = 1.5; val d: Any = 7; show(t); val e: Any? = n; val g: Any = Rc(s); return a }` is checked
- **THEN** the file typechecks: `Rc(s)` is an `Rc<String>`, given for an `Any`

#### Scenario: A word is not its type without a cast
- **WHEN** `fun f(x: Any): Double = x`, `fun g(x: Any?): Any = x` and `fun h(xs: List<Double>): List<Any> = xs` are checked
- **THEN** the type checker emits `E4005` for each of the three

#### Scenario: Branches join to Any when one of them is one
- **WHEN** `fun f(c: Boolean, x: Any): Any = if (c) x else 1.5` and `fun g(c: Boolean, x: Any?) { val y = if (c) 'a' else x }` are checked
- **THEN** both typecheck, the binding `y` has the type `Any?`, and the branches `1.5` and `'a'` are converted

### Requirement: Types Without a Word Form Do Not Convert to Any
A `String`, a struct, an enum, a `List<T>`, a `Heap<T>`, a function type, `Unit`, a reference or a type parameter MUST NOT be assignable to `Any` or `Any?`: the mismatch code of its site (`E4002`, `E4004`, `E4005`) MUST be reported, with help saying that a value of the type is not an object yet and can be shared with `Rc(...)`, or, for a reference or a type parameter, that it has no such form.

#### Scenario: A string given for Any rejected
- **WHEN** `struct P { val x: Int }` and `fun show(x: Any) {}` are declared and `fun f(s: String, p: P) { val a: Any = s; show(p) }` is checked
- **THEN** the type checker emits `E4002` at `s`, with help saying that a `String` is not an object yet and suggesting `Rc(s)`, and `E4004` at `p`, with help suggesting `Rc(p)`

#### Scenario: A type parameter given for Any rejected
- **WHEN** `fun <T> f(x: T): Any = x` is checked
- **THEN** the type checker emits `E4005`, with help saying that a `T` is not known to have a word form, and no suggestion of `Rc(...)`

### Requirement: A Share That May Hold Borrows Has No Word Form
An `Rc<T>` whose contents may carry loans (a function value, a keeper, or a nullable, a `Heap<T>` or a share of one) MUST NOT convert to `Any` or `Any?`, nor be the type of a test or cast: an `Any` holds no borrow, and its type would hide the loans from the borrow checker. The conversion MUST be rejected with the mismatch code of its site, with help saying that the share may hold borrows.

#### Scenario: A share of a function value given for Any rejected
- **WHEN** `fun f(n: &Int) { val k = Rc({ n + 1 }); val a: Any = k }` is checked
- **THEN** the type checker emits `E4002` at `k`, with help saying that an `Rc<() -> Int>` may hold borrows, which an `Any` cannot hold

### Requirement: The Rule on Borrows Holds in Adapters, and Type Arguments Hold None
The conversions that a named function's adapter makes of its parameters and result MUST follow the rule on shares that may hold borrows, like a conversion written out. A share of a type parameter (`Rc<T>`) MUST have a word form in a generic body and in each of its instances, whatever the type argument: a type argument holds no borrow (`generics`). A function value or a keeper MUST get help saying that it may hold borrows, without a suggestion to share it.

#### Scenario: A named function converting a share of a function value rejected
- **WHEN** `fun make(): Rc<() -> Int> { val n = 1; return Rc({ n + 1 }) }`, `fun number(): Double = 1.5`, `fun eat(x: Any?) {}`, `fun call(f: () -> Any): Any = f()` and `fun give(f: (Rc<() -> Int>) -> Unit) {}` are declared and `fun main() { val a = call(make); give(eat); val b = call(number) }` is checked
- **THEN** the type checker emits `E4004` at `make` and at `eat`, and accepts `call(number)`, whose adapter converts the `Double`

#### Scenario: A share of a type argument is a word in its instance
- **WHEN** `struct Todo { val title: String }`, `fun <T> hide(x: T): Any = Rc(x)`, `fun <T> holds(x: &Any): Boolean = x is Rc<T>` and `fun <T> reveal(x: Any): Rc<T>? = x as? Rc<T>` are declared and a `main` runs `val t = Rc(Todo("captured")); val a = hide({ t.title.length })`, prints `holds<() -> Int>(&a)` and `holds<Int>(&a)`, and calls the function value of `reveal<() -> Int>(a)`, with `--check-allocations`
- **THEN** it prints `true`, `false` and `8`, and exits with status 0: the closure given for `T` owns the share it captured, and the `Todo` is dropped once

#### Scenario: A function value given for Any gets no suggestion to share it
- **WHEN** `fun take(x: Any) {}` and `fun f(g: () -> Unit, x: Any) { take(g); val v = x is () -> Unit }` are checked
- **THEN** the type checker emits `E4004` at `g` and `E4039` at the tested type, each with help saying that a `() -> Unit` may hold borrows, and neither names `Rc`

### Requirement: Values Are Copied Out of References on Their Way to Any
A `Copy` value with a word form reached through references or a `Heap<T>` MUST convert to `Any` and `Any?` as it converts to its own type: it is copied out, then converted, so the word holds the value and no borrow. A word or a share reached through a reference is not `Copy`: given for an `Any`, it MUST be rejected with `E4017`, with help naming `.clone()`.

#### Scenario: A number behind a reference given for Any
- **WHEN** `fun show(x: Any?) {}` is declared and `fun f(n: &Double, h: Heap<Int>, c: &Char?, s: Rc<Double>) { val a: Any = n; val b: Any? = h; show(c); show(s) }` is checked
- **THEN** the file typechecks: each number or character is copied out and converted, and the share `s` is given as it is

#### Scenario: A borrowed word given for Any rejected
- **WHEN** `struct Todo { val id: Int }` and `fun show(x: Any) {}` are declared and `fun f(r: &Any, t: &Rc<Todo>) { show(r); show(t) }` is checked
- **THEN** the type checker emits `E4017` twice, each with help suggesting `.clone()`

### Requirement: Function Values Do Not Convert Through Any
A function value MUST NOT convert to a function type whose parameters or result differ from its own by a conversion to `Any`: the conversion would change its representation, so its site's mismatch code MUST be reported, with help suggesting a calling closure, as for every such conversion. A named function MAY be given, since its adapter converts.

#### Scenario: A function value over words where one over characters is expected
- **WHEN** `fun describe(x: Any): Boolean = true` and `fun each(f: (Char) -> Any) {}` are declared, and a body runs `each(describe)` and then `val g: (Any) -> Boolean = describe; each(g)`
- **THEN** the first call typechecks, and the type checker emits `E4004` at `g` in the second, with help suggesting `{ x -> g(x) }`

### Requirement: Type Tests Have Type Boolean
`e is T` and `e !is T` MUST have the type `Boolean`. `e` MUST be an `Any` or an `Any?`, or a shared reference to one, and is read in place, never moved. `T` MUST be `Boolean`, `Char`, a number type, an `Rc` type or `Any`, or the nullable of one, for which `null` passes. A test MUST NOT change the type of `e` afterwards.

#### Scenario: Type tests typecheck
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any, y: &Any?): Boolean = x is Double || x !is Rc<Todo> || y is Char? || y is Any` is checked
- **THEN** the file typechecks, and `x` is still usable after the tests

#### Scenario: A test does not change the operand's type
- **WHEN** `fun f(x: Any): Double = if (x is Double) x else 0.0` is checked
- **THEN** the type checker emits `E4005` at `x`: it is still an `Any`

### Requirement: Casts Convert a Word to a Type With a Word Form
`e as T` MUST have the type `T` and `e as? T` the type `T?`. When `e` is assignable to `T`, `e as T` MUST be that conversion and nothing more, and `e as? T` that conversion as a `T?`. Otherwise `e` MUST be an `Any` or an `Any?`, or a shared reference to one, and `T` a type that a type test accepts. Whether the cast succeeds is decided when the program runs (`execution`).

#### Scenario: Casts typecheck
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any, y: Any?, r: &Any): Double { val c: Char? = y as Char?; val t: Rc<Todo>? = y as? Rc<Todo>; val up: Any? = 1.5 as Any?; val b: Boolean = r as Boolean; return x as Double }` is checked
- **THEN** the file typechecks, and `1.5 as Any?` is the conversion of `1.5` to `Any?`

#### Scenario: A safe cast to a nullable type has that type
- **WHEN** `fun f(x: Any?): Double? = x as? Double?` is checked
- **THEN** the file typechecks: the cast has the type `Double?`, not a nullable of it

#### Scenario: A safe cast that cannot fail
- **WHEN** `struct Todo { val title: String }` is declared and a `main` runs `val a: Any? = 1.5 as? Any; val t = Rc(Todo("t")); val b: Any? = t.clone() as? Any; val c: Rc<Todo>? = t as? Rc<Todo>; val d: Char? = 'c' as? Char` and prints `a == 1.5`, `b != null`, `c != null` and `d ?: 'z'`, with `--check-allocations`
- **THEN** it prints `true`, `true`, `true` and `c`, and exits with status 0: each safe cast is the conversion of its operand, as a nullable

### Requirement: Tests and Casts That Cannot Be Checked Are Rejected
A type test, or a cast that is not a plain conversion, MUST be rejected with `InvalidTypeTest` (`E4039`) when its operand is neither an `Any` nor an `Any?`, or when its type has no word form or is a type parameter. The help MUST say which, and for a type without a word form that its values are not objects yet.

#### Scenario: An operand that is not a word rejected
- **WHEN** `fun f(n: Int, s: String) { val a = n is Int; val b = s as? Char; val c = n as Double }` is checked
- **THEN** the type checker emits `E4039` three times, each naming the operand's type and saying that only an `Any` or an `Any?` is tested or cast

#### Scenario: A type without a word form rejected
- **WHEN** `struct P { val x: Int }` is declared and `fun f(x: Any) { val a = x is String; val b = x as? P; val c = x as List<Any> }` and `fun <T> g(x: Any): Boolean = x is T` are checked
- **THEN** the type checker emits `E4039` four times, the first three with help saying that the type's values are not objects yet, and the fourth saying that a type parameter cannot be tested

### Requirement: Words Compare With Equality
`==` and `!=` MUST accept two operands of type `Any` or `Any?`, and an operand of one of these with one of a type that converts to it, which is converted. Ordering operators MUST NOT apply to an `Any` (`E4002`).

#### Scenario: Comparing words
- **WHEN** `fun f(x: Any, y: Any?): Boolean = x == y || x == 1.5 || 'c' != y || y == null` is checked, and then `fun g(x: Any, y: Any): Boolean = x < y`
- **THEN** the first typechecks, `1.5` and `'c'` being converted to words, and the second is rejected with `E4002`
