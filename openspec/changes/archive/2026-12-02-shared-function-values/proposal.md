# Proposal: shared-function-values

## Why

A Kotlin developer writes `onClick: () -> Unit` and stores, passes and captures the value freely. Prism rejects most of that today: a function value is a single-owner pair of words that moves, cannot be cloned, cannot be a type argument or an `Any`, and may borrow its maker's frame, so storing one needs `escaping`, keeping one in the composition needs `&() -> Unit`, and a lambda that writes a captured `var` cannot leave its frame at all (`E5007`, `E4028`, `E4018`, `E4044`, `E4048`). Fifteen fixtures pin the rejection of a plain callback parameter in a composable. It is the largest gap left between Prism and "UI code that is easy to write", and the last piece of stage 2 of the memory model (`docs/design/memory-model.md`): function values that can be shared.

The user's decision D-024 (no cycle collector) adds a second reason: the cycle Kotlin code makes most often, a lambda stored in the object it captures, has to be removed by the compiler, and that is a property of how function values are represented.

## What Changes

- **A function value is a shared object, one word.** `() -> Unit` is a reference to a counted closure object, like a class instance: stored in a property, a data class, a list or an `Any`, passed twice, captured by another lambda, returned, compared with `==`. **BREAKING**: `escaping` and the function reference type `&F` leave the language; unmarked parameters mean what Kotlin's mean.
- **`inline fun` is Kotlin's promise that a function parameter is called and not kept.** A lambda given to such a parameter lives in its caller's frame and borrows the caller's variables, as every unmarked parameter's lambda does today. Any other lambda owns what it captures. `noinline` and `crossinline` are accepted with Kotlin's meanings. Nothing is expanded yet: `inline-functions` does that later.
- **A captured `var` is shared**, as in Kotlin: when a lambda that may be kept captures a `var` that is assigned again, the variable lives in a counted cell that the lambda and its scope both see.
- **No allocation until a lambda is kept.** A lambda passed to a parameter is built in the caller's frame; it becomes a heap object when the callee stores it. A lambda with no captures is a static object.
- **The composition keeps callbacks by sharing.** A lambda in a composable body is compared with the one kept from the last pass before anything is allocated, so an unchanged lambda is the same object across passes, a composable with a callback parameter can be skipped, and the toolkit's signatures are Compose's (`onClick: () -> Unit`).
- **A lambda stored in a property of the object it captures is part of that object** (D-024): the property is not a counted reference to the object, so no cycle forms, and anyone else holding the lambda holds the object.
- **A bare `return` inside a lambda is an error** until non-local returns exist; today it silently leaves the lambda where Kotlin leaves the function.
- **Function types as type arguments**: `List<() -> Unit>`, `MutableState<(() -> Unit)?>`, and a function type over a class's type parameter in a member (`class Button<T>(val onClick: (T) -> Unit)`).

## Capabilities

### New Capabilities

- `function-values`: what a function value is, how lambdas capture, `inline` parameters, equality, the part of an object a self-capturing lambda is, and the costs that are bounded.

### Modified Capabilities

Written as deltas by task 1.1, before any code, against the main specs as they stand then: `ownership` (function values leave the single-owner rules), `references` (function references, `escaping`, what composables keep, keepers of callbacks), `type-system` (word form, `Any`, type arguments, `===`), `syntax` (`inline`, `noinline`, `crossinline`; `escaping` and `&F` removed), `mir` and `typed-tree` (closure kinds, cells, the share that promotes), `code-generation` (the closure object, its descriptor, the call, glue from tables), `compose` and `ui` (kept lambdas, skippable callbacks, handlers that own what they call, Compose's signatures), `hot-reload` (closures as objects released by the descriptor they were made with), `diagnostics` (`E5007` reworded for inline parameters; `E4018`, `E4028`, `E4044`, `E4048` narrowed), `execution` (the leak report follows closures).

## Impact

- **Order.** After `count-optimizer` group 4 (parameters lent: the protocol here is that convention) and after `state-objects` (the state library as shared objects, the first part of stage 4: without it a kept lambda captures state by a pointer into a composition slot, which a shared lambda cannot hold). Before `inline-functions`, `weak-references` and `cycle-reports`.
- **Code.** `prism-typechecker` (captures, durability, type arguments, coercions), `prism-borrowck` (escapes), `prism-mir` (closure kinds, cells, counts), `prism-codegen` (layout, lowering, glue, descriptors), `prism-runtime` (`function_value.rs`), `prism-compose` (`keep_value`, handlers), `prism-compose-transform` (memoization, stability), `prism-ui` (handler entries), the library's higher-order functions and the toolkit's signatures, every fixture that writes `escaping` or `&F`.
- **Performance.** A call of a higher-order function with a lambda gets cheaper (no owned parameter to record and drop); a kept lambda costs one allocation where it is first kept. Bounds are in `design.md` D14.
- **Deleted.** Two of four environment kinds, per-type drop glue of function types, the escape analysis of unmarked parameters, function references and their keepers.
