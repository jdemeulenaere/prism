# Design: weak-references

## Context

**Baseline.** `main` at `bb32efc7` (2026-11-19). D-024: no collector; `@Weak` is the one memory marker a port may need (gate 1). The count word (`crates/prism-object/src/lib.rs`): bit 0 static, bit 1 `WEAK_BIT` ("a weak reference to the object exists", reserved, never set), bit 2 shared between threads (reserved), bit 3 being destroyed, bits 4 to 7 reserved for the collector that will not exist, the count from bit 16. Objects belong to one thread. The grammar already accepts an annotation before a declaration, a field, a parameter, a local and an expression (`syntax`, "Annotations"); the library's eight annotations are refused in a workspace file (`E3002`). The leak report traces each live object's references through its descriptor's trace entry (`execution`, "Reference Cycles Are Reported").

The three shapes that need a marker, from the stage 0 study: a parent link (`class Comment(val parent: Comment?)` with a list of replies), a callback held by something the object owns (`_uiState.value = Error(message, onRetry = { refresh() })`), and two models that name each other.

## Goals / Non-Goals

**Goals.** One marker, valid Kotlin, that reads as what it does. A weak read that cannot observe a dead object. No cost for programs that do not use it.

**Non-Goals.** Weak references across threads. Soft or phantom references, reference queues. A weak capture of something other than `this` by annotation (a `@Weak` local does it). Reporting which reference to mark (`cycle-reports`).

## Decisions

### D1. A weak reference is a counted reference to a cell

A **weak cell** is a small object of the runtime: its header and the address of its target, or zero. The first weak reference to an object makes its cell, sets bit 1 of the object's count word and enters the cell in a table of the runtime keyed by the object's address; later ones find it there. A weak property holds a counted reference to the cell, not to the object. Destroying an object whose bit 1 is set zeroes its cell's target and removes the table entry, before its drop entry runs. A cell is freed with its last holder, as any object.

Reading through a cell yields the target with a count taken, or `null`: on one thread a target that is not zero is alive.

Rejected: a count of weak references in the object, which keeps its memory until the last weak holder goes and needs a second count word; a list of the slots that point at an object, which every weak write and every holder's destruction would have to maintain.

*Compile time:* none.

### D2. `@Weak` on a property and on a local

`@Weak` may stand on a `val` or `var` property of a class (a constructor property included) and on a local `val` or `var`. Its declared type MUST be a nullable class or interface type; a type whose identity is not defined (a data class of `val`s, a string, a number) and a function type are refused, with help. A write stores a reference to the object's cell; a read gives the object or `null`. The property's type in the ABI is the type as written, with the marker: an importer reads it through the same entries.

A weak property is not a stable value: after `if (parent != null)`, `parent` is still nullable, and the error's help writes `val p = parent ?: return` or `parent?.`. Kotlin smart-casts the same `val`; this rejects what Kotlin accepts, with the fix in the message.

The leak report and the trace entry do not follow a weak property: it is not a reference to its target.

*Compile time:* one check per annotated declaration.

### D3. `@Weak` on a lambda

`@Weak { … }`, written in a member of a class, is a lambda that captures `this` through a weak cell. Called while the object is alive, it holds the object for the call and runs its body; called after, it does nothing. Its result type MUST be `Unit`. Its other captures are ordinary. It is never a part closure (`shared-function-values` D11): it does not hold its object at all.

For another object, a `@Weak` local does the same without a new form: `@Weak val nav = navController; onPostClick = { nav?.navigate(it) }`.

### D4. `WeakReference<T>`

`class WeakReference<T : Any>(referent: T)` in `/prism/core/weak_reference`, with `get(): T?` and `clear()`, as on the JVM, written over a `@Weak` property. For a value that is not a counted object (an `Int` in a word, a static object), the runtime keeps the word itself: such a value is never gone.

### D5. An annotation a program may write

`@Weak` is declared by the library and accepted in workspace files; the other library annotations stay refused (`E3002`). `standard-library`'s "Library Annotations" gains the distinction. Misuse (on a function, on a non-nullable type, twice) is `E4029`, as for the others.

### D6. What stays out of reach

A weak reference never makes an object's destruction observable out of order: the cell is cleared before the drop entry runs, so nothing reads a half-destroyed object. A hook that stores `this` somewhere during destruction is the library bug it is today.

### D7. Bounds

| What | Bound |
|---|---|
| A program without `@Weak` | no instruction added but one bit test where an object is destroyed; frame records equal |
| Reading a weak property | two loads, a test and the count of the object it yields: 12 instructions |
| The first weak reference to an object | one allocation of 32 bytes and one table insert: 40 ns |
| A later weak reference to the same object | one table lookup: 15 ns |
| Destroying an object with a weak cell | one lookup and one store over an object without |
| Compile time | no shape heavier |

### D8. Staging

1. Deltas. 2. The runtime's cells, table and entries, with Rust tests. 3. `@Weak` properties and locals. 4. `WeakReference`. 5. `@Weak` lambdas, after `shared-function-values`. 6. The three shapes of the study as fixtures that free everything under the allocation check; the guide's page; measurements.

## Risks / Trade-offs

- **No smart cast on a weak `val`** is a difference a Kotlin developer meets at the first use. Binding the read of the condition for the branch it guards would remove it; left as the open question.
- **A table lookup per weak write.** A parent link is written once per child. If a profile shows it, a class whose instances are often weakly held can carry its cell's address in a property the compiler adds.

## What a reviewer should attack

1. A weak read during the target's destruction, from a drop hook and from another object destroyed in the same release.
2. The cell's lifetime: the target gone first, the holders gone first, `clear()`, a weak property overwritten.
3. Hot reload of a class with a weak property; an importer reading one.
4. The leak report and the cycle report with weak edges.

## Open Questions

1. Whether the read in a condition should be held for the branch it guards, so that Kotlin's smart cast compiles. Recommended: after the first version, from the errors ports actually hit.
