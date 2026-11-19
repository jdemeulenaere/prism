# Proposal: weak-references

## Why

The user decided that nothing collects a cycle (D-024). A lambda stored in the object it captures is removed by the compiler (`shared-function-values` D11); the other cycles Kotlin code makes (a parent link, a callback held by something the object owns, two models that name each other) need one marker from the developer, and today there is none: `WeakReference` was removed from the library with the old capture functions, and bit 1 of the count word is reserved for this and unused.

## What Changes

- **`@Weak` on a property or a local `val`**: `@Weak val parent: Comment?` holds its object without counting it and reads `null` once the object is gone. The annotation keeps the source valid Kotlin. It is the first annotation of the library a program may write.
- **`@Weak` on a lambda**: `onRetry = @Weak { refresh() }` does not keep `this` alive and does nothing when called after it is gone.
- **`WeakReference<T>`**, the library class of the JVM (`get()`, `clear()`), over the same runtime entries.
- **The runtime's weak cells**: a weak reference is a counted reference to a small cell that names its object; the object's count word says a cell exists (bit 1), and its destruction clears the cell.

## Capabilities

### New Capabilities

- `weak-references`: the marker, what reads and writes of a weak property mean, the lambda form, `WeakReference`, and the costs that are bounded.

### Modified Capabilities

Written as deltas by task 1.1: `standard-library` (an annotation a program may write; `WeakReference`), `type-system` (a weak property's type is nullable and is not a stable value for smart casts), `code-generation` (bit 1 of the count word, the weak cell, the runtime's entries), `execution` (a weak reference is not an edge of the leak report), `diagnostics`.

## Impact

- **Order.** After `shared-function-values` for the lambda form; the property form and `WeakReference` need only classes and can land first.
- **Code.** `prism-typechecker` (the annotation, the property rules), `prism-mir` and `prism-codegen` (reads and writes through the runtime), `prism-runtime` (cells, the table from an object to its cell, clearing at destruction), `library/prism/core/weak_reference.prism`.
- **Performance.** Nothing for a program that writes no `@Weak` but one bit test where an object is destroyed. Bounds in `design.md` D7.
