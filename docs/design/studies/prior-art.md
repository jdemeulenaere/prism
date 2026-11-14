# Prior Art for the Memory Model

A study for [`../memory-model.md`](../memory-model.md), written 2026-11-14. It tests the "automatic sharing" hypothesis against what other languages measured and regretted, and looks for what would make it fail in production.

How to read it: every factual claim carries a link (defined at the end). A sentence that starts with "Inference:" is my conclusion, not a source's. Limits: nothing here was measured on Prism; JetBrains' blog refuses automated fetches, so its two posts are quoted from search-engine excerpts; Lobster's and Vale's figures are their authors' own.

## Verdict in brief

**Confirmed with changes.** The languages that set out to read like a garbage-collected language without a tracing collector (Swift, Nim, Koka, Lean, Lobster) converged on this design: counts inserted by the compiler and removed by ownership analysis. The two things the hypothesis adds to Swift's version, non-atomic counts and no interior pointers, remove Swift's two largest measured costs. The changes (full list in [the verdict](#a-verdict)):

1. Plan for cycle collection from the start; build its tracer first as the leak reporter.
2. Fix lifetimes in the language: a local lives to the end of its scope unless moved.
3. Fix parameter conventions; infer nothing about a signature from a body.
4. Do not promise free calls: arguments read from `var` fields and collections must be counted.
5. No destructors in app code at first.
6. One error-return convention for every function, and measure it before committing to exceptions.
7. Wrap on overflow, and drop mutable value types from app code.
8. Reserve header bits for sharing immutable data between threads later.

## 1. Swift

**What it does.** Parameters are borrowed ("guaranteed") by default and results are owned; initializers and setters take owned arguments because they usually store them ([SE-0377]). The default was owned until 2018. Switching it, with no new analysis, improved benchmarks on average and cut code size by up to 5% in preliminary measurements ([Eckstein 2018]). The optimizer can change conventions only for functions internal to a module, because a public signature is ABI ([Eckstein 2018]); specialization and devirtualization also need the body to be visible in the module ([Swift tips]). So across modules the win comes from the convention, not from analysis.

**Measured costs.**
- Counts are atomic. Client programs spent 42% of their run time in count operations (servers 15%); an increment took 13.84 ns atomic and 5.77 ns non-atomic; over 99% of objects in client programs were touched by one thread; making the owner thread's updates non-atomic cut client run time by 22.5% ([BRC]).
- Exclusivity is checked statically for locals, `inout` arguments and value-type properties, and dynamically for class properties, globals, static properties and variables captured by escaping closures ([Ownership manifesto], [Swift 5 exclusivity]). Turning the dynamic checks on in release builds slowed one microbenchmark of 656 by 840% and several by more than 10%, because each class property access became a runtime call ([Exclusivity in release]).
- Inference: Prism's field guard is this mechanism, with this cost profile. Swift skips the bookkeeping when an access is "instantaneous", such as a read that copies the value out ([Ownership manifesto]). The hypothesis makes every access to an object instantaneous, which is why the guard can go. It stays true only without mutable value types (section 12).

**Pitfalls.**
- Lifetimes. The optimizer was free to shorten object lifetimes, so each improvement risked breaking working code, and debug and release builds behaved differently. The fix the team chose was to anchor locals to their scope ([Groff 2022]).
- Cycles. A closure stored in an object and capturing that object leaks; the language teaches capture lists and `weak` for it ([Swift ARC chapter]). Facebook found "plenty of retain cycles" and built a run-time detector ([Facebook 2016]). A current form is a stored `Task` that captures `self` ([Task capture thread]). Inference: SwiftUI views are structs, so view code rarely makes cycles and model classes do; Compose will be the same.
- Copy-on-write. Every mutation tests uniqueness, and a second reference turns each element write into a full copy; property wrappers did this silently ([Wrapper copies]). A struct pays one count per reference it holds on every copy ([Swift tips]), twice a class's cost in the two-reference example of [WWDC16 416] (as notes of the session report it).
- Destruction. Releasing a 500,000-node list overflows the stack ([SR-5145]). An object that escapes its own `deinit` is a fatal error ([Swift deinit check]).
- Noncopyable types arrived in 2023 and could not at first be used with generics or protocols ([SE-0390]).

**What the core team says.** ARC optimization copied Objective-C's optimizer and "should've arguably been ownership-based from the start"; it has since moved to an ownership-based representation, but code that relies on extended lifetimes still limits it; the generics runtime (unique metadata records, witness tables) costs code size and could be done much better ([Groff 2024]). Lattner called ARC "not a very controllable model": when the optimizer leaves a count in a hot loop there is "nothing that you can really do" ([Lattner 2017]).

**Prism.** Copy the fixed convention (borrowed parameters, owned constructor and setter arguments) and scope-anchored lifetimes. Avoid copy-on-write collections, dynamic exclusivity, atomic counts and any optimization that changes when an object dies. Inference: store an immutable value inline only when it is small and holds at most one counted reference; box the rest. The hypothesis already leaves the representation to the compiler.

## 2. Nim (ARC and ORC)

**What it does.** ARC is counting with destructors and move semantics on a shared heap. Counts are not atomic; threads exchange whole isolated subgraphs ([Nim mm], [Nim ARC]). The analysis is per routine: the last read of a variable becomes a move, a copy whose source and destination are not mutated afterwards becomes an alias ("cursor inference"), and locals are destroyed at scope exit. A `lent T` result is a borrowed pointer proven not to outlive its origin. The analysis is "only concerned with local variables", and the inference of `sink` (owned) parameters is opt-in and undocumented ([Nim destructors]).

ORC adds a trial-deletion collector after Bacon and Rajan ([orc.nim]). The compiler registers cycle candidates only for types that can be cyclic, registration is O(1), and `.acyclic` exempts a type ([Nim ORC]). A collection runs when the candidate buffer passes a threshold that shrinks by a third after a productive run (at least half of the touched objects freed) and grows by half otherwise; cells that survive three trial deletions are skipped for a while ([orc.nim]).

**Measured costs.** On a server benchmark with 135 MB live, ORC's worst latency was 1.10 ms against 46.41 ms for mark-and-sweep, at 12% lower throughput and less than half the memory. The authors say it does not model real workloads, and that the collector's overhead "can be measurable in practice" ([Nim ORC]). I found no independent production measurement.

**Pitfalls.** Nim's own async library creates cycles and "leaks memory with `--mm:arc`" ([Nim mm]). ORC became the default in Nim 2.0 ([Nim 2.0]).

**Prism.** Copy the per-routine rules, scope-exit destruction, the static acyclic-type filter and O(1) candidate registration. Inference: Nim is the language closest to the hypothesis, and it could not stay on `weak` once closures and async code arrived.

## 3. Koka and Lean 4 (Perceus)

**What they do.** Perceus inserts precise counts: the callee consumes its owned parameters, and a value is duplicated as late and dropped as early as possible, so that only live data is retained. Drop specialization inlines the drop of a known constructor, and reuse analysis updates a unique object in place ([Perceus]). Lean adds borrowed parameters with an inference: a parameter is owned if it is reused or passed to an owned parameter; borrowing blocks reuse and can break tail calls ([Lean beans]). Objects start thread-local. An explicit operation marks an object graph as shared once, and only marked objects take atomic updates ([Perceus]).

**Measured costs.** On allocation-heavy functional benchmarks Koka is within 10% of C++ `std::map` for tree insertion ([Perceus]). These programs are unlike UI code.

**Pitfalls.** No cycle collection. The paper accepts that because only explicit mutable references can form a cycle in Koka and they "are not often used" ([Perceus]). Inference: Kotlin is the opposite; any `var` property can close a cycle.

**Prism.** Cheap, linear and per function: count insertion with last-use moves, and fusion of adjacent duplicate and drop pairs. Drop specialization is cheap but only pays under `when` over data classes. Skip reuse analysis: it serves functional updates, not Compose-style code. Inference: reject Lean's parameter inference. A parameter's convention would depend on bodies, its own and its callees', which the ABI-hash invariant forbids. Keep Lean's shared mark as the way to share immutable data across threads later (section 7).

## 4. Lobster

**What it does.** Ownership analysis runs inside type checking. Each allocation has one owner and other uses are borrows with no count. When a borrowed variable's source is reassigned, the borrower is made an owner instead of raising an error. Functions are specialized per call site by the ownership of their arguments, except large or dynamically dispatched ones; results are always owned ([Lobster]).

**Measured costs.** The author reports "around 95%" of count operations removed ([Lobster]). There is no published method, and I found no independent measurement.

**Pitfalls.** Some ownership errors still reach the user (`cannot modify x while y borrows it`). Cycles are not collected, only reported at exit. Inline structs are immutable ([Lobster]).

**Prism.** Copy the retroactive owner (count instead of rejecting) and the exit report. Inference: do not plan on 95%. It rests on per-call-site specialization, which costs compile time and code size and cannot cross a file boundary, and on a style where most values are locals.

## 5. Kotlin/Native

**What it did.** The first memory manager used deferred reference counting with a trial-deletion cycle collector, chosen "for its simplicity" ([K/N 2021]). Objects belonged to one thread unless frozen; the old API surface shows the price: `freeze()`, `InvalidMutabilityException`, `@SharedImmutable`, `DetachedObjectGraph`, `WorkerBoundReference` ([K/N migration]).

**Why it was replaced.** The collector did not follow the atomic references that shared state went through, so those cycles leaked ([K/N 2020], [K/N migration]). JetBrains argued that counting collectors "are not inherently pause-less", have lower throughput, and that tracing collectors are easier to adapt to multi-threaded programs ([K/N 2021]). The replacement is a concurrent mark-and-sweep collector with no generations ([K/N memory]). Counting still hurts at the Swift boundary: a cycle with one Objective-C object in it can never be reclaimed ([K/N ARC]).

**Prism.** Inference: Kotlin/Native failed on thread confinement more than on counting, and for a reason Prism lacks: it had to run existing Kotlin libraries written for shared memory, and freezing surfaced as a run-time exception far from its cause. Three lessons transfer. Confinement must be a compile-time rule about what a background task may take, never a run-time exception. The collector must see every kind of reference. And two memory models must not coexist for long; both were supported side by side during the transition ([K/N 2021]).

## 6. Vale, regions and arenas

**What they do.** In Vale every allocation has a generation, every reference remembers it, and a dereference compares them; a mismatch halts the program ([Vale]).

**Measured costs.** On one benchmark, 10.84% over unchecked code, against 25.29% for unoptimized counting ([Vale]). Regions are meant to remove most checks; the author's own survey calls a garbage collector "the easiest" for users ([Vale survey]).

**Pitfalls.** Inference: one owner still decides when an object dies, so code that Kotlin would run halts on a stale reference, which gate 2 rules out. Arenas tie lifetimes to a scope. That suits a frame's temporaries, not a composition that keeps values across frames.

**Prism.** Do not adopt it as the model. Inference: a generation is a cheap way to build weak references (pointer plus generation, no side table). Unmeasured.

## 7. Concurrency over thread-confined objects

**What they do.** Dart isolates share no mutable state. A message is copied, immutable objects such as strings are passed by reference, and an isolate that exits hands its result over without a copy. `Isolate.run` is the standard way to do background work, and the rule is to use it when a computation does not fit between two frames. Background isolates cannot touch the UI or the asset bundle ([Flutter isolates], [Dart concurrency]). JavaScript workers copy messages by structured clone, or transfer a buffer and detach the sender's handle ([MDN transfer]).

**Pitfalls.** The Dart team's shared-memory proposal lists what isolates cost: native APIs bound to a thread (the UI thread) cannot call into Dart synchronously, copies are linear in the data, and global state silently differs per isolate. It proposes sharing deeply immutable data first ([Dart shared memory]). Kotlin/Native abandoned confinement (section 5). Inference: both systems that started confined are moving toward sharing.

**Prism.** Inference: confinement is enough for UI apps, as Flutter shows, because most work is asynchronous I/O on the UI thread and the rest is "decode in the background, send the result". Copy `Isolate.run`: the task takes copied or transferred inputs and returns a transferred result; a graph whose counts show no outside reference can move without a copy. Plan the retreat now: keep header bits for a "shared immutable" state with atomic counts, as Lean does, so that strings and immutable data can later cross without copying.

## 8. Incremental cycle collection

**What they do.** Bacon, Rajan and colleagues: when a count is decremented to a value above zero, the object is recorded as a possible cycle root. Roots are later trial-deleted in passes linear in the graph they reach, and classes that are statically acyclic are skipped ([Recycler]). PHP runs this when a buffer of 10,000 roots fills ([PHP GC]). CPython pairs counts with a generational cycle detector ([CPython GC]). Firefox uses the algorithm for its reference-counted C++ objects ([Firefox CC source]).

**Measured costs.** The Recycler ran at about 90% of a mark-and-sweep collector's speed when resources were tight, with a worst pause of 2.6 ms given a spare processor ([Recycler]). PHP measured about 7% on a script built to make cycles and nothing on ordinary scripts ([PHP GC]). Nim is in section 2.

**Pitfalls.** Pacing. CPython 3.14 shipped an incremental collector and reverted it in 3.14.5 after production reports of memory pressure: pauses were shorter but garbage accumulated ([Python revert]). Firefox's collector "can cause unpleasant pause times, especially when things get leaky", and needed scheduling and incremental work ([Firefox CC]).

**Is `weak` plus a leak report enough?** Against: Swift and Objective-C are the only mainstream counted languages without a collector, and their apps need dedicated leak tooling ([Facebook 2016]); PHP, Python, Nim, Firefox and Kotlin/Native all shipped collectors. For: iOS apps do ship this way, and Lobster and Koka find cycles rare in their styles. Inference: Compose itself makes few cycles, since lambdas and state flow down and the composition owns them. Kotlin model and asynchronous code will make them: a callback stored in the object it captures, a parent pointer, a job stored in the object its coroutine uses. A port that leaks until the developer adds weak references fails gate 1 even when gate 2's report fires.

**Prism.** Build the tracer first, as the development-mode leak report: it needs each type descriptor, closure environments included, to enumerate its references. Then decide from the ported apps whether release builds free what it finds. Run it between frames with a time budget, on candidates of types that can be cyclic. Inference: the static filter will be weaker than Nim's, because most Kotlin classes hold a field of interface or function type.

## 9. Generic code sharing

**What they do.** .NET compiles one body for all reference-type instantiations and one per value type; shared code reads exact types from a lazily filled dictionary. The goals are less code and less JIT time ([.NET shared generics]). Go 1.18 compiles one body per memory shape plus a dictionary, and all pointers share a shape ([Go generics]). Swift's unspecialized generics pass tables with size, copy and destroy operations, and specialize only where the body is visible ([Hume 2019], [Swift tips]). Rust and C++ instantiate everything, in every crate that uses an instantiation ([PingCAP]).

**Measured costs.** Go: a method call on a type parameter went through the dictionary, 7.18 µs against 5.06 µs for a hand-written instance, and 17.6 µs when an interface was passed ([Go generics]). Rust: the accepted view is "somewhat faster generic code while taking somewhat longer to compile"; the source gives no figure ([PingCAP]). Swift: section 1.

**Prism.** The hypothesis's plan, one instance per value layout and one for all object types, is .NET's, and it is right for build time. Inference: Go's slowdown came from dispatching through a dictionary. Prism can dispatch through the object's own type descriptor, as the JVM does under Kotlin's erased generics ([Kotlin generics]), so shared instances need no dictionary unless Prism promises a reified `T`. Keep one instance per layout for inline values.

## 10. Errors

**What they do.** Kotlin's exceptions are all unchecked, so any call may throw ([Kotlin exceptions]). Swift lets only `throws` functions throw and marks each call with `try`. Its rationale rejects "any call can throw" because that can "impose a serious code-size penalty", and calls table-based "zero-cost" unwinding "something of a misnomer" ([Swift errors]). The error comes back in a register that the caller tests ([swifterror]). Untyped errors are boxed; typed throws avoid the box but tie the ABI to the error type ([SE-0413]). Zig returns errors as values and `try` is a return ([Zig]); Go returns error values and keeps panics for exceptional cases ([Go FAQ]).

**Counting plus exceptions.** Objective-C ARC is the closest precedent, and by default it leaks when an exception unwinds, because safe cleanup "would impose severe runtime and code size penalties" ([Clang ARC]).

**Cranelift today.** `try_call` and `try_call_indirect` exist, including in the 0.136.2 release this repository pins (checked in the crate source; see [Cranelift exception tables]). Handlers are ordinary blocks. Every `try_call` clobbers all registers, so live values are spilled around it. The embedder brings its own unwinder, and cleanup code is the frontend's to generate ([Fallin 2025]).

**Cost when any call may throw.** Inference: every call needs an exceptional edge to code that releases the live counted locals. With error returns that is a test and a branch per call. With `try_call` there is no test, but values are spilled around every call, and an unwinder has to keep working through hot reload and ahead-of-time builds. Either way blocks grow with call sites unless cleanup is shared.

**Prism.** Use one calling convention for every function: an error slot in a fixed register that the caller tests, as Swift does for its throwing functions. Since every function has the slot, "may throw" is not a property of a signature and cannot enter the ABI hash. Emit one cleanup path per scope from the existing drop elaboration, shared by all its exceptional edges. Skip the test only for callees known within the same file not to throw. Then measure: a `compile_timing` shape, and code size on the reference apps with and without the edges. Objective-C's answer, leaking on unwind, is the cheap variant, but it fails gate 2.

## 11. Integer overflow

**What they do.** Kotlin's specification leaves the result of overflow "unspecified" and lets the platform define it ([Kotlin spec]); in practice it wraps, and Kotlin's own tests assert that `Int.MAX_VALUE + 1` is `Int.MIN_VALUE` ([Kotlin tests]). Swift traps and offers `&+` to wrap ([Swift overflow]). Rust panics in debug builds and wraps in release builds, because dynamic detection "can be costly" ([Rust RFC 560]).

**Measured costs.** About 1% on bzip2 with trapping checks, but 4 to 6 times on simple loops where the checks block vectorization ([Luu]).

**Production experience.** Android enabled overflow traps in its media libraries for security, then had to cut the overhead and handle "benign" overflows that now aborted ([Android UBSan], [Android 2018]).

**Prism.** Wrap. Inference: in a bounds-checked language overflow is not a memory-safety matter. Kotlin and Java code relies on wrapping (`String.hashCode` is defined by overflowing `int` arithmetic, [Java String]), so a trap breaks ports at run time with an error outside Kotlin's set. Wrapping is also the cheapest to compile, with no extra block per operation. Offer checked operations in the library.

## 12. Mutable value types

**What they do.** Swift structs are mutated in place through `mutating` methods and `inout`, which is what requires the exclusivity law of section 1 ([Ownership manifesto]). C# allows mutable structs and its guidelines forbid defining them: a getter returns a copy and "developers might not be aware that they are mutating the copy" ([.NET structs]). Kotlin's value classes are immutable and have no identity, so that the compiler may choose the representation; the design rejects Swift's `mutating` and sketches `copy var`, where `state.x = v` means `state = state.copy(x = v)` ([Kotlin value classes]). Java's value objects (JEP 401, integrated as a preview in JDK 28) have no identity and only final fields ([JEP 401 news]). Strict mutable value semantics, Hylo's model, makes references second-class, so "variables can never share mutable state" ([MVS paper]). Inference: that is the opposite of what Compose needs.

**Prism.** Do not expose mutable value types to app code. Inference: they are the one feature that would bring back long accesses into objects, and with them the field guard or `inout`. Kotlin and Java both declined them, so a Kotlin developer expects nothing here. If updating a value held in a `var` in place is wanted later, Kotlin's `copy` sugar needs no new semantics.

## (a) Verdict

**Confirmed with changes.** No surveyed design is better for Prism's gates. A tracing collector is simplest for users and is what Kotlin/Native chose. It needs stack maps and safepoints in a JIT with hot reload, and gives up the frame gates' predictability. Checked references move errors to run time. Single ownership is what the measurements in `memory-model.md` already argue against.

The changes:

1. **Cycles.** Build the tracer now, as the leak report, and expect to turn it into a collector. Spell weak references as a library class, as the JVM does ([WeakReference]), not as a keyword.
2. **Lifetimes.** A named local lives until its scope ends unless it is moved out (returned, stored, passed as an owned argument). Nothing else shortens it, in any build mode.
3. **Conventions.** Borrowed parameters; owned constructor and setter arguments; owned results. No inference across functions.
4. **Honest call costs.** "No count change at calls" holds for locals, parameters and `val` paths from them. An argument read from a `var` field, a collection or a captured variable needs a count for the call, because the callee can reach a write that frees it. Inference: UI code passes such arguments constantly; base the cost estimate on that.
5. **Destructors.** None in app code at first. Kotlin has none: resources are closed with `use` ([Kotlin use]) or in `onDispose` ([Compose effects]). Keep hooks for the library, run after the write that triggered them, iteratively, never resurrecting.
6. **Errors.** One error-return convention, shared cleanup paths, and a measurement before the decision.
7. **Overflow wraps; mutable value types leave app code.**
8. **Representation.** Box immutable data that is large or holds several counted references. Reserve header bits for a shared-immutable state.

## (b) The five biggest production risks

1. **Leaks in ported model and asynchronous code.** Section 8. Mitigation: the tracer first, a collector switch ready, and porting tests that include models with callbacks and stored jobs.
2. **Count traffic on cold data.** At about 1 ns per update (`memory-model.md`'s figure), a 4 ms frame has room for millions of updates, so ordinary frames are safe. Inference: the danger is a count update that misses the cache, since it writes to an object the code only reads, in loops over many objects: layout, drawing, the 10,000-item scroll. Mitigation: borrow along `val` paths in traversals, keep release out of line with an inlined fast path, and measure the two list gates before and after.
3. **Thread confinement against Kotlin habits and platform threads.** Switching dispatcher with `withContext`, capturing anything, is everyday Kotlin ([Kotlin dispatchers]), and Dart and Kotlin/Native both retreated from confinement. Mitigation: a compile-time rule with an error a Kotlin developer understands, copy or transfer at the boundary, platform callbacks marshalled to the UI loop, and the reserved header state.
4. **Exceptions multiplied by counts.** Cleanup at every call may cost code size and build time; Objective-C chose to leak instead. Mitigation: section 10, and the measurement before committing.
5. **Destruction hazards.** A release that runs code while the runtime is mid-update (CPython's rule is to store the new value before releasing the old, [Python refcounting]); stack overflow on long chains ([SR-5145]); a freeze when a large graph dies at once ([Apple dealloc freeze]). Mitigation: store-then-release in generated code and runtime, iterative release with a per-frame budget, no app destructors.

## (c) Answers to the twelve questions

1. **Mutable value types.** Drop them from the app-facing language; allow them inside the library only while the migration needs them. Confidence: high.
2. **Collections.** Kotlin's shared mutable collections with read-only interfaces; not copy-on-write. An iterator holds its list and checks a modification count, raising Kotlin's `ConcurrentModificationException` ([Java CME]). Confidence: high.
3. **Captured `var` locals.** Box a local only when a lambda that escapes captures it and it is assigned after the capture; otherwise capture by value. Lambdas passed to inline functions are inlined and need no closure ([Kotlin inline]). Kotlin on the JVM uses such cells for captured variables ([Kotlin Ref]). Cost: one allocation per boxed variable per scope entry; the decision is per function and linear. Confidence: high.
4. **Cycles.** Rare in composables, likely in models and asynchronous code. `weak` plus a report is not enough for gate 1. I expect a collector to be needed. Confidence: medium (about 65%).
5. **Threads and asynchronous code.** Coroutines on the UI thread; background tasks with copied or transferred data. Enough for a first release (medium-high); enough in the long run (about even), hence the reserved header state.
6. **Integer overflow.** Wrap. Confidence: high.
7. **Destruction.** Locals in reverse declaration order at scope exit, as in Rust ([Rust destructors]); an object's hook, then its fields in declaration order; always after the triggering write; iteratively. A hook that lets its object escape is a library bug, checked in debug builds as Swift does ([Swift deinit check]). In a cycle, hooks run when the collector frees it, each once ([PEP 442]). Confidence: medium.
8. **How much analysis.** Borrowed parameters (no analysis), last-use moves (one liveness pass), borrows along `val` paths from a held base, and fusion of adjacent pairs within a block. Not at first: loop hoisting, uniqueness and reuse, inference across functions, specialization per call site. Confidence: high for the list, medium for how much it removes.
9. **Equality.** Kotlin's: `==` calls `equals`, generated for data classes and identity by default for classes; `===` is identity ([Kotlin equality]). This matches Compose's strong skipping, which compares unstable parameters by identity and stable ones by `equals` ([Strong skipping]). Define `===` on an immutable value as `==`. Confidence: high.
10. **Interfaces and dynamic dispatch.** Needed, and no obstacle in prior art: the type descriptor in the header carries the method tables, and that is also what lets generic code share one instance (section 9). Confidence: high.
11. **Errors.** Section 10. The uniform convention keeps "may throw" out of the ABI hash; the cost is a test per call plus shared cleanup, unmeasured. Confidence: medium.
12. **The migration.** The compiler-migration study answers this. Prior art adds one point. Inference: do not keep two models alive. Kotlin/Native carried both through its transition, and Swift's optimizer is still limited by code written against the old behaviour ([Groff 2024]).

## Sources

[SE-0377]: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0377-parameter-ownership-modifiers.md
[Eckstein 2018]: https://forums.swift.org/t/proposal-to-change-the-default-ownership-for-passing-parameters/10261
[Swift tips]: https://github.com/swiftlang/swift/blob/main/docs/OptimizationTips.rst
[BRC]: https://iacoma.cs.uiuc.edu/iacoma-papers/pact18.pdf
[Ownership manifesto]: https://github.com/swiftlang/swift/blob/main/docs/OwnershipManifesto.md
[Swift 5 exclusivity]: https://www.swift.org/blog/swift-5-exclusivity/
[Exclusivity in release]: https://forums.swift.org/t/enabling-run-time-exclusivity-checking-in-release-mode/17626
[Groff 2022]: https://forums.swift.org/t/a-roadmap-for-improving-swift-performance-predictability-arc-improvements-and-ownership-control/54206
[Swift ARC chapter]: https://docs.swift.org/swift-book/documentation/the-swift-programming-language/automaticreferencecounting/
[Facebook 2016]: https://engineering.fb.com/2016/04/13/ios/automatic-memory-leak-detection-on-ios/
[Task capture thread]: https://forums.swift.org/t/capturing-self-inside-a-task-launched-from-an-mainactor-method-can-cause-retain-cycles-or-threading-issues/83210
[Wrapper copies]: https://forums.swift.org/t/property-wrapper-causing-excessive-array-copying/30637
[WWDC16 416]: https://developer.apple.com/videos/play/wwdc2016/416/
[SR-5145]: https://bugs.swift.org/browse/SR-5145
[Swift deinit check]: https://developer.apple.com/forums/thread/748762
[SE-0390]: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0390-noncopyable-structs-and-enums.md
[Groff 2024]: https://forums.swift.org/t/10-years-on-what-would-you-change-about-swift/71716/42
[Lattner 2017]: https://atp.fm/205-chris-lattner-interview-transcript
[Nim mm]: https://nim-lang.org/docs/mm.html
[Nim ARC]: https://nim-lang.org/blog/2020/10/15/introduction-to-arc-orc-in-nim.html
[Nim destructors]: https://nim-lang.org/docs/destructors.html
[Nim ORC]: https://nim-lang.org/blog/2020/12/08/introducing-orc.html
[orc.nim]: https://github.com/nim-lang/Nim/blob/devel/lib/system/orc.nim
[Nim 2.0]: https://nim-lang.org/blog/2023/08/01/nim-v20-released.html
[Perceus]: https://www.microsoft.com/en-us/research/wp-content/uploads/2020/11/perceus-tr-v4.pdf
[Lean beans]: https://arxiv.org/abs/1908.05647
[Lobster]: https://aardappel.github.io/lobster/memory_management.html
[K/N 2020]: https://blog.jetbrains.com/kotlin/2020/07/kotlin-native-memory-management-roadmap/
[K/N 2021]: https://blog.jetbrains.com/kotlin/2021/05/kotlin-native-memory-management-update/
[K/N migration]: https://kotlinlang.org/docs/native-migration-guide.html
[K/N memory]: https://kotlinlang.org/docs/native-memory-manager.html
[K/N ARC]: https://kotlinlang.org/docs/native-arc-integration.html
[Vale]: https://verdagon.dev/blog/generational-references
[Vale survey]: https://verdagon.dev/grimoire/grimoire
[Flutter isolates]: https://docs.flutter.dev/perf/isolates
[Dart concurrency]: https://dart.dev/language/concurrency
[MDN transfer]: https://developer.mozilla.org/en-US/docs/Web/API/Web_Workers_API/Transferable_objects
[Dart shared memory]: https://github.com/dart-lang/language/blob/main/working/333%20-%20shared%20memory%20multithreading/proposal.md
[Recycler]: https://sites.cs.ucsb.edu/~ckrintz/racelab/gc/papers/bacon-concurrent.pdf
[PHP GC]: https://www.php.net/manual/en/features.gc.performance-considerations.php
[CPython GC]: https://github.com/python/cpython/blob/main/InternalDocs/garbage_collector.md
[Python revert]: https://discuss.python.org/t/reverting-the-incremental-gc-in-python-3-14-and-3-15/107014
[Firefox CC]: https://wiki.mozilla.org/CC_perf_improvements
[Firefox CC source]: https://searchfox.org/mozilla-central/source/xpcom/base/nsCycleCollector.cpp
[Apple dealloc freeze]: https://developer.apple.com/forums/thread/693834
[.NET shared generics]: https://github.com/dotnet/runtime/blob/main/docs/design/coreclr/botr/shared-generics.md
[Go generics]: https://planetscale.com/blog/generics-can-make-your-go-code-slower
[Hume 2019]: https://thume.ca/2019/07/14/a-tour-of-metaprogramming-models-for-generics/
[PingCAP]: https://www.pingcap.com/blog/generics-and-compile-time-in-rust/
[Kotlin generics]: https://kotlinlang.org/docs/generics.html#type-erasure
[Kotlin exceptions]: https://kotlinlang.org/docs/exceptions.html
[Swift errors]: https://github.com/swiftlang/swift/blob/main/docs/ErrorHandlingRationale.md
[SE-0413]: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0413-typed-throws.md
[Zig]: https://ziglang.org/learn/overview/
[Go FAQ]: https://go.dev/doc/faq#exceptions
[Clang ARC]: https://clang.llvm.org/docs/AutomaticReferenceCounting.html#exceptions
[Cranelift exception tables]: https://docs.wasmtime.dev/api/src/cranelift_codegen/ir/exception_table.rs.html
[Fallin 2025]: https://cfallin.org/blog/2025/11/06/exceptions/
[swifterror]: https://reviews.llvm.org/D18092
[Kotlin spec]: https://kotlinlang.org/spec/built-in-types-and-their-semantics.html
[Kotlin tests]: https://sources.debian.org/src/kotlin/1.3.31%2Bds1-1/libraries/stdlib/test/numbers/NumbersTest.kt
[Swift overflow]: https://github.com/swiftlang/swift-book/blob/main/TSPL.docc/LanguageGuide/AdvancedOperators.md
[Rust RFC 560]: https://rust-lang.github.io/rfcs/0560-integer-overflow.html
[Luu]: https://danluu.com/integer-overflow/
[Android UBSan]: https://source.android.com/docs/security/test/ubsan
[Android 2018]: https://security.googleblog.com/2018/06/compiler-based-security-mitigations-in.html
[Java String]: https://docs.oracle.com/javase/8/docs/api/java/lang/String.html#hashCode--
[.NET structs]: https://learn.microsoft.com/en-us/dotnet/standard/design-guidelines/struct
[Kotlin value classes]: https://github.com/Kotlin/KEEP/blob/master/notes/value-classes.md
[JEP 401 news]: https://www.infoq.com/news/2026/08/jep401-value-objects-preview
[MVS paper]: https://www.jot.fm/issues/issue_2022_02/article2.pdf
[WeakReference]: https://docs.oracle.com/javase/8/docs/api/java/lang/ref/WeakReference.html
[Python refcounting]: https://docs.python.org/3/c-api/refcounting.html
[Java CME]: https://docs.oracle.com/javase/8/docs/api/java/util/ConcurrentModificationException.html
[Kotlin inline]: https://kotlinlang.org/docs/inline-functions.html
[Kotlin use]: https://kotlinlang.org/api/core/kotlin-stdlib/kotlin.io/use.html
[Compose effects]: https://developer.android.com/develop/ui/compose/side-effects
[Kotlin dispatchers]: https://kotlinlang.org/docs/coroutine-context-and-dispatchers.html
[Kotlin Ref]: https://github.com/JetBrains/kotlin/blob/master/libraries/stdlib/jvm/runtime/kotlin/jvm/internal/Ref.java
[Rust destructors]: https://doc.rust-lang.org/reference/destructors.html
[PEP 442]: https://peps.python.org/pep-0442/
[Kotlin equality]: https://kotlinlang.org/docs/equality.html
[Strong skipping]: https://developer.android.com/develop/ui/compose/performance/stability/strongskipping
