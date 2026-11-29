# The Memory Model

**Status: decided on 2026-11-14** ([D-004](../decision-log.md)). This is the target the compiler migrates to; `openspec/specs/` describes what is implemented at any moment. Three studies tested the hypothesis and shaped it: [prior art](studies/prior-art.md) (83 sources), [the compiler migration](studies/migration.md) (inventory, measurements, staging) and [user code](studies/user-code.md) (six programs paired with their Kotlin originals).

## The model: automatic sharing

**The user never manages memory.** A value is either an immutable value that is copied, or an object that is shared. The compiler counts the references to each object and frees it when the last one goes away. Ownership and borrowing stay inside the compiler, as the analysis that removes counting; they do not appear in app code.

Why: Compose's design assumes shared ownership (the composition keeps arguments and lambdas between passes, callbacks outlive the functions that made them). Three single-owner designs each left rules for the user and moved checks to run time. Measured on the reference machine, the run-time checks cost more than counting: 3.9 ns for a guarded field access and 3.1 ns for a returned borrow, against 0.3 to 1.1 ns for a count pair. In the user-code study the model costs 3 of 940 lines against the Kotlin originals, and no memory syntax.

### What the user sees

1. **Classes are shared objects**, with Kotlin's syntax. Anyone holding one can change its `var` properties.
2. **There are no mutable value types.** A data class with only `val` properties is a value: the compiler may store it inline or box it (it boxes for now), and typed code cannot tell, since `===` and `!==` on an operand typed as such a data class (or as `String`) are errors that say to write `==` (`data-enum-sealed` D5); through `Any` or a type parameter `===` compares words, which is identity while such values are objects. A data class with a `var` is an object, as in Kotlin. A value class is its underlying value.
3. **Strings are immutable. Collections are Kotlin's:** `List`, `Map` and `Set` are read-only views of shared objects; `MutableList` and the others change in place. Changing a collection while iterating over it raises Kotlin's `ConcurrentModificationException`.
4. **Lambdas capture by sharing.** A captured `var` is shared between the lambda and its scope. `inline fun`, as in Kotlin, says a lambda parameter is called but not stored.
5. **Equality is Kotlin's:** `==` calls `equals` (generated for data classes, identity by default for classes), `===` is identity.
6. **Integers wrap on overflow**, as in Kotlin. Checked operations are in the library.
7. **No destructors in app code.** Resources are closed with `use` or in `onDispose`, as in Kotlin and Compose. The library has destructor hooks.
8. **Cycles are not collected** (the user, 2026-11-17, D-024: no collector of any kind). Counting alone does not free two objects that hold each other. The cycle Kotlin code makes most often never forms: a lambda stored in a property of the object it captures is part of that object. For the others the program writes `@Weak` on the reference that closes the cycle (`@Weak val parent: Comment?`, `@Weak { refresh() }`), and libraries break their own cycles at a lifecycle call. A development run reports every cycle when it becomes unreachable, with its path and the reference to mark; a release build runs nothing and does not free it. `WeakReference` exists as a library class, as on the JVM.
9. **Objects belong to one thread.** Asynchronous code uses coroutines on the UI thread; Kotlin's dispatchers run as one loop. Background work runs in isolates that copy or transfer their inputs and results, checked at compile time.
10. **Gone from the language:** `&T`, `&mut T`, moves, `Copy` and `Clone` markers, `.clone()`, `Heap`, `Rc`, `escaping`, function references, `mut fun`, `consuming fun`, structs with `var` fields, the field guard, the outlives rule, keepers, and the errors `E4017`, `E4022`, `E4028`, `E4037`, `E5001`, `E5003` to `E5009`.

### What the compiler does

- **Fixed conventions, nothing inferred across functions.** Parameters and receivers are borrowed; results and constructor arguments are owned. So the ABI hash still covers no body.
- **Lifetimes are fixed by the language.** A local lives to the end of its scope unless it is moved out (returned, stored, passed as an owned argument), in every build mode.
- **The count pass replaces drop elaboration in the MIR.** An owning copy of an object retains; a scope end releases. Removals, all local and linear: borrowed reads of locals, parameters and `val` paths from them; last-use moves; fusion of adjacent pairs. An argument read from a `var` property, an element or a captured cell is retained for the call. Naive insertion is the reference; every removal is checked against it by differential runs.
- **No interior pointer outlives a statement.** Reading a property copies a value or shares an object. Writes store the new value before releasing the old one. Release is iterative.
- **Objects have a 16-byte header:** a count word (with bits reserved for weak references and for sharing immutable data across threads later) and a pointer to a static type descriptor (fingerprint, size, drop, equality, hash, text, trace, and method tables for interfaces).
- **Function values stay two words** (code descriptor and environment). An environment is built in the frame and promoted to a counted object when the function value is stored.
- **Generic code is compiled once**, over a uniform 64-bit word ([D-009](../decision-log.md), [`generics.md`](generics.md)): null, a pointer to an object, or a tagged immediate carrying a 32-bit value (`Int`, `Float`, `Char`, `Boolean`, a value class over one) with its type. `Long` and `Double` are boxed in generic positions, as on the JVM. Typed code keeps primitives raw; `inline` functions are expanded at their calls, which is where collection operators specialize, as in Kotlin. Data classes are objects for now; unboxing them later is invisible.
- **The compose runtime keeps what it is given by sharing.** Skipping compares objects by identity and values and strings by `==`, as Compose's strong skipping does.
- **The allocator** is a per-thread size-class pool, done in `pool-allocator`: an allocation and its free cost 2.8 ns at the runtime's entry points against 15.5 ns for the system allocator. The 1.5 ns expected here was a list reached without a thread-local access (1.3 ns measured), which generated code holding the thread's cache can reach. Since `uniform-words` the runtime's entry points reach the program thread's cache through a static, behind one comparison of the thread register, and are leaf functions on their fast paths: 2.5 ns for 32 bytes (3.1 in the same session before); what is left is the two calls.
- **The cycle report** (development runs only; D-024) is trial deletion over candidate roots of types that can be cyclic, run between frames with a time budget, that frees nothing: it prints what it finds. Its tracer is the leak report's.

## The migration

One pipeline, additive stages first, the deletion last ([study](studies/migration.md), section 3). During stages 2 to 6 a class is lowered as today's share of a struct, so programs mixing objects with references are judged by machinery that already exists.

| Stage | Delivers |
|---|---|
| 0 | The pool allocator; spikes that retire the cycle, skipping and error-convention risks |
| 1 | Object headers and type descriptors under today's `Rc`; leak reports that name the type. **Done** by `object-headers` (2026-11-14, archived the next day): the header, the count word, `prism-object`, release through the descriptor, trace glue, the leak report with cycles, the runtime table. A share taken and dropped costs 0.6 ns (1.1 before), an object of 8 bytes made and dropped 3.3 ns (3.6 for a share before) |
| 2 | Uniform words (`Any`, boxing, the type-id registry); `class`, with generic classes and interfaces compiled once; function values that can be shared; the fixture codemod. **Opened** by `uniform-words` (2026-11-15): the word, `Any` and `Any?`, the box coercion, `is`, `as` and `as?`, the registry, box counts. A `Char` tagged, cast back and dropped costs 0.04 ns; a `Double` boxed, cast back and released 2.3 ns against a target of 2.4 (3.3 ns until the review gave the program thread's allocations and frees a path without a thread-local access, which is a call on macOS; the same change takes an object constructed and dropped from 3.3 to 2.6 ns) |
| 3 | Strings as objects; one collections runtime over words behind Kotlin's interfaces; primitive arrays; the collection operators, as `inline` functions (which land at the end of stage 2); immutable structs become data classes. **First half implemented** by `strings-as-objects` (2026-11-16, archived): a string is one word, a reference to an immutable object of the runtime's one descriptor holding its UTF-16 length and generalized UTF-8, with an index every 64 units for long text that is not ASCII; literals are static objects; every consuming use shares; `var` string properties are unguarded; strings are words, keepable composable arguments and comparable captures; Kotlin's UTF-16 semantics and `kotlin.text` by family under `/prism/text/`. Its design records the figures: the frame records held within 2% with 3 allocations per frame against 4; `s[i]` and shares in `string_timing.rs`. **Second half implemented** by `kotlin-collections` (2026-11-29): Kotlin's twelve collection interfaces live in six declaration member files (in scope without imports, D-021, ingested once per process into shared layered tables, 80 K instructions/file); `ArrayList`, `HashMap`, `LinkedHashMap`, `HashSet` and `LinkedHashSet` are shared objects written in Prism over library-only runtime `WordArray` and `IntArray`; `for` loops and `xs[i]` on `ArrayList` take inline fast paths (0 extra allocations per loop, 0.54–0.60 ns/element); all nine scalars and `String` implement `Comparable<Self>` via single-slot interface descriptors; varargs build `ArrayList`s (`EmptyList` when empty); Kotlin's collection operators (non-inline until `inline-functions`) and `/prism/text/{split,lines,to_list}` are implemented and verified across 2,000 generated programs against Kotlin 2.1.10 with 0 discrepancies; the old built-in `Type::List` machinery is deleted (-2,021 net lines). User-facing `primitive-arrays` and `inline` operators remain separate packets; post-deletion figures and open misses (resize frame +9.00 %, todo cold start 209.8 M vs 207 M, and operation targets in `collection_timing.rs`) are recorded in `kotlin-collections`'s `design.md`. |
| 4 | Compose keeps by sharing; the state library, toolkit signatures and apps ported, so gate 1 can be measured. **First part done** by `state-objects` (2026-11-20): `State<out T>`, `MutableState<T>` and `SnapshotMutableState<T>` are Kotlin's interfaces over one shared class ported from Compose's `SnapshotState.kt`, with its three mutation policies; `SnapshotStateList<T>` a class implementing `MutableList<T>`, whose `for` loops walk its `ArrayList` (`@IterationList`, the descriptor's `iteration` entry); a state is a reference that `remember`, a lambda and a property share; observation records are named by a number, so nothing counted points from a state to its readers (D-024, D-026); `@TrackCaller` on members (a hidden last argument). A state read costs 110 machine instructions (292 before), a write 475 (967); no state member is instantiated in a program |
| 5 | The count optimizer |
| 6 | Generic functions compiled once: instances, their planning and their cache are deleted (possible right after stage 3) |
| 7 | The deletion, in five steps: about 12,000 lines of Rust, two specs, twelve error codes |

The cycle collector follows the tracer of stage 1 and must be in place before gate 2 is claimed. Kotlin's spellings and the rest of the surface are a separate design, [`surface.md`](surface.md).

## Still open

- ~~Errors~~ Decided ([D-010](../decision-log.md), [study](studies/errors.md)): Kotlin's exceptions over one error-return convention for every function, an error word in a second return register tested after each call, with cleanup paths shared within a body. "May throw" is in no signature and no ABI hash.
- **The collector in release builds:** on by default is the plan; the ported apps of stage 4 decide its pacing.
- **Isolates:** the API and the compile-time rule for what may cross.

## Rejected

- **Single ownership with more fixes:** the user still writes `&`, `Rc` and `.clone()`, and the judge is 48% of checking time on UI code.
- **Checked (generational) references:** a stale reference halts a program that Kotlin would run.
- **A tracing garbage collector:** needs stack maps and safepoints in a JIT with hot reload, and gives up deterministic frames.
- **State passed to callbacks** (Elm, Xilem): not Compose's API.
- **Copy-on-write collections and mutable value types** (Swift): they bring back long accesses into objects, and with them the guard.
