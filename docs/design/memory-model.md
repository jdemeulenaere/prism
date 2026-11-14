# The Memory Model

**Status: hypothesis under study (2026-11-14).** Three studies test it: prior art, the compiler migration, and user code. Their reports go in [`studies/`](studies). The decision, with what the studies changed, will be recorded in [`../decision-log.md`](../decision-log.md) and this file will become the design.

## The problem

Compose's design assumes shared ownership. The composition keeps arguments and lambdas between passes, callbacks run long after the function that made them returned, models are shared by many composables, and items outlive the lists they were in. On the JVM the garbage collector makes all of that free to write.

Prism so far gave every value one owner and proved, per reference, that it does not outlive its owner. Three designs in a row (state handles, owned state with weak captures, C9's "arguments outlive their composable") each moved the proof somewhere else, and each left rules for the user to learn. Measured on today's binary (2026-11-14):

- everyday patterns are rejected (`E5001` and `E4037` on a local shared by two children, `E4017` on `val n = user.name`, `E4028` on a captured `var`);
- some mistakes moved to run time (`field accessed while borrowed`, state errors), and one is silent (a plain `var` field never redraws);
- the run-time machinery is not free either: a guarded field access costs about 4 ns and every call returning a reference about 2 ns, where a non-atomic count update costs about 1 ns.

So the "zero hidden reference counting" rule no longer buys zero cost, and it costs the user most of the simplicity.

## Candidates

1. **Keep single ownership and keep fixing** (the seven proposals of 2026-11-14). Removes some pitfalls. The user still writes `&`, `Rc`, `.clone()` and meets moves.
2. **Automatic sharing** (this hypothesis): Kotlin's semantics, implemented with reference counts that the compiler removes wherever ownership analysis shows they are not needed. The family of Swift, Nim (ARC/ORC), Koka (Perceus) and Lobster.
3. **Checked references** (Vale's generational references): one owner frees, every other reference is checked on use. No counts, but a stale reference is a run-time error where Kotlin code would simply work.
4. **A tracing garbage collector.** Simplest for the user, no cycle problem. Needs stack maps and safepoints in the JIT, and gives up deterministic destruction and pause-free frames.
5. **State passed to callbacks** (Elm, Xilem): callbacks receive the app state instead of capturing it, so single ownership fits. Not Compose's API.

## Hypothesis: automatic sharing

**The user never manages memory.** A value is either an inline value that is copied, or an object that is shared. The compiler counts the references to each object and frees it, deterministically, when the last one goes away. Ownership and borrowing remain, inside the compiler, as the analysis that removes counting; they do not appear in app code.

### What the user sees

1. **Classes are shared objects**, with Kotlin's syntax: constructor parameters, `val` and `var` properties, methods in the body. Assigning or passing one shares the same object. Anyone holding it can change its `var` properties.
2. **Immutable data are values.** A `data class` with only `val` properties, like the toolkit's `Dp`, `Color` or `Offset`, is stored inline and copied. Since it cannot change, nobody can tell a copy from a share; the representation is the compiler's choice.
3. **Strings are immutable. Collections follow Kotlin:** `List<T>`, `Map<K, V>` and `Set<T>` are read-only views; `MutableList<T>` and the others are shared objects.
4. **Lambdas capture by sharing.** A captured `var` local is shared between the lambda and its scope, as in Kotlin.
5. **No `&`, `&mut`, `Rc`, `Heap`, `.clone()`, moves, `escaping`, or lifetime errors** in app code. Toolkit signatures become Compose's: `todo: Todo`, `onClick: () -> Unit`.
6. **Deterministic destruction stays.** A class may declare what happens when its last reference goes away (closing a file, unsubscribing).
7. **Cycles.** Two objects that hold each other are not freed by counting alone. First answer: a `weak` reference for back-pointers, and a development-mode report naming each leaked object's type and creation site. A cycle collector that runs between frames is the fallback if real apps leak in practice.
8. **Threads.** Objects belong to one thread (so counts are not atomic). Background work runs in separate isolates that exchange messages, as in Dart and Flutter; asynchronous code on the UI thread uses coroutines.

### What the compiler does

- **Counting is inserted in the MIR**, where drops are elaborated today. Parameters are borrowed (no count change at calls), results are owned, and fields, captures and collection elements own. The last use of a local moves instead of counting. This is local, linear analysis; there is no whole-program optimizer.
- **No interior pointers escape a statement.** Reading a property of a shared object copies a value or shares an object. That is what removes the field guard: nothing can be left pointing into memory that a write frees.
- **Objects have a header:** a count and a type descriptor (drop glue, size, name for leak reports).
- **Generic code** is instantiated per value layout and shared across all object types, which cuts instances and compile time.
- **The compose runtime keeps what it is given** by sharing or copying. Skipping compares objects by identity and values and strings by `==`, as Compose's strong skipping does. The durability rules, kept temporaries, keepers and `E4037` go away.
- **The borrow checker stops being a judge and becomes an optimizer.** Its liveness analysis decides where counts can be skipped; it reports no errors in app code.

### What goes away

`&T` and `&mut T` in user code, moves and `E5001`, `Copy`/`Clone` markers, `Heap<T>`, `Rc<T>` as a written type, `escaping`, function references (`&() -> Unit`), the run-time field guard, the outlives rule and `E4037`, keepers, `E4017`, `E4028`, `E5006` to `E5008`.

## What the studies must settle

1. **Mutable value types.** Today's `struct` can have `var` fields with value semantics. Keep it for library authors, restrict it, or drop it from the app-facing language?
2. **Collections.** Kotlin's shared mutable collections, or Swift's copy-on-write values? What happens when a list changes during iteration?
3. **Captured `var` locals.** Boxing rules and their cost.
4. **Cycles in practice.** How often do Compose-style apps create them? Is `weak` plus a leak report enough, or is a collector needed from the start?
5. **Threads and asynchronous code.** Isolates and coroutines over non-atomic counts.
6. **Integer overflow.** Kotlin wraps, Prism traps today.
7. **Destruction.** Order, re-entrancy and resurrection when a destructor runs.
8. **How much analysis.** Which count removals pay for themselves at compile time (borrowed parameters, last-use moves, loop hoisting, uniqueness)?
9. **Equality.** Structural for data classes, identity by default for classes, as in Kotlin.
10. **Interfaces and dynamic dispatch**, which Kotlin-like code needs.
11. **Errors.** Kotlin's exceptions, compiled as error returns, would make run-time errors recoverable (gate 2). Unchecked exceptions mean any call may throw; what does that cost in code size and compile time, and how does it stay out of the ABI hash?
12. **The migration.** The stages that keep the test suite green, what is deleted, and what the 3,000 fixtures become.

## Evidence required before deciding

- The reference apps and a non-UI program written in the model, beside their Kotlin originals, with every divergence listed and attacked by a reviewer.
- Run-time cost estimated from measurements on this runtime (count updates, allocations per frame, the 1,000-item screen) against the frame gates.
- A staged migration plan from the code as it is, with what each stage deletes and its risks.
- For each hazard above, an answer that adds no rule a Kotlin developer would have to learn.
