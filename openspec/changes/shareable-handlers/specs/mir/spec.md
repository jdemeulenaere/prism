## ADDED Requirements

### Requirement: Attached Values Are Made by Registration
A function value attached by a coercion MUST be lowered as an `attach` of the value, moved. In a body that is not composable, the `attach` MUST be held by a registration local whose scope ends with the call's statement, or with the binding the call initializes, and whose end releases it, unless the argument is given to a function annotated `@DrivesComposition`. A composable body MUST hold no registration local.

#### Scenario: A registration in a plain function
- **WHEN** `prism dump-mir` runs on a file declaring `fun keep(f: attached () -> Unit) {}` and `fun f(n: Int) { keep { println(n) } }`
- **THEN** `f` builds the closure value, assigns `attach` of it to a registration local, passes `keep` a copy of the handle that local holds, and ends the registration local after the call, before `f` returns

#### Scenario: A registration in a composable
- **WHEN** `prism dump-mir` runs on a file declaring `fun keep(f: attached () -> Unit) {}` and `compose fun C(n: Int) { keep { println(n) } }`
- **THEN** `C` passes `keep` the `attach` of the closure value, with no registration local

### Requirement: Lent Attached Values Are Plain Views
An attached value given to a plain function parameter MUST be lowered as a `plain view` of a copy of its handle, a value of the plain function type that owns nothing and is never dropped.

#### Scenario: A lent handler in MIR
- **WHEN** `prism dump-mir` runs on a file declaring `fun runNow(f: () -> Unit) { f() }` and `fun g(onClick: attached () -> Unit) { runNow(onClick) }`
- **THEN** `g` passes `runNow` a temporary assigned `plain view` of a copy of `onClick`, which no `drop` follows
