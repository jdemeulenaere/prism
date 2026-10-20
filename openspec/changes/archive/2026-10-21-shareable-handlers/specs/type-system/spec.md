## MODIFIED Requirements

### Requirement: Attached Parameters Are Part of Function Types
Whether a function type is `attached` MUST be part of the type, written before a parameter's type and rendered `attached () -> Unit`, also as a parameter of another function type (`(attached () -> Unit) -> Unit`). A function type whose parameter is `attached` MUST NOT convert in place to one where that parameter is not, nor the reverse, `escaping` included, since the two are represented differently. A named function or variant constructor MAY still convert, its adapter lending an attached argument to a plain parameter.

#### Scenario: Attached parameters in conversions
- **WHEN** `fun runNow(f: () -> Unit) { f() }`, `fun keepIt(f: attached () -> Unit) {}`, `fun store(f: escaping () -> Unit) {}`, `fun register(r: (attached () -> Unit) -> Unit) {}` and `fun registerEscaping(r: (escaping () -> Unit) -> Unit) {}` are declared, and `fun f() { register(runNow); register(keepIt) }`, `fun h() { register(store) }`, `fun k() { registerEscaping(keepIt) }` and `fun m() { val g: (() -> Unit) -> Unit = runNow; register(g) }` are checked
- **THEN** the type checker accepts `f`, emits `E4004` for `h`, saying that `(escaping () -> Unit) -> Unit` is not assignable to `(attached () -> Unit) -> Unit`, and for `k`, saying that `(attached () -> Unit) -> Unit` is not assignable to `(escaping () -> Unit) -> Unit`, and emits `E4004` at `g` in `m`, with help suggesting `{ x -> g(x) }`

#### Scenario: An escaping value given to an attached parameter
- **WHEN** `fun keepIt(f: attached () -> Unit) {}` is declared and `fun g(h: escaping () -> Unit) { keepIt(h) }` is checked
- **THEN** the file passes `prism check`

## ADDED Requirements

### Requirement: Attached Function Types Are Copy Handles
A value of an `attached` function type MUST be `Copy`: copying it copies a handle naming the same closure, and a local initialized from one MUST take its type. `==` and `!=` over two attached values MUST compare their handles: two values are equal when one was copied from the other or both come from one registration.

#### Scenario: Copying an attached parameter
- **WHEN** `fun keep(f: attached () -> Unit) {}` is declared and `fun twice(onClick: attached () -> Unit) { val again = onClick; keep(onClick); keep(again); onClick(); again() }` is checked and its typed tree dumped
- **THEN** the file passes `prism check`, and the local `again` has the type `attached () -> Unit`

#### Scenario: Comparing attached values
- **WHEN** `fun same(a: attached () -> Unit, b: attached () -> Unit): Bool = a == b` is declared and `fun f(onClick: attached () -> Unit): Bool = same(onClick, onClick)` is checked
- **THEN** the file passes `prism check`

### Requirement: Function Values Are Attached Where an Attached Parameter Takes Them
A closure literal, a named function or variant constructor, or an owned function value (an `escaping` parameter, a call's result, a moved local) given to an `attached` parameter MUST be attached there by a coercion that registers it. A function value that may hold a borrow MUST stay `E5007` there. The default value of an `attached` parameter MUST be attached at the call, as an argument is.

#### Scenario: Function values attached at a call
- **WHEN** `fun keep(f: attached () -> Unit) {}`, `fun hello() { println("hello") }` and `fun make(): () -> Unit = { println("made") }` are declared and `fun f(h: escaping () -> Unit) { keep { println("a") }; keep(hello); keep(make()); keep(h) }` is checked and its typed tree dumped
- **THEN** the file passes `prism check`, and each argument of `keep` is an `attach` coercion to `attached () -> Unit`

#### Scenario: A borrowing function value is not attached
- **WHEN** `fun keep(f: attached () -> Unit) {}` is declared and `fun f(g: () -> Unit) { keep(g) }` is checked
- **THEN** the borrow checker emits `E5007`, saying that the parameter `g` cannot escape

#### Scenario: A default value attached at the call
- **WHEN** `fun keep(f: attached () -> Unit = { println("default") }) { f() }` is declared and `fun main() { keep(); keep { println("given") } }` runs with `--check-allocations`
- **THEN** stdout is `default` and then `given`, and the exit status is 0

### Requirement: Attached Values Are Lent to Plain Parameters
An attached value given to a plain function parameter, neither `escaping` nor `attached`, MUST be lent as a value of the plain function type that calls the attached value's closure. Given to an `escaping` parameter it MUST be rejected with `E5010` (references, "Attached Function Values Stay Attached").

#### Scenario: Lending an attached value
- **WHEN** `fun runNow(f: () -> Unit) { f() }` is declared and `fun g(onClick: attached () -> Unit) { runNow(onClick); runNow(onClick) }` is checked
- **THEN** the file passes `prism check`
