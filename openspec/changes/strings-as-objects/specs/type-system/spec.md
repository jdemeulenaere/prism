# Spec Delta: type-system

## ADDED Requirements

### Requirement: String Concatenation Accepts Any Text Form
`a + b` with a `String` left operand MUST accept a right operand of any type that has a text form as a template part does ("Built-In Text Forms of Template Parts", "Other Template Parts Call toString"), and MUST have type `String`: the text of `a` followed by the text form of `b`. A right operand without a text form MUST be `E4026`, with a template part's help. A `String` right operand of a left operand of another type MUST stay `E4002`.

#### Scenario: A string plus a number, a character and a value with toString
- **WHEN** `struct P { val x: Int }` and `fun P.toString(): String = "P($x)"` are declared and `fun main() { val p = P(2); println("n = " + 3 + '!' + 1.5 + true + p) }` runs with `--check-allocations`
- **THEN** it prints `n = 3!1.5trueP(2)`, and the exit status is 0

#### Scenario: Operands that do not concatenate
- **WHEN** `fun f(n: Int?): String = "a" + n` and `fun g(): String = 1 + "a"` are checked
- **THEN** the type checker emits `E4026` for `n` in `f`, with the help of a template part, and `E4002` in `g`

## MODIFIED Requirements

### Requirement: Values With a Word Form Convert to Any
`Boolean`, `Char`, every number type, `String` and `Rc<T>` MUST be assignable to `Any`, and they, their nullables and `Any` to `Any?`, wherever a value is checked against an expected type. No other conversion involving `Any` is implicit: an `Any` MUST NOT be assignable to any other type, nor an `Any?` to `Any`, and generic types stay invariant (`List<Double>` is not a `List<Any>`).

#### Scenario: Scalars and shares given for Any
- **WHEN** `struct Todo { val id: Int }` and `fun show(x: Any) {}` are declared and `fun f(t: Rc<Todo>, n: Int?, s: String): Any? { val a: Any = true; val b: Any = 'c'; val c: Any = 1.5; val d: Any = 7; show(t); val e: Any? = n; val g: Any = Rc(s); return a }` is checked
- **THEN** the file typechecks: `Rc(s)` is an `Rc<String>`, given for an `Any`

#### Scenario: A word is not its type without a cast
- **WHEN** `fun f(x: Any): Double = x`, `fun g(x: Any?): Any = x` and `fun h(xs: List<Double>): List<Any> = xs` are checked
- **THEN** the type checker emits `E4005` for each of the three

#### Scenario: Branches join to Any when one of them is one
- **WHEN** `fun f(c: Boolean, x: Any): Any = if (c) x else 1.5` and `fun g(c: Boolean, x: Any?) { val y = if (c) 'a' else x }` are checked
- **THEN** both typecheck, the binding `y` has the type `Any?`, and the branches `1.5` and `'a'` are converted

#### Scenario: A string given for Any
- **WHEN** `fun show(x: Any): String = x.toString()` is declared and `fun main() { val s = 12.toString(); val a: Any = s; val b: Any? = "lit"; println(show(s) + a.toString() + s); println(a == b) }` runs with `--check-allocations`
- **THEN** it prints `121212` and `false`, and the exit status is 0: `s` is shared into each word and stays usable

### Requirement: Types Without a Word Form Do Not Convert to Any
A struct, an enum, a `List<T>`, a `Heap<T>`, a function type, `Unit`, a reference or a type parameter MUST NOT be assignable to `Any` or `Any?`: the mismatch code of its site (`E4002`, `E4004`, `E4005`) MUST be reported, with help saying that a value of the type is not an object yet and can be shared with `Rc(...)`, or, for a reference or a type parameter, that it has no such form.

#### Scenario: A string given for Any rejected
- **WHEN** `struct P { val x: Int }` and `fun show(x: Any) {}` are declared and `fun f(s: String, p: P) { val a: Any = s; show(p) }` is checked
- **THEN** the type checker accepts `val a: Any = s`, a string being an object, and emits `E4004` at `p`, with help saying that a `P` is not an object yet and suggesting `Rc(p)`

#### Scenario: A type parameter given for Any rejected
- **WHEN** `fun <T> f(x: T): Any = x` is checked
- **THEN** the type checker emits `E4005`, with help saying that a `T` is not known to have a word form, and no suggestion of `Rc(...)`

### Requirement: Type Tests Have Type Boolean
`e is T` and `e !is T` MUST have the type `Boolean`. `e` MUST be an `Any` or an `Any?`, or a shared reference to one, and is read in place, never moved. `T` MUST be `Boolean`, `Char`, a number type, `String`, an `Rc` type or `Any`, or the nullable of one, for which `null` passes. A test MUST NOT change the type of `e` afterwards.

#### Scenario: Type tests typecheck
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any, y: &Any?): Boolean = x is Double || x !is Rc<Todo> || y is Char? || y is Any` is checked
- **THEN** the file typechecks, and `x` is still usable after the tests

#### Scenario: A test does not change the operand's type
- **WHEN** `fun f(x: Any): Double = if (x is Double) x else 0.0` is checked
- **THEN** the type checker emits `E4005` at `x`: it is still an `Any`

#### Scenario: Testing and casting a string
- **WHEN** `fun text(x: &Any): String = if (x is String) x as String else "other"` is declared and `fun main() { val a: Any = "abc"; val n: Any = 7; println(text(a).length); println(text(n)); println((n as? String) == null); println(a as String) }` runs with `--check-allocations`
- **THEN** it prints `3`, `other`, `true` and `abc`, and the exit status is 0

### Requirement: Compound Assignment Typing
`t op= v` MUST typecheck as `t = t op v` with `t` written once. The target MUST be writable under the rules for `=` (`E4003` otherwise). The operator MUST apply to the target's type and the value's type: built in for two numbers whose operator's result has the target's type, and for a `String` with any text form for `+=` only, else through an operator function (`operators`). Otherwise the type checker MUST report `E4002`, with help naming the operand types the operator accepts.

#### Scenario: Compound assignment of numbers and strings
- **WHEN** a body runs `var n = 1; n += 2; n -= 1; n *= 3; n /= 2; n %= 2`, `var d = 1.5; d += 0.5; d %= 1.0` and `var s = "a"; s += "b"`
- **THEN** the body typechecks successfully

#### Scenario: Compound assignment through fields and references
- **WHEN** `struct Counter { var count: Int }` and `mut fun Counter.bump() { count += 1; this.count *= 2 }` are declared, and `fun f(r: &mut Int, c: &mut Counter, k: &Int) { *r += k; c.count -= 1 }` is checked
- **THEN** the file typechecks successfully, and the value `k` is read through its reference

#### Scenario: Compound assignment to an immutable target rejected
- **WHEN** `struct P { val x: Int; var y: Int }` is declared and a body of `fun f(r: &Int, q: P)` runs `val n = 1; n += 1`, `var p = P(1, 2); p.x += 1`, `q.y += 1` or `*r += 1`
- **THEN** the type checker emits `E4003` for each but `q.y += 1`, as it does for `=`: `y` is a `var` field, writable through any path, the `val` parameter `q` included (references, "Var Fields Are Writable Through Any Path")

#### Scenario: Compound operator not applicable rejected
- **WHEN** a body of `fun f(a: Int?)` runs `var n = 1; n += "a"`, `var s = "a"; s -= "b"`, `var m = a; m += 1`, `var x = 1; x += 1.0` or `var b = true; b += true`
- **THEN** the type checker emits `E4002` for each, with help saying which operand types the operator accepts; `var m: Int? = 1; m += 1` typechecks, `m` being narrowed by its initializer ("Facts About Var Locals")

#### Scenario: Compound assignment does not consume its value
- **WHEN** `fun take(s: String) {}` is declared and `fun f(t: String) { var s = "a"; s += t; take(t) }` is checked
- **THEN** the file passes `prism check`, because `+=` reads `t` in place

#### Scenario: Compound assignment across number types
- **WHEN** a body runs `var l = 0L; l += 1; var d = 0.5; d *= 2; var x = 1f; x -= l`, and another runs `var b: Byte = 1; b += 1` or `var i = 0; i += 1L`
- **THEN** the first typechecks, and the type checker emits `E4002` for `b += 1`, whose sum is an `Int`, and for `i += 1L`, whose sum is a `Long`

#### Scenario: A string takes any text form
- **WHEN** `fun main() { var s = "n="; s += 1; s += 'c'; s += 2.5; println(s) }` runs with `--check-allocations`
- **THEN** it prints `n=1c2.5`, and the exit status is 0
