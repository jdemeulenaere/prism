## MODIFIED Requirements

### Requirement: Contextual Keyword Identifier Permissibility
`compose`, `consuming`, `context`, `escaping`, `external`, `intrinsic` and `vararg` MUST be contextual modifiers. `consuming` is one only directly before `fun`; `context`, `external` and `intrinsic` only at a top-level declaration's start, `context` directly before `(`; `escaping` only at a parameter type's start; `vararg` only before a parameter's name. Elsewhere each is a name, `escaping` and `vararg` also type names. `attached` and `capture` MUST be plain names everywhere.

#### Scenario: Member access on compose identifier
- **WHEN** code accesses a property or method named compose (`pipeline.compose(step)`)
- **THEN** `compose` is parsed as a valid identifier expression rather than a modifier keyword

#### Scenario: Named argument called compose
- **WHEN** a call passes a named argument called `compose` (`g(compose = 1)`) or a closure declares a parameter called `compose` (`{ compose -> compose }`)
- **THEN** `compose` is parsed as the argument name or parameter name, not as a modifier or an assignment

#### Scenario: consuming as an identifier
- **WHEN** parsing `fun consuming(consuming: Int): Int = consuming`, `fun f() { val consuming = 1; g(consuming = consuming) }` and `x.consuming()`
- **THEN** each `consuming` parses as a function, parameter, variable, argument or member name, not as a modifier

#### Scenario: escaping as an identifier
- **WHEN** parsing `fun escaping(escaping: Int): Int = escaping`, `fun f(x: escaping, y: escaping?) {}`, `fun g() { val escaping = 1; h(escaping = escaping) }` and `x.escaping()`
- **THEN** each `escaping` parses as a function, parameter, variable, argument, member or type name, not as a modifier

#### Scenario: external and intrinsic as identifiers
- **WHEN** parsing `fun external(intrinsic: Int): Int = intrinsic`, `fun f() { val external = 1; g(intrinsic = external) }` and `x.intrinsic()`
- **THEN** each `external` and `intrinsic` parses as a function, parameter, variable, argument or member name, not as a modifier

#### Scenario: context as an identifier
- **WHEN** parsing `fun context(context: Int): Int = context`, `fun f() { val context = 1; g(context = context); context(context) }`, `struct context { val x: Int }` and `x.context()`
- **THEN** each `context` parses as a function, parameter, variable, argument, callee, type or member name, not as a modifier

#### Scenario: attached and capture as identifiers
- **WHEN** parsing `fun attached(attached: Int): Int = attached`, `fun f(x: attached, capture: Int) {}`, `fun g() { val capture = 1; h(attached = capture) }` and `x.capture()`
- **THEN** each `attached` and `capture` parses as a function, parameter, variable, argument, member or type name, and `fun f(g: attached () -> Unit)` and `capture fun g()` are `E2001`, since neither is a modifier any more

#### Scenario: vararg as an identifier
- **WHEN** parsing `fun vararg(vararg: Int): Int = vararg`, `fun f(vararg vararg: Int) {}`, `fun g(x: vararg) {}`, `fun h() { val vararg = 1; k(vararg = vararg) }` and `x.vararg()`
- **THEN** each `vararg` parses as a function, parameter, variable, argument, member or type name, except the first `vararg` of `f`, which is the modifier of the parameter `vararg`

## REMOVED Requirements

### Requirement: Attached Parameter Modifier
**Reason**: `attached` is removed (user direction 2026-10-21); callbacks are function references (`&() -> Unit`).
**Migration**: Replace `attached F` by `&F`.

### Requirement: Capture Function Modifier
**Reason**: Capture functions served weak captures of states, which are removed.
**Migration**: None; the library's `weak` functions are removed with them.


## MODIFIED Requirements

### Requirement: Vararg Parameter Modifier
A parameter of a `fun` declaration MAY be written with `vararg` before its name (`vararg elements: T`), the written type being the element type. A second `vararg` parameter in one declaration, a default value on one, `escaping` in its type, and `vararg` on a struct's constructor field, a closure parameter, a context parameter or a parameter in a function type MUST each be rejected with `E2001`.

#### Scenario: Vararg parameters
- **WHEN** parsing `fun sum(vararg xs: Int): Int = 0`, `public fun <T> listOf(vararg elements: T): List<T> = elements`, `fun Builder.items(vararg names: String, separator: String = ", ") {}` and `compose fun Row(vararg labels: String) {}`
- **THEN** `xs`, `elements`, `names` and `labels` are vararg parameters with the element types `Int`, `T`, `String` and `String`, and `separator` is an ordinary parameter after the vararg

#### Scenario: Misplaced vararg rejected
- **WHEN** parsing `fun a(vararg x: Int, vararg y: Int) {}`, `fun b(vararg x: Int = 1) {}`, `fun c(vararg f: escaping () -> Unit) {}`, `struct S(vararg xs: Int)`, `fun d(f: (vararg Int) -> Unit) {}` or `fun e() { val g = { vararg x -> x } }`
- **THEN** the parser reports `E2001` for each, the first saying that a function has at most one vararg parameter and the second that a vararg's default is the empty list
