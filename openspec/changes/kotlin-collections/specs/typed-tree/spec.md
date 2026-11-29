## ADDED Requirements

### Requirement: For Loops Record Their Protocol
A `for` loop over a type with Kotlin's iteration protocol MUST record the `iterator`, `hasNext` and `next` calls it makes and the variable's type, and whether its iterable's static type admits the `ArrayList` form; `prism dump-typed-tree` MUST print them on the loop.

#### Scenario: A loop over a list in the dump
- **WHEN** `prism dump-typed-tree` runs on `fun f(xs: List<Int>) { for (x in xs) println(x) }`
- **THEN** the loop prints its protocol calls of `Iterable.iterator`, `Iterator.hasNext` and `Iterator.next`, the variable of type `Int` and the `ArrayList` form

### Requirement: Vararg Arguments Build a List
A call's argument for a vararg parameter MUST be a call of the built-in `varargList` whose arguments are the elements' words (box coercions to `Any?`) in source order, of type `List<E>`, or the built-in `varargSpread` of a spread's collection (as a `Collection<E>`); its evaluation order MUST place the vararg at its first element's position, or, with no element, after the written arguments before it.

#### Scenario: A vararg argument in the dump
- **WHEN** `prism dump-typed-tree` runs on `fun f(vararg xs: Int) {}` and `fun g() { f(1, 2) }`
- **THEN** `f`'s argument is a call of the built-in `varargList` with the literals `1` and `2` boxed to `Any?`, of type `List<Int>`

## REMOVED Requirements

### Requirement: List Operations Are Identified
**Reason**: List operations are member calls of the collection interfaces; the built-in list's nodes are gone.
**Migration**: Dumps show member calls.

### Requirement: Vararg Arguments Are List Constructions
**Reason**: Replaced by "Vararg Arguments Build a List".
**Migration**: Dumps show calls of `builtin varargList` over boxed words (and `builtin varargSpread` for spreads) of type `List<E>`.
