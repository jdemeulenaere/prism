# Proposal: generic-functions-once

## Why

A generic class is compiled once, over a uniform word (D-009, D-020). A generic function is still compiled once per combination of type arguments, per program: an importer gets the function's body as a record, plans its instances, and compiles each one at every cold start that misses the cache. The todo app makes 24 such instances, all of library functions, for 31.1 M of its 218.8 M instructions to `main` (bound 207 M); a body edit of a generic function recompiles every instance of it; and about 2,100 lines of the compiler exist only for instances (`docs/design/generics.md` §4). Since the collections became the library's (156 generic functions), every program that calls `map`, `filter` or `listOf` pays for this.

This is stage 6 of the memory model. Its design is `docs/design/generics.md`; this packet makes it concrete and splits it so that the part that rejects no program lands first.

## What Changes

- **A generic function whose type parameters are all words is compiled once**, in its file's unit, as an ordinary function: a value of type `T` is a word in its body, as in a generic class. Its callers convert at the call, by the declared position alone: an argument of type `T` is boxed (an `Int` is tagged, with no allocation), a result of type `T` is unboxed with its check. The library's collection functions are of this kind, so they are compiled when the compiler is built and a program compiles none of them.
- **`Unit` has a word form**, so that `run { }` and every function generic in its lambda's result stay generic over `Unit`, as in Kotlin.
- **A test for a type parameter is an error** (`is T`, `as? T`): `E4039`, as Kotlin's "cannot check for instance of erased type". `as T` checks nothing in the body, as in Kotlin; the typed code that reads the value checks it.
- **Polymorphic recursion is accepted**, as in Kotlin (`E4027` goes when the last instance does).
- **Later, with the removal of single-owner values (stage 7): every type parameter is a word** (`<T>` means `<T : Any?>`), a struct, a box or a borrow is not a type argument (`E4048`), and instances, their records, planning, cache entries, dumps and two error codes are deleted. **BREAKING** for the fixtures that pass a struct to a generic function.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `generics`: the requirements added here (what is compiled once, how callers convert, what a body may do with `T`). Task 1.1 writes the MODIFIED and REMOVED deltas of `generics`, `compilation-and-abi` (records, the Monomorphization Hash, instance keys, "a file's code contains no instance"), `build-cache` (instance entries), `hot-reload` (a generic's reload is one function), `mir`, `typed-tree`, `code-generation` (instance symbols and units), `type-system` (`Unit`'s word, `E4039`), `diagnostics`.

## Impact

- **Order.** After `state-objects`: 15 of the todo app's 24 instances are the state family's (`mutableStateOf`, `value`, its setter, `drop`, `replace`, for three types) and 7 more are the state list's, all generic functions over structs today; as members of generic classes they are compiled once by what exists, with no part of this packet. After `shared-function-values` group 8 for the functions that take a lambda over a type parameter (a lambda is compiled in the form its consumer calls). The functions without such a parameter can land before both.
- **Code.** `prism-typechecker` (`checker/arguments.rs`, `generic_members.rs`, `declarations.rs`), `prism-mir` (lowering of a generic body over words), `prism-codegen` (`instances.rs`, units), `prism-pipeline` (records, the image), `prism-cli` (planning, cache, `--explain-cache`), the library image (grows by the generic functions' code).
- **Performance.** Cold start: no instance of a library function. Run time: a scalar argument or result is tagged and untagged at the call; a `Long` or `Double` that passes through a type parameter is boxed, where an instance kept it raw (bounds in `design.md` D9).
