# Design: sound-casts

## Context

**Baseline.** `main` at `f930cf41` (2026-11-20). A generic class is compiled once over words (D-020); a read of a `T` out of one is a checked unbox (`checker/generic_members.rs`: "a read out of a word position is a checked `Unbox`"). The ninth implementer of `kotlin-collections` asked whether the test of an element read as `NodeMeasurable` could be dropped and found that it cannot: `x as T` in a generic class body checks nothing, `as List<Node>` and `as MutableList<Node>` check only the class, and three programs showed a `String` reaching a `List<Node>`. Kotlin compiles all three with a warning and fails at the read on the JVM. The library itself casts to a type parameter in 15 functions (`selector(a as T)`) and casts its word containers (`setOfWords(elements) as LinkedHashSet<T>`).

Kotlin's rule for the warning: a cast is unchecked when the target has type arguments (or is a type parameter) that the cast cannot verify and that the static type of the operand does not already imply. `Collection<String>` to `List<String>` is checked; `Any` to `List<String>` is not; any type to `List<*>` is.

## Goals / Non-Goals

**Goals.** One invariant the compiler can rely on: a value whose static type is a class or interface type is null (if its type allows) or an object of it. No test where the invariant makes it redundant. A rule a Kotlin developer already knows as a warning.

**Non-Goals.** Checked casts to parameterized types by walking a collection's elements (a different meaning from Kotlin's, and unbounded). `reified`. Variance changes.

## Decisions

### D1. An unchecked cast is an error

`x as U` and `x as? U` are accepted when the run-time test decides them: `U` is a class or interface without type arguments, or all its arguments are `*`, or the operand's static type implies them by Kotlin's rule. Otherwise they are an error, with help by case:

- to a type parameter: "a type parameter is not known when the program runs: declare the value with its type, or keep it in a `MutableList<T>` or an `Array<T?>`";
- to a parameterized type: "the elements cannot be checked: cast to `List<*>` and convert each element, or pass the list with its type".

`E4002`'s help for a mismatch of type arguments stops suggesting a cast.

*Compile time:* the implication test is the subtype walk the checker already does for a cast.

### D2. The library's internal form

The library's containers hold words and hand them out as `T`. They use an intrinsic of the library, refused in workspace files with `E3002` as `external` and `intrinsic` declarations are, that reinterprets a word as a `T` or a container of words as a container of `T`. Each use is a place where the library promises what it stored; the 15 functions and the word helpers are reviewed one by one when they move to it.

### D3. A read from a generic position is not tested

With D1 and D2, a word in a position of type `T` instantiated at a class `C` is null or a `C`. The unbox to a class or interface type becomes a move of the word; to a number it stays the untag (its check is two instructions and stays, as an immediate's kind is cheap to verify and guards the runtime's own entries). Explicit casts from `Any` and from a supertype stay checked, as they are what the program asked for.

What else can put a wrong class in a typed position, and why it cannot: variance (`List<out E>` is read-only; `MutableList<T>` is invariant); the runtime's own stores (the toolkit's lists of measurables: Rust code that is part of the compiler's trust); interop shims (they convert by the static types of the binding, when they exist).

### D4. Checked runs keep the test

Under `--check-allocations` and the fixtures' checked runs, the unbox keeps its test and a failure is an internal error that names the position. So a hole in D3's argument shows in the suite and in development, and a release run does not pay.

### D5. Bounds

| What | Bound |
|---|---|
| A read of a class-typed element from a list | 17 instructions fewer (the loop over a list of objects: 49 an element today) |
| The todo app's resize frame | about 0.25 M instructions fewer |
| A checked run | unchanged |
| `compile_timing` | no shape heavier; the unbox emits less |

### D6. Staging

1. Deltas, and the census of the proposal: stop if app code needs these casts often. 2. The library's internal form and its 15 functions. 3. The error (D1), the fixtures that used an unchecked cast converted (each shows the rewrite a port would make). 4. The unchecked read (D3) with D4's assertion; the differential run of the suite in checked mode. 5. Measurements.

## Risks / Trade-offs

- **It rejects programs Kotlin accepts**, with a warning there. The census decides whether the trade is right; the rule can also start as an error only where the unchecked read would otherwise be unsound, which is everywhere a value flows to a typed position, so there is no smaller sound rule.
- **D3 is only as sound as the list of ways in.** D4 is the guard.

## What a reviewer should attack

1. Every way a word reaches a typed position without a checked cast: constructors of generic classes, the library's intrinsic, vararg lists, lambdas compiled in word form, `Any` members, the composition's slots, hot reload of a class.
2. Kotlin's implication rule on nested and variant arguments.
3. The library's 15 casts, each against what the container stored.

## Open Questions

1. Whether `x as? T` in a generic body should be the error too (`generic-functions-once` D5 already makes it `E4039`). Recommended: yes, one rule.
