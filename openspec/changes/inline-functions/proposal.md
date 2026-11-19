# Proposal: inline-functions

## Why

`shared-function-values` gives `inline fun` its Kotlin meaning for keeping (an inline parameter is called, not kept) and expands nothing. Two things a Kotlin developer then still misses, both of which Kotlin gets from expansion: a `return` inside a lambda given to an inline function leaves the enclosing function (`xs.forEach { if (it == target) return true }`), which that packet makes an error rather than a wrong result; and `reified` type parameters (`filterIsInstance<Button>()`, `x is T`).

Kotlin implements both by copying the function's body into every caller. Compile speed is this project's first criterion, and a copy per call is the cost it exists to avoid. Both can be had without one.

## What Changes

- **A `return`, `break` or `continue` that leaves a lambda given to an inline parameter** does what Kotlin's does. It is performed by unwinding: the call of the inline function is a protected call when, and only when, one of its lambda arguments contains such an exit; the lambda stores the result in its maker's frame and unwinds to that call, and the frames between release what they hold as for a raised error.
- **`reified` type parameters**: an `inline fun <reified T>` receives its type argument as a hidden argument, so `x is T`, `x as T`, `x as? T` and `T::class.simpleName` work in its one compiled body.
- **Anonymous functions** (`fun(x: Int): Int { return x * 2 }`), in which `return` leaves the anonymous function, and **local functions used as values**.
- **Nothing is expanded in Tier 1.** Expanding an `inline fun` at its calls is an optimization for the ahead-of-time compiler, with the same meaning.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `function-values` (from `shared-function-values`): the requirements added here. Task 1.1 writes the MODIFIED deltas of `syntax` (`reified`, anonymous functions, labels), `type-system` and `generics` (`reified`, the tests it allows, `E4039`), `mir` and `code-generation` (the exit's unwind, the hidden type argument), `diagnostics`.

## Impact

- **Order.** After `shared-function-values` (inline parameters, borrowing closures) and `generic-functions-once` (a generic function's one body, where a hidden type argument has a meaning).
- **Code.** `prism-parser`, `prism-typechecker` (which exits leave which lambda, `reified`), `prism-mir` (the exit), `prism-codegen` and `prism-runtime` (the unwind to a call site, the type test by a passed id).
- **Performance.** A call of an inline function whose lambdas do not exit is unchanged. Bounds in `design.md` D6.
