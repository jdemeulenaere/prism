# Design: inline-functions

## Context

**Baseline.** `main` at `4967827e` (2026-11-20), with three proposals this one stands on: `shared-function-values` (D4: an inline parameter is called, not kept; D5: its lambda is a borrowing closure in the caller's frame; D12: a `return` without a label inside a lambda is an error for now), `generic-functions-once` (a generic function has one body over words; `is T` is `E4039`), and D-018 (a raise unwinds over the frames' records to the nearest protected call, an assembly trampoline of 44 instructions; a `try` body is outlined behind one, `exceptions-surface` D3).

Kotlin: a lambda passed to an inline parameter may `return` from the enclosing function, and `break` or `continue` an enclosing loop (since Kotlin 2.2); `crossinline` forbids it; a `reified` type parameter of an inline function can be tested and cast to. Both exist because the body is copied into the caller.

## Goals / Non-Goals

**Goals.** Kotlin's non-local exits and `reified`, with no copy of a function per call in Tier 1 and no cost for a call whose lambdas do not exit.

**Non-Goals.** Expansion at calls (the ahead-of-time compiler's, later). `T::class` beyond its name. Inline classes (`value class` is another packet). Inline properties.

## Decisions

### D1. An exit that leaves a lambda unwinds to the call that was given the lambda

A lambda that is the argument of an inline parameter, and contains a `return` without a label, or a `break` or `continue` of a loop outside it, is a lambda **with exits**. The call of the inline function it is passed to is then lowered as a protected call, as a `try` body is, with an exit slot in the caller's frame. The exit stores which exit it is and its value in that slot (the lambda is a borrowing closure and reaches the frame) and asks the runtime to unwind to that protected call. The frames in between, the inline function's and any inline function it passed the lambda on to, release what their records hold, exactly as for a raised error. After the call, the caller reads the slot: empty, the call returned; otherwise it performs the exit as its own `return`, `break` or `continue`.

The unwind carries a mark of the call it is for, so that a protected call in between (a `try` inside the inline function, another call with exits) lets it pass: a `catch` never sees it, and a `finally` on the way runs, as in Kotlin.

A lambda without exits, the common case, changes nothing: no protected call, no slot.

*Compile time:* a flag per lambda found while it is checked; one protected call per call with exits.

### D2. Which exits are allowed

As Kotlin: in a lambda given to an inline parameter, to any depth of such lambdas. In a lambda given to a `crossinline` or `noinline` parameter, kept, or bound to a local, a `return` without a label is the error of `shared-function-values` D12, whose help now also says why (the lambda may run after its function returned). `return@name` stays the lambda's own return everywhere.

### D3. `reified` is a hidden type argument

`inline fun <reified T> …` has, for each reified parameter, a hidden argument: the type's id (D-019) with its nullability. The caller passes a constant when it knows the type and its own hidden argument when it is itself generic and reified; an argument that is a type parameter that is not reified is an error, as in Kotlin. In the body, `x is T`, `x as T` and `x as? T` are the runtime's tests by id, and `T::class.simpleName` reads the registry's name. `reified` on a function that is not `inline` is Kotlin's error.

A type argument with type arguments of its own (`reified T` given `List<String>`) is tested by its class alone, with Kotlin's meaning.

*Compile time:* one argument per reified parameter per call.

### D4. Anonymous functions and local functions as values

`fun(x: Int): Int { return x * 2 }` is a function value whose `return` leaves it, whatever it is passed to; it is an owning closure unless it is the argument of an inline parameter. A local function used as a value (`val f = ::helper` waits for callable references; `twice(helper)` follows the open question of `shared-function-values`) is a closure over what it captures.

### D5. Expansion is an optimization

Nothing in D1 to D4 needs a copy of a body. The ahead-of-time compiler may expand an `inline fun` at a call and turn an exit into a jump; Tier 1 does not. The two compute the same thing, which a differential run checks when expansion exists.

### D6. Bounds

| What | Bound |
|---|---|
| A call of an inline function whose lambdas have no exit | unchanged |
| A call whose lambda has an exit that is not taken | one protected call (44 instructions) and 8 more |
| An exit taken through one inline function's frame | the unwind of that frame: 120 instructions |
| A reified test | the test by id that `is` on a class costs, plus a load |
| `compile_timing` | no shape heavier; a shape `exits-from-lambdas` linear in every stage |

### D7. Staging

1. Deltas. 2. Exits (D1, D2): the flag, the protected call and slot, the marked unwind, `finally` on the way. 3. `reified` (D3), `filterIsInstance` and its family in the library. 4. Anonymous functions (D4). 5. A generator of nested exits against Kotlin run offline; error injection through an exit. 6. Measurements.

## Risks / Trade-offs

- **An exit costs an unwind where Kotlin's is a jump.** It is taken once per call at most; D6 bounds it, and D5 removes it in optimized builds.
- **The marked unwind adds a case to every protected call's return**: a compare of the mark where an error is handled today. It is on the path that already handles a raise.
- **An inline function that keeps a resource across its lambda's call** releases it by its records, not by code after the call: the same guarantee a raise has, tested by the same injection.

## What a reviewer should attack

1. An exit through a `try` with `catch (e: Throwable)` and `finally`, through two nested inline calls, out of a loop inside a `when`, from a lambda inside a composable.
2. The slot's value: a reference returned through the unwind must be owned exactly once.
3. `reified` passed on from one reified function to another, and refused from a plain type parameter.
4. Hot reload of a function that gains or loses an exit.

## Open Questions

1. Whether a composable call may be inside a lambda with exits. Recommended: no, for the reason `exceptions-surface` D8 gives for `try`.
