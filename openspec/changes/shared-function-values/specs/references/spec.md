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
