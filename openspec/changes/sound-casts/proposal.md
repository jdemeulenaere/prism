# Proposal: sound-casts

## Why

A value read out of a generic position is tested for its class every time: an element of a `List<Node>`, a property of a `Box<Node>`, and (after `generic-functions-once`) the result of every generic function. The test is 17 instructions, 247,410 of them in each resize frame of the todo app, and it exists for one reason: a cast that checks nothing can put another class there. `x as T` in a generic body checks nothing, and `raw as MutableList<Node>` checks only that `raw` is a list (measured: three programs put a `String` into a `Box<Node>` or a `List<Node>` and fail at the read with `class cast: String cannot be cast to Node`, as Kotlin does on the JVM). Kotlin warns about exactly these casts ("unchecked cast"). The checker's own help suggests one today (`E4002`: "a 'List<Int>' is read as a 'List<String>' by a cast, checked when the program runs: 'xs as List<String>'"), which is not checked.

If no cast is unchecked, a value of static type `Node` is a `Node`, and the test on every read can go.

## What Changes

- **A cast that the program's run cannot check is an error**: to a type parameter (`x as T`), and to a class or interface whose type arguments the source type does not already imply (`raw as MutableList<Node>` from `Any`). The help names what to write: cast to `List<*>` and convert the elements, or declare the storage with its type. A cast that Kotlin accepts without a warning stays accepted. **BREAKING** for code that Kotlin compiles with an "unchecked cast" warning.
- **The library keeps an internal form** for its own containers over word arrays, refused in workspace files as `external` is.
- **A read from a generic position is not tested** in ordinary runs; checked runs keep the test as an assertion of the compiler's own invariant.
- **The misleading help of `E4002` goes.**

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `type-system`: the requirements added here; task 1.1 writes the MODIFIED deltas of `type-system` (casts, `E4039`, `E4002`'s help), `generics` and `typed-tree` (the unbox coercion without its check), `code-generation` (reads from words), `standard-library` (the internal form), `diagnostics`.

## Impact

- **A decision to confirm by counting first.** Task 1.2 counts the unchecked casts in the fixtures, the examples, the library, the six study programs and a sample of Compose's own samples. If app code turns out to need them often, the packet comes back to the owner before any rule changes.
- **Order.** Independent; its gain grows with `generic-functions-once`.
- **Code.** `prism-typechecker` (`coercions.rs`, casts, `generic_members.rs`), `prism-codegen` (`word.rs`: the unbox), the library's containers.
- **Performance.** 17 instructions fewer per read of a class-typed value from a generic position. Bounds in `design.md` D5.
