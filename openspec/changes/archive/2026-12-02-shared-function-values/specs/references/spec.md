# Spec Delta: references

## ADDED Requirements

### Requirement: A Lambda Borrows Only as the Argument of an Inline Parameter
A lambda written as the argument of an inline parameter (`function-values`, "Inline Parameters Are Called, Not Kept") MUST borrow each path it captures, mutably when it writes it, for the call. Every other lambda MUST own what it captures: a copy of a `Copy` value, a share of an object, a cell for a written `var`. The kind MUST follow from the callee's declared modifiers alone, never from a body.

#### Scenario: A lambda of an inline function writes its caller's variable
- **WHEN** `inline fun twice(f: () -> Unit) { f(); f() }` is declared and `fun main() { var n = 0; twice { n += 1 }; println(n) }` runs with `--check-allocations`
- **THEN** it prints `2`, allocates nothing for `n` or the lambda, and exits with status 0

#### Scenario: A lambda bound to a local owns its captures
- **WHEN** `fun main() { var n = 0; val bump = { n += 1 }; bump(); n += 10; bump(); println(n) }` runs
- **THEN** it prints `12`: `n` is one variable for the lambda and its scope

### Requirement: An Owning Lambda Captures No Borrow
A lambda that owns its captures MUST NOT capture a reference `&T` or `&mut T`, nor a place a reference lends: it MUST be `E4037`, with help naming `class`, since such a lambda may be kept past the borrow.

#### Scenario: A kept lambda capturing a reference rejected
- **WHEN** `struct Counter { var n: Int }` is declared and `fun f(c: &mut Counter): () -> Unit = { c.n += 1 }` is checked
- **THEN** the type checker emits `E4037` at `c`, with help naming a class

## MODIFIED Requirements

### Requirement: Closures Capture by Inferred Borrow
A borrowing closure (written directly as the argument of an inline parameter; see "A Lambda Borrows Only as the Argument of an Inline Parameter") MUST borrow each path it captures: mutably when its body assigns, writes through or mutably borrows it or a part of it, or holds a closure capturing it mutably, and shared otherwise. The borrows MUST last for the call, and conflicting uses of an overlapping place meanwhile MUST be rejected as for any borrow.

#### Scenario: Closures capture by inferred borrow
- **WHEN** `struct User { var name: String }`, `fun greet(s: &String): Int = 1`, `inline fun run(f: () -> Int): Int = f()`, and `inline fun with(f: () -> Int, x: Int): Int = f() + x` are declared and a body declares `var u = User("a")`
- **THEN** `with({ u.name = "z"; 1 }, greet(u.name))` emits `E5003`, `with({ greet(u.name) }, greet(u.name))` passes, `with({ greet(u.name) }, if (true) { u.name = "b"; 0 } else 0)` emits `E5004`, and `run { u.name = "z"; 1 }; u.name = "b"` passes

#### Scenario: Moving a captured variable while the closure is live
- **WHEN** `struct Box { val n: Int }`, `fun take(b: Box) {}`, `fun peek(b: &Box): Int = b.n`, and `inline fun with(f: () -> Int, u: Unit): Int = f()` are declared and `fun f(b: Box) { with({ peek(b) }, take(b)) }` is checked
- **THEN** the borrow checker emits `E5005` at `b` in `take(b)`

#### Scenario: A nested closure makes the capture mutable
- **WHEN** `inline fun run(f: () -> Int): Int = f()`, `inline fun with(f: () -> Int, u: Unit): Int = f()`, and `fun print(n: &Int) {}` are declared and a body runs `var x = 1; with({ run { x = 2; 1 } }, print(x))`
- **THEN** the borrow checker emits `E5003` at `x` in `print(x)`, because the outer borrowing closure borrows `x` mutably for the inner one

#### Scenario: A closure borrowing a field leaves the others free
- **WHEN** `struct User { var name: String }`, `struct Order { var user: User, var email: String }`, `fun greet(s: &String): Int = 1`, `fun show(u: &User): Int = 1`, `inline fun pair(a: () -> Int, b: () -> Int): Int = a() + b()`, and `inline fun with(f: () -> Int, x: Int): Int = f() + x` are declared and a body declares `var o = Order(User("a"), "b")`
- **THEN** `pair({ o.email = "z"; 1 }, { greet(o.user.name); o.user.name = "c"; 1 })` passes, `with({ o.email = "z"; 1 }, greet(o.email))` emits `E5003`, and `with({ o.user.name = "z"; 1 }, show(o.user))` emits `E5003`

#### Scenario: A closure writing through a mutable reference leaves the other fields free
- **WHEN** `struct P { var x: Int, var y: Int }` and `inline fun pair(a: () -> Int, b: () -> Int): Int = a() + b()` are declared and `fun f(r: &mut P): Int = pair({ r.x += 1; r.x }, { r.y = 5; r.y })` is checked
- **THEN** the file passes `prism check`, because the first borrowing closure borrows `r.x` mutably while the second writes `r.y`

### Requirement: Capture Modes Are Decided From the Source
The type checker MUST decide whether a lambda borrows or owns its captures from where the lambda is written: the argument of an inline parameter borrows, every other lambda owns. The decision MUST cost one lookup of the callee's declared modifiers per lambda, and MUST NOT follow the lambda's value through bindings. The typed tree MUST record each capture's mode.

#### Scenario: A variable that may escape owns every closure stored in it
- **WHEN** `inline fun run(f: () -> Int): Int = f()` is declared and `fun f(a: Int): Int { val g = { a + 1 }; return run(g) }` is checked and `prism dump-typed-tree` runs
- **THEN** `g`'s lambda records a copy of `a` although `g` is only passed to an inline parameter: a lambda bound to a variable owns its captures wherever the variable goes

### Requirement: A Function Value Called in a Guarded Field Holds an Access
A `var` field of function type is a shared counted object (as for `String` and words), so it is not guarded; calling a function value read from a field, cell, element, or top-level binding MUST hold a share of the function value for the call so replacing the place while the closure runs leaves the running closure alive until the call returns.

#### Scenario: Replacing a closure while it runs
- **WHEN** `struct H { var f: () -> Unit }` and `val G: H = H({ println("a") })` are declared and `fun main() { val s = "x" + "y"; G.f = { G.f = { println("b") }; println(s) }; G.f() }` runs with `--check-allocations`
- **THEN** it prints `xy`, exits with status 0, and frees the replaced closure and `s` cleanly after the call returns

### Requirement: Compositions Hold the Borrows of Their Content
A closure given to a by-value function parameter of a `@DrivesComposition` function MUST be an owning closure like any other: it owns every capture (sharing objects, copying `Copy` values, moving single-owner values, and rejecting references with `E4037`), so the returned `Composition` holds no borrows of the caller's frame and MAY be stored in structs, classes, or returned freely.

#### Scenario: A composition keeps its state borrowed
- **WHEN** `compose fun Screen(s: MutableState<Int>) { println(s.value) }` and `fun consume(s: MutableState<Int>) { s.value += 1 }` are declared and `fun main() { val s = mutableStateOf(0); val c = composition { Screen(s) }; consume(s); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** it prints `0`, `1`, `true` and exits with status 0: a state is a shared object, so the composition and `consume` each hold a reference

#### Scenario: A composition returned with the content it was given
- **WHEN** `fun show(): Composition = composition { println("shown") }` is declared and `fun main() { val c = show(); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `shown` and `false`, one per line, and the exit status is 0

#### Scenario: New content holding borrows given to a composition in a local
- **WHEN** `compose fun Show(s: &String) { println(s) }` is declared and `fun main() { val a = "x" + "y"; val b = "z" + "w"; val c = composition { Show(a) }; c.setContent { Show(b) }; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `xy`, `zw` and `false`, one per line, and the exit status is 0: the composition's contents capture the strings by share

#### Scenario: Storing a composition that holds borrows rejected
- **WHEN** `struct Counter(val n: Int, val name: String)`, `struct App { val c: Composition }` and `fun show(s: &Counter) { println(s.name) }` are declared and `fun main() { val s = Counter(0, "c"); val app = App(composition { show(s) }) }` runs with `--check-allocations`
- **THEN** the program is accepted, prints `c`, reports no live allocation, and exits with status 0: the content closure moves `s` into itself rather than holding a borrow of `main`

## REMOVED Requirements

### Requirement: Closures That Escape Own Their Captures
**Reason**: Whether a lambda owns its captures no longer depends on where its value flows; see "A Lambda Borrows Only as the Argument of an Inline Parameter".
**Migration**: None: lambdas that owned their captures still do.

### Requirement: Closures That Outlive a Captured Binding Own It
**Reason**: Every lambda that is not the argument of an inline parameter owns its captures, so no block analysis is needed.
**Migration**: None.

### Requirement: Escaping Parameters Keep Function Values
**Reason**: `escaping` leaves the language (D-025): every function parameter that is not an inline parameter may be kept.
**Migration**: Remove `escaping` from declarations; mark a function `inline` when its lambda must use the caller's variables in place.

### Requirement: Escaping Function Values Hold No Borrows
**Reason**: A function value that may be kept is an owning closure, which captures no borrow ("An Owning Lambda Captures No Borrow"); `E5007` now names only a misused inline parameter.
**Migration**: None.

### Requirement: Implicit Closure Parameters Borrow and Escape Like Declared Ones
**Reason**: Its escape half named `escaping`; the borrow half is the elision rule of "Function Types Elide by the Same Rules", which already covers `it`.
**Migration**: None.

### Requirement: Closures Kept by the Composition Capture What Outlives Them
**Reason**: A lambda in a composable body is an owning closure like any other; state and models are objects it shares, so no capture is a pointer into the composition.
**Migration**: A lambda that captured a remembered struct captures a class instead.

### Requirement: The Composition Keeps No Unmarked Function-Typed Parameter
**Reason**: A function parameter is a shared object the composition keeps by a share; the fifteen rejected programs run.
**Migration**: Write `onPick: () -> Unit` where `&() -> Unit` was required.

### Requirement: Values Built From Callbacks Hold Them
**Reason**: A modifier owns a share of the callback it names, so it holds no borrow and needs no keeper rule.
**Migration**: None: modifiers may be stored and remembered.

### Requirement: Keepers Given by Reference or Captured Hold Durable Borrows
**Reason**: As above: a modifier holds shares, not borrows.
**Migration**: None.

### Requirement: Keepers Made Through Function Values Hold What They Borrow
**Reason**: As above.
**Migration**: None.

### Requirement: Closures the Composition Keeps Capture Class Values by Reference
**Reason**: Every owning closure captures a class value by a share ("A Lambda Borrows Only as the Argument of an Inline Parameter").
**Migration**: None.

### Requirement: Closures the Composition Keeps Capture Strings by Pointer or by Share
**Reason**: Every owning closure captures a string by a share, and equality of function values is the language's (`function-values`).
**Migration**: None.
