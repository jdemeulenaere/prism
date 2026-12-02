# Decision Log

Major decisions by the owner (see [`north-star.md`](north-star.md)): those that change what users write, or that would be hard to reverse. One entry each: the decision, why, what was rejected, and what evidence would reverse it. Smaller decisions live in each change's `design.md` and are promoted to the spec's rationale when the change is archived.

Newest first.

## D-032 (2026-12-02): Live development cycle reporting with zero flag-off cost (D-024)

Decided, built, adversarially reviewed across 5 rounds (3 in Groups 1–3 + 2 in Groups 4–5), and archived by `cycle-reports` (`72347ed4`); delivers the development-time reporting half of D-024 (no cycle collector, Gate 2).

- **Read-only linear side-table analysis (D1)**: `prism-runtime/src/object.rs` snapshots live tracked objects as lightweight `Copy` `LiveObject` entries, computes inside reference counts via `FastTraceCtx` (writing **zero** count words and freeing **nothing**), treats any object with `refcount > inside_count` as an outside root, and expands part-closure shortcut edges (`via_part`) on demand for cycle paths, member/byte counts, and `'@Weak { ... }'` help without adding false SCC edges. Count-word bits 4–7 remain permanently reserved.
- **Enabled by default in `--watch`, zero cost when off (D2, D5)**: measured `--watch` registry overhead on `todo/large` (~111k objects) at **+7.18%..+7.53%** first frame and **+0.001%..+0.65%** steady-state (under D5's 10% threshold), so cycle reporting is on by default in `prism run --watch` and `--check-allocations`. Normal runs without `--watch` or `--check-allocations` emit zero `TraceFieldTable` data (`FIELD_NAMES_FLAG` isolated in cache via `FORMAT_VERSION = 21`) and execute **+0 extra instructions** on releases, allocations, frees, and frames.
- **Idle, doubling, on-demand, and exit triggers on the program thread (D2, D3, D4)**: in `--watch` and checked app runs (`prism-ui` & `prism-desktop`), `report_new_cycles()` runs strictly on the program thread at a quiescent boundary while `CompiledProgram` is alive: once 500 ms after any object or UI/reload activity (`record_object_activity()`), **0 passes / 0 wakeups** without activity in between, on demand via `cycles`, at exit (including `exitProcess`), and on live-object doubling in non-UI runs. Reports print each cycle once with `.property` names (`TraceFieldTable`) and `= help:` naming the last nullable class/interface property in the visible path or `'@Weak { ... }'` (`docs/guide/cycles.md`).
- **Verified**: D1 pass on 111k live objects **34.4–41.9 ns/obj** clean / **35.3–37.1 ns/obj** with cycle (bound 50 ns/obj); flag-off `app_frame_timing` 8/8 alloc records equal & 14/14 latency targets met; 0 `compile_timing` instruction misses; all 3 study cycle shapes + cleared controls passing `PRISM_COUNTS_SAMPLE=all PRISM_INJECT=all` (6,962 tests passing).

Rejected: incremental Bacon-Rajan release-path candidate recording (puts a branch on every release); writing counts during trial deletion; freeing cycles; running off-thread cycle scans concurrently with Prism code.

Would reverse default-on in `--watch`: real apps showing >10% frame overhead from live-object registration (switches to opt-in flag cleanly).

## D-031 (2026-12-01): Kotlin property delegation (`by`), static `KProperty`, Compose state delegates, and `lazy`

Decided, built, adversarially reviewed across 4 rounds, and archived by `property-delegation` (`8dcaf144`); recorded because `by` changes how users declare state and lazy properties across every Compose screen and model class (Gate 1).

- **Locals and class/`enum class` properties with single resolution at `by` (D1, D2)**: `val`/`var name: T by expression` (optional type on locals and non-exported class properties; visibility-only `private set` supported; `by` kept as a soft keyword) evaluates the delegate once into a hidden local or hidden stored `val` property `<name>#delegate` in declaration order, synthesizing normal getter/setter bodies (`getValue(this, prop)`/`setValue(this, prop, value)`) so cross-file access, `open`/`override`, `E4042`/`UninitializedPropertyAccessException` early reads, `E4043`, and hot reload work without ABI format changes. `getValue`/`setValue` resolve once at `by` (member first, then file extensions, then imports); unsupported `by` forms (class delegation, top-level, extension, constructor, interface, custom `get()`/`set()`) stay `E2001`.
- **No smart casts; closures & objects capture the hidden delegate (D3)**: delegated locals and properties never narrow (`E4006`/`E4002`), and lambdas, object expressions, and SAM conversions capture the hidden delegate rather than allocating a cell (`E4028` never fires for shareable/`Copy` delegates).
- **Zero-allocation static `KProperty<*>` (D4)**: `/prism/core/k_property` declares `public interface KProperty<out V> { public val name: String }`, backed by `prism_rt_kproperty_descriptor` (`KPROPERTY_INTERFACE_ID`) and one 24-byte static object per delegated declaration (`STATIC_COUNT_WORD`, descriptor, static name string) passed by address with zero heap allocation even without importing `/prism/core/k_property`.
- **Compose state delegates & `/prism/core/lazy` (D5)**: `library/prism/compose/runtime/state.prism` defines Compose's `State<T>.getValue` and `@TrackCaller MutableState<T>.setValue` verbatim; `/prism/core/lazy.prism` provides single-threaded `Lazy<out T>`, `lazy { }` (caches `null`, clears `initializer` on first read so captures release immediately, retries on throw), and `Lazy<T>.getValue`. `examples/apps/{counter,todo}` and `examples/demo/ui` moved to `by`.
- **Verified**: Gate 1 line divergence on the 6 Kotlin/Compose study pairs dropped from **74/940 (7.9%) → 19/940 (2.0%)** (−55 lines, −5.9 pp; every pair under 5%); +0 allocations on delegated declarations & static `KProperty`; `app_frame_timing` within +0.00%..+1.59% of pre-`by` with 8/8 allocation records equal and 14/14 latency targets met; 0 `compile_timing` instruction misses. Tight delegated `State<Int>` reads measure +41.0 insns/iter (+1.09 ns, +0 allocs, 0 RC ops) vs D6's ≤ 4.0 insns bound (bound kept intact per D-022; purely unexpanded `inline` wrapper + per-call shadow frame, disappearing once `inline-functions` expands `inline` functions).

Rejected: class delegation (`class A : B by b`) and `provideDelegate` (not needed by any study app); heap-allocating `KProperty` descriptors; changing the class ABI format for delegated properties; loosening D6's +4.0 insns bound before `inline` expansion lands.

Would reverse the non-goals: real AndroidX Compose ports requiring `provideDelegate` or `class : Interface by delegate` (additive follow-ups).

## D-030 (2026-12-01): Kotlin's exception surface over outlined protected calls and lazy materialization

Decided, built, verified against Kotlin 2.1.10 offline, reviewed, and archived by `exceptions-surface` (`29522f3e`); recorded because it defines Prism's exception hierarchy, control-flow semantics, error report format, and fatal boundaries (Gate 2).

- **Explicit library modules (`/prism/core/exceptions` & `/prism/core/preconditions`)**: `Throwable` (with `message`, `cause`, `private var location` recording outermost constructor call site, and dynamic simple-name `toString()`) plus Kotlin's 16 standard subclasses live in `/prism/core/exceptions` (195 lines); `require`, `requireNotNull`, `check`, `checkNotNull` (all `inline`, `@TrackCaller`, `@Asserts`), `error`, `TODO`, `Closeable`, and `use` live in `/prism/core/preconditions` (133 lines). Both require explicit imports (keeping Open Question 1's recommendation without extending founding invariant 2's member files), with `E4001`/`E4006` help suggesting the import.
- **`throw` raises `Throwable` directly; `try`/`catch`/`finally` outlines behind `prism_rt_protected_call` (D2, D3)**: `throw e` has type `Nothing`, requires a non-null subtype of `Throwable` (`E4050` otherwise), and raises the `Throwable` directly via `prism_rt_throw` without a `RuntimeError` wrapper. A `try` body outlines into a zero-allocation borrowing local function (`BodyOwner::Try`) returning an exit tag (`Normal`/`Return`/`Break`/`Continue`, hashed into hot-reload `slot_contract` via `TryExitProtocol`); `finally` outlines `try` + `catch` once more so `finally` runs before any pending exit or raise and wins if it exits or throws. Calling `@Composable` inside `try` (or `catch` under `finally`) is `E4008`.
- **Lazy runtime-error materialization and Kotlin reports (D4, D5, D6)**: Runtime errors still raise compact `prism::RuntimeError` records without linking `/prism/core/exceptions` when no `catch` exists. `catch (e: T)` matches `RuntimeError` records by deterministic class ID (`prism-object::exception_ids` + `PanicKind` ancestor table; user subclasses never match `RuntimeError`), skips object construction when `e` is unused, and materializes via `materializeRuntimeError` only when bound. All catchable runtime errors report `<Class>: <message>` matching `toString()` byte-for-byte (`ArithmeticException: / by zero`, `NullPointerException`, `ClassCastException`, ...); fatal failures (stack overflow, memory ceiling, OOM, reporting recursion, drop/clone/equals hook raises, wrong-role threads, composition/UI misuse) keep `panic: <message>` and bypass every `catch`.
- **Verified**: **2,200/2,200** generated programs (2,000 + 200 unseen out-of-sample seeds, 50,914 stdout lines + 550 uncaught reports) matched offline Kotlin 2.1.10 byte-for-byte with 0 leaks across default and `PRISM_COUNTS=naive`; `throw` caught 1 frame up +116.2 insns (bound 150), unused runtime catch 0 exception objects, `try-blocks` linear (×4.00 per ×4), non-raising `try` +71.1 insns / 0 allocs (+15.1 insns over 56.0 estimate documented honestly in `rationale.md`).

Rejected: wrapping thrown `Throwable` objects in `RuntimeError`; eagerly allocating exception objects on runtime raises; making stack overflow or memory ceiling catchable; putting `/prism/core/exceptions` into implicit member files before porting evidence demands it.

Would reverse the explicit import: real Compose/Kotlin ports repeatedly tripping on `import /prism/core/exceptions` (revisitable by adding it to the member files with user approval).

## D-029 (2026-11-29): Kotlin's collection interfaces and classes replace built-in `Type::List`

Decided, built, verified against Kotlin 2.1.10 offline, reviewed, and archived by `kotlin-collections` (stage 3 of `docs/design/memory-model.md`, `556d2c1d`); recorded because it changes what users import and write for every collection, vararg, and composable list parameter.

- **Twelve collection interfaces in declaration member files** (D2, D-021): `Iterator`, `Iterable`, `Collection`, `List`, `Set`, `Map`/`Map.Entry`, and their `Mutable*` counterparts live in six member files ingested once per process into frozen layered tables (~80k insns per file naming one), so their type names need no import while constructors (`listOf`, `mutableListOf`, `setOf`, `mapOf`, `listOfNotNull`), classes (`ArrayList`, `HashMap`, `LinkedHashMap`, `HashSet`, `LinkedHashSet`), `Pair`/`to`, and operator families stay explicitly imported by file path.
- **Word elements and one compiled body per collection class** (D3, D5): every collection class compiles once over library-only `WordArray`/`IntArray` objects; elements, keys, and values must have a word form (legacy single-owner structs and payload enums are `E4048`); all 9 built-in scalars and `String` implement `Comparable<Self>` via static `SingleInterfaceDescriptor`s; `emptyList()`, `emptySet()`, and `emptyMap()` return shared singletons.
- **`vararg` builds a `List` and spread copies any collection** (D12): `vararg` parameters receive a `List<T>` (sharing `EmptyList` when empty) and `*xs` copies any `Collection` so mutating the source later cannot affect the callee.
- **Collection parameters skip by identity in Compose** (D15): matching strong skipping, the same collection instance skips while a freshly allocated equal collection recomposes, avoiding O(n) `equals` during composition; UI layout policies receive reusable per-depth `ArrayList<Measurable>` instances (zero allocations on resize) replaced if kept across passes (D14).
- **Legacy built-in `Type::List` deleted** (−2,238 lines across 76 files; all retired codec/panic tags preserved). Verified byte-for-byte against Kotlin 2.1.10 offline across 4 study programs and 2,200 generated programs (2,000 + 200 out-of-sample, 56,785 lines, 0 discrepancies).

Rejected: keeping built-in single-owner `Type::List`; monomorphizing collections per element type; deep structural `==` for skipping composable collection parameters; borrowing `vararg` views without copying on spread.

Would reverse the word-element choice: primitive-heavy inner loops needing unboxed storage (addressed additively via Kotlin's `IntArray`/`LongArray`/`DoubleArray` primitive arrays in `ROADMAP.md`, without reversing `List<T>`).

## D-028 (2026-11-28): Fixed lent calling conventions and linear single-run count removal

Decided, built, reviewed, and archived by `count-optimizer` (stage 5 of `docs/design/memory-model.md`; `24839891`); recorded because it fixes the calling convention across all Prism code and sets the compiler's count-removal architecture.

- **Fixed calling conventions for counted references (`OwnedParameters`)**: every counted parameter, receiver (`this`), context parameter, and class-initializer `this` is **lent** by the caller (callee neither drops nor shadow-records it, and retains only if it keeps the value); every return value and every constructor/initializer value parameter is **owned**. Convention is determined purely from the declaration kind (`None`, `All`, or `AllButLast` stored as one byte on MIR bodies and calls and carried by the codec) — never inferred from bodies, preserving hermetic single-file builds.
- **Local, linear counted-MIR pass (`MirPhase::Counted`)**: runs per lowered body after borrow checking and compose transform, read in place by lowering (`BodyCounts`: `lent`, `handed_shares`, `skipped_drops`) with thread-local scratch reuse. Three rules remove counts without alias analysis: **R1** lends arguments from declaration-level stable places (`val` class/struct paths on unchanged unexposed/lent/capture roots) and unconsumed `val` locals (including generic `#word` bindings and counted `Box`/`WrapNullable` chains); **R2** fuses shares before any code point, omits drops/records on known immediates, and lends `WordArray.set`/`fill` elements; **R3** turns a whole local's consumed last use in the same run into a move when no alias or borrow is live.
- **No backward liveness solve for cross-run R3**: measured across 2,964 passing fixtures (5,852 shares) and the `todo` app (316 whole / 39 app-only shares), dead shares across runs are only 0.3% / 0.6% / 0.0% — not worth ~3% of check compile time and drop-flag branches. Same-run R3 for owned constructor/initializer parameters (6.2% of fixture shares) stays a linear follow-up in `ROADMAP.md`.
- **ABI-identical naive differential reference (`PRISM_COUNTS=naive`)**: keeps the lent convention with all removals off, allowing body-by-body mixing with the precompiled library and automatic bisection via `PRISM_COUNTS_LIMIT=<n>`, backed by an independent quadratic `verify_counted` checker and the `count_programs` aliasing fuzzer.
- **Measured**: five-call chain 140 → 0 instructions, member call 12 → 0, `h.child.id` 177 → 0 (via D8 removing field-guard accesses on class share reads + R2), generic-form call 41 → 10, `Comparator<Int>` thunk 71 → 37, `ArrayList` index loop 37.0 → 27.1, `ArrayList.add` 183.8 → 130.0 (zero shares, drops, or shadow frame), map `get` Int/String 481.0 → 441.2 / 790.9 → 755.1; 120 of 125 `compile_timing` shapes have `count` ≤ 3.0% of `lower` (max 4.68% on `string-shares`, 0 `count` misses).

Rejected: keeping owned parameters everywhere; cross-function borrow inference (breaks hermetic builds); per-parameter store annotations; backward liveness solve for cross-run R3.

Would reverse the single-run R3 choice: real app profiles showing >2% frame time in cross-run dead shares that same-run constructor-parameter R3 does not capture.

## D-027 (2026-11-20; archived 2026-11-28): Rust interop begins: a crate in the workspace is a module

Decided, built, reviewed and archived by `rust-packages` (the first packet of `docs/design/interop.md` that a developer can use; `--watch` background rebuilds + `execv` process restarts and `docs/guide/calling-rust.md` landed and archived 2026-11-28); recorded because it is what users write.

- **`import /core`, where `core/` holds a `Cargo.toml`, gives a file the crate's exported functions.** No Prism build file and nothing generated among the sources; a `core.prism` beside the directory wins. A crate's Cargo name need not match its import path, and two crates imported by one program must declare distinct Cargo package and library crate names (`E1011`).
- **`#[prism::export]` on a `pub fn` is the only binding.** In this packet: numbers, `bool`, `&str` and `String`. The attribute emits a shim and a record that `rustc` type-checks; the compiler reads the records from the built library without loading it, and each item has its own hash, so a Rust body edit rechecks no Prism file.
- **To the compiler a Rust module is a generated Prism file** of `external` shims and public wrappers, checked, cached and compiled like any file.
- **`prism run` builds what a program imports** through one generated crate in the build cache, only when a crate's files or the toolchain changed (about 2 s the first time, no cargo process after), and refuses a library whose records are not the ones the program was checked against.
- **A Rust panic is `RustPanicException` at the Prism call**; a crate built with `panic = "abort"` is refused before any code runs.
- **Cost for a program without Rust: nothing** (`prism --version` and the cold-start figures equal to before). A call over two `Int`s costs 16 instructions more than the same function written in Prism.

Found on the way and kept as a rule: linking `std::process::Command` into the CLI costs every launch about 1.25 M instructions on macOS, whether a process is ever started or not; cargo is started through functions looked up at first use.

## D-026 (2026-11-20): State is Kotlin's and Compose's: shared objects behind interfaces

Decided and built by `state-objects` (on `main`, under review); recorded because it changes what users write and the wording of founding invariant 6.

- **`State<out T>`, `MutableState<T>` and `SnapshotMutableState<T>` are interfaces over one shared class**, and `SnapshotStateList<T>` is a class implementing `MutableList<T>`, in Compose's files with Compose's names. A state is an object: held by as many references as use it, captured by a lambda by sharing, a property of any class. `&` is no longer written before a state, and the old `update` is gone (Compose has none): `count.value += 1`.
- **Founding invariant 6 is unchanged in what it asks** (state is the library's, the compiler knows nothing of it) and reworded: state objects are "shared like any object", where the user's text of 2026-10-21 said "owned like any value". That follows D-004; nothing was added to the compiler for state.
- **A state's value has a word form** (D-020): a struct or a function type as a state's value is `E4048` until structs are data classes and `shared-function-values` lands.
- **Observation stays the runtime's**: a state holds the number of its record, and no counted reference points from a state to what reads it, so observation makes no cycle (D-024).
- **Skipping compares an interface-typed or `Any` parameter by identity**, a string and a boxed number by value, as Compose's strong skipping does. An equal list made again recomposes; the same list skips.
- **The state list's iterator is Compose's to the line**: it holds the size it started with, raises when the list's structure changed before a step, and ends quietly when the change came during the last step, where an `ArrayList` raises as in Kotlin. A `for` over a state list still allocates nothing: a library class can declare, with a library-only annotation, that iterating it is iterating a list it holds.
- **A library member's error names the program's line**: `@TrackCaller` works on members and interface members, by a hidden last argument.

Measured at the merge: a state read 292 instructions to 110 and a write 967 to 475; the todo app's toggle frame 3.89 M to 3.71 M and its typing frame 6.53 M to 6.17 M, with two allocations a toggle instead of three; its generic instances 25 to 7. Cost: the resize frame 75,000 instructions heavier (+0.38%), cause not found yet.

What would reopen it: nothing short of leaving D-004.

## D-025 (2026-11-17; archived 2026-12-02): Function values are shared objects of one word, and `inline` is the only marker

Decided, built across Groups 1–9, adversarially reviewed across every group plus a seven-point final pass, and archived by `shared-function-values` (`dfed5a0c`, completing Stage 2 of `docs/design/memory-model.md`); recorded because it replaces the two-word closure model, removes `escaping`/`&F`, and gives Compose idiomatic Kotlin callbacks.

- **A function value is a reference to a counted closure object**, one word, like a class instance: stored, passed twice, captured, a type argument, an `Any`. This replaces "function values stay two words" in the memory model: two words have no word form, so every function in a list or a state would be boxed beside its environment.
- **A lambda that is only called allocates nothing.** It is built in its caller's frame and promoted to the heap by the share that keeps it; one without captures is a static object.
- **`inline fun` is the only thing a signature says about keeping**, with Kotlin's meaning: its function parameters are called, not kept, and their lambdas use the caller's variables in place. Every other function parameter may be kept, as in Kotlin. `escaping`, `&F`, `ParameterKind`, `CaptureMode::Pointer`, and legacy callback durability/escape analysis were deleted (−2,051 net lines in Group 7). Nothing is expanded at calls yet (`inline-functions` adds non-local returns and `reified`).
- **A captured `var` that is assigned again is a shared cell**, as in Kotlin.
- **`==` on function values** is the same lambda with equal captures (Kotlin boxed float rules, cells by identity); `===` on statically function-typed operands is `E4002` naming `==`.
- **Compose callbacks are memoized and skippable**, and `Modifier` is a `public data class` owning its callback shares directly (`counter click` −29.5%, 1,000-item `todo typing` −69.4% / 3.26× faster, 8/8 allocation records & 14/14 latency targets met).
- **A lambda stored in a property of the object it captures is part of that object** (D-024, `OBJECT_LAYOUT_VERSION = 7`, zero extra inline instructions on non-part releases).
- **Function types over class/interface type parameters (`class Button<T>(val onClick: (T) -> Unit)`)** compile direct lambdas and calls in word form with zero adapters, and use deduplicated checked `BodyOwner::FunctionAdapter` closures across differing forms (preventing heap-pollution `SIGSEGV`s) with `out`/`in` variance checked (`E4049`).
- **A `return` without a label inside a lambda is an error** (`E4005`) until `inline-functions` adds non-local returns.

Verified at archive (`dfed5a0c`): 6,963 tests passing, 170/170 `function-values/` + `generics/` under `PRISM_INJECT=all PRISM_COUNTS_SAMPLE=all`, 195/195 `callback_parameter_programs`, 0 `compile_timing` instruction misses, all 17 specs synced (`+33, ~33, -29`).

What would reverse the one-word choice: the call of a lent function value or the creation of a frame closure missing the bounds of the design's D14 by more than the two-word form costs today (verified met: lent call 1.0 insn, higher-order capturing 10.0 insns, capture-free 7.0 insns).

## D-024 (2026-11-17): No cycle collector (the user's decision)

The user: "I don't want a garbage collector." Asked how cycles should then be handled, with the stage 0 study's figures and four options (counting with development reports; counting with the exit report only; the narrow between-frames pass D-004 planned; ownership rules in user code), the user chose the first. This amends D-004 and founding invariant 5.

- **Objects are freed by counting alone.** No pass of any kind frees a cycle, in any build. A cycle of objects that the program never breaks is not freed in a release build, as in Swift.
- **The cycle Kotlin code makes most often is removed by the compiler**: a lambda stored in a property of the object it captures is part of that object. The property is not a counted reference to the object, and anyone else who holds the lambda holds the object. Kotlin's behaviour, nothing to write (`shared-function-values`).
- **The others take one marker**, an annotation so that the source stays valid Kotlin: `@Weak val parent: Comment?` (reads `null` once the object is gone) and `@Weak { refresh() }` (a lambda that does not keep its object alive and does nothing once it is gone). `WeakReference` stays a library class, as on the JVM.
- **Libraries break their own cycles at a lifecycle call** (a coroutine scope cancelled with its model, a navigation graph cleared when its host leaves), never from a destructor: the study found these two are the only cycles in its six programs, and that app code needs no change for them.
- **Development runs report every cycle** when it becomes unreachable: the types, where each object was created, the path around it, and the reference to mark. It is the tracer of today's exit report run between frames on candidates of types that can be cyclic; it frees nothing and is not in a release build.

Why it costs something, stated to the user before the choice: the stage 0 spikes (`design/studies/stage0-spikes.md`) found that ordinary Compose screens make no cycles (fourteen lambdas capturing a view-model in three samples, all freed), and that three idioms leak one model per visit of a screen: a lambda stored in the object it captures, the same lambda in a state the object holds, and a parent link. The first is removed by construction; the other two need `@Weak`, which a Kotlin original does not have. Gate 1 is reworded for it: `@Weak` is the one memory marker a port may need.

Rejected by the user's choice: the candidate-based pass between frames (no marker in ports, but a collector); the exit report alone; ownership rules that make cycles impossible (memory rules back in app code). Considered and not offered as an option: counting references by ownership cluster so that a state holding a callback into its owner is not a counted cycle (a second count on every retain and release, and membership that moves with the data).

What would reopen it: the blind porting test failing on leaks that `@Weak` would fix, at a rate the reports do not make acceptable.

## D-023 (2026-11-16): Data classes, enum classes, objects and sealed types, and where they differ from Kotlin

Decided by `data-enum-sealed` (archived); recorded because users meet each of these.

- **A data class is a counted object of a final class**, with Kotlin's `equals`, `hashCode`, `toString`, `copy` and `componentN` to the character. Their cost is kept off the compiler: `copy` and `componentN` are written at the call, the other members walk a static table (0.16 ms of compile time per data class, where writing them out as functions cost 1.0 ms).
- **Identity is not defined on values**: `===` on a data class whose properties are all `val`, and on a `String`, is rejected with Kotlin's own wording and help naming `==`. No program then prints something Kotlin does not, and such values may later be stored inline. A data class with a `var`, a data object and anything seen through `Any` keep identity.
- **An enum class is its ordinal in typed code and an immediate in a word**, so an entry never allocates and two enum classes' entries never compare equal. An entry's `hashCode()` is a fixed hash of its qualified name (the JVM's differs per run), so nothing may depend on its value.
- **An `object` is made on first access.** Two objects whose initializers read each other raise `read during its own initialization`, where the JVM reads a zero: a rejection at run time instead of a silent default.
- **A sealed type's subtypes live in its own file** and are listed in its ABI entry: exhaustiveness of a `when` never depends on a file the `when` does not import (D-013). Kotlin's same-package rule is not offered.
- **Kotlin's `when`** (`is`, `!is`, `in`, `!in`, guards, exhaustive statements over sealed types and enum classes) sits beside the older patterns in one construct.
- **Composables keep class values by a share**: compared by identity, or with `==` for a data class of `val`s, as Compose compares stable values.
- **`struct` and the payload `enum` stay** until stage 7's codemod; the guide tells users to write data classes, sealed types and enum classes.
- Under `--watch`, a changed enum or object layout runs `main` again (D-016).

Checked against Kotlin 2.1.10 run offline: 2,000 generated programs (77,715 lines) and every property kind through every path. Not built, each rejected with an error that says what to write: enum entries with bodies, enum classes implementing interfaces, nested enum classes (`enum-class-bodies`), type aliases, value classes.

Open costs, none loosened: `hashCode()` of ten `Int`s 5.8 ns against 2.5, an enum class's property read 4.0 ns against 1.5, an object's member access 1.8 ns against 0.5.

## D-022 (2026-11-16): The user's answers: grouped imports, installs, gates as ceilings, hot reload, and porting Compose from its sources

Five things the user settled, in their words.

- **Grouped imports: "Yes, let's do that."** `import /prism/compose/material3/{button, text}` is shorthand for one import line per name of one directory. Each name is still exactly one file, so a file's dependencies are still read from its text (D-013 holds).
- **Installing: "You can install this and other things as long as it's reasonable."** Tools and targets the work needs may be installed (the first: the Rust target `x86_64-apple-darwin`, for the x86-64 port of the error mechanism's trampoline, D-018). Not covered: pushing, and anything that asks to accept a licence or changes system settings, which is asked first.
- **Gate 3's isolated-input bound stays 8 ms** (D-014), "as long as it doesn't make the agents think that there is a lot of leeway; we should still make sure that our code is still optimized properly". So: a gate is a ceiling, not a budget. A change is judged by what it adds (the instruction and allocation records, the timing suite), never by the room left under a gate, and "it still meets the gate" is not a reason to accept a cost.
- **Hot reload: "Up to you. I'm even fine with losing hot reload support if you personally think we don't need it, if build times are good enough and hot reload is a pain to maintain."** The owner decides. Not decided yet: it takes a measurement of what hot reload costs (code, a slot per call, the rules every packet writes for it) against what a restart costs now that a cold start is 15 ms, and of how much state a restart loses. Until then no new reload machinery is built and existing behaviour is kept working.
- **The toolkit is ported from Compose's own code, with its tests.** "Once you start porting compose toolkit code to Prism, we should probably try to be as close as the actual code (see /Users/jdemeulenaere/Development/androidx-main) and port the tests as well." The sources are under `frameworks/support/compose/` there (`runtime`, `ui`, `foundation`, `material3`, `animation`). A toolkit file in Prism follows the Compose file of the same name: structure, names, algorithms and constants, with its tests ported beside it; a deviation is stated with its reason. This strengthens "Follow Jetpack Compose" (`AGENTS.md` section 5) from the API to the implementation.

## D-021 (2026-11-16): Kotlin's collection names are in scope in every file (the user's decision)

Asked which collection names should be in scope without an import once `List`, `MutableList`, `Set`, `Map` and their relatives become library interfaces, with three options (all twelve names as Kotlin has them; only `List`, as today; every name imported), the user chose: "All, as Kotlin".

So `Iterator`, `MutableIterator`, `Iterable`, `MutableIterable`, `Collection`, `MutableCollection`, `List`, `MutableList`, `Set`, `MutableSet`, `Map` and `MutableMap`, and their members, are available in every file with no import line, read from six small declaration files of the bundled library that the compiler treats as member files, beside `/prism/core/primitives`. This widens the one exception to "a file's dependencies are its import lines" (D-013) from two files to seven; the user decided it, since the invariant is theirs.

What does not change: nothing else of the library is in scope without an import. `ArrayList`, `HashMap`, `Pair`, `listOf`, `mutableListOf`, `mapOf`, `to` and every operator (`map`, `filter`, ...) are imported from their files, and the seven files are declarations only (interfaces without bodies but `Map.getOrDefault`), so no program pays for code it does not call. Cost: the seven files are part of the precompiled library image; about 3 µs per unit on a start.

Would reverse it: only the user. A request to widen it further (default imports of functions such as `listOf`) is a new question for the user, not a consequence of this one.

## D-020 (2026-11-16): Generic classes are compiled once, and what that asks of a Kotlin developer for now

`generic-classes` built D-009 for classes and interfaces: one layout, one descriptor, one set of tables and one body per generic class whatever its arguments; a value of type `T` is a word; an override at a concrete type has a typed body behind a thunk, and every file agrees on which form a member takes because the forms follow from ABI entries. Measured: a `Box<Int>` read +0.03 ns and its construction +0.01 ns over a class holding `Any?`; a call in the generic form +1.3 to +1.5 ns (targets 0.9 and 1.2, missed: each word parameter is recorded, checked and released, which the count optimizer of stage 5 is for).

Decisions that a Kotlin developer meets, each a rejection with an error that says what to write, each lifted by a named later step:

- **A type argument must be an object or a number**: a struct, the built-in list, a function type and `Unit` are rejected until data classes, collections and shared function values make them objects. Structs are not boxed meanwhile, since the box would be thrown away a stage later.
- **In a generic class's members, `T` appears only as itself, nullable, or inside a class or interface type**: `class Button<T>(val onClick: (T) -> Unit)` waits for shared function values; the error names an extension function or a `fun interface`.
- **A generic function whose body alone gives its unbounded `T` to a class writes `<T : Any?>`** (valid Kotlin), so that a body edit never changes which calls are accepted; it goes when functions are compiled once (stage 6).
- **`Comparator<in T>`**, where Kotlin's is invariant: it accepts an assignment Kotlin rejects, harmlessly, instead of use-site projections, which are not supported; nor are type parameters on member functions yet.
- `is Box<Int>` is rejected as in Kotlin; `as Box<Int>` is silent where Kotlin warns, and a wrong one fails at the first checked read, never at a wild one.

And one rule beyond generics: **a value of word type (`T`, `Any`) is shared where it is read**, as class values and strings are. Reading it holds no guarded access, a write releases the old value after storing the new one, and the move errors no longer name it. It removed a case from the old ownership machinery; it costs a count pair per read of an object (0.6 ns), nothing for a small number.

Checked against Kotlin 2.1.10 run offline: 520 generated programs over one to three files and about 40 probes print the same.

Would reverse the restrictions: nothing; they are scaffolding with named ends. The word rule: nothing foreseen; it is the target model.

## D-019 (2026-11-16): How classes and interfaces are identified and called

Decided by `interfaces-and-inheritance` and recorded here because ahead-of-time builds will make it a link-time interface.

- **A class or an interface has a 64-bit id derived from its name** (the first eight bytes of its nominal fingerprint), a constant in every unit that mentions it. The linker claims each id and fails the link when two names collide (3 in 10 billion for 100,000 types), naming both. So a type test or an interface call compares with an immediate and no unit needs another unit's data.
- **A class's tables sit at fixed offsets around its type descriptor**: a display of ancestor ids for `is` to a class (one load and a compare), the table of virtual members after it, and before it a small hashed directory from interface id to that class's table for the interface, probed once. Tables hold addresses of function-table slots, so a reloaded body is followed by every object without rewriting a table.
- **Positions follow from ABI entries in a canonical order** (`equals`, `hashCode`, `toString` first, then the superclass's, then the members a class introduces, sorted by name and parameter types), so the unit of a caller and the unit of a class agree without either reading the other's bodies, and declaration order does not matter.
- **Three calls**: direct when the callee is known from declarations (final by default, `super`, a private class with no override in its file), virtual through the class table (+0.24 ns measured), interface through the directory (+0.48 ns). Nothing is devirtualized across files: a file's code never depends on files it does not import.
- **Under `--watch`, an edit that changes a class's tables** (a supertype, an override added or removed, a member made `open`) runs `main` again, as a layout change does (D-016).
- `===` is an operator of its own; a type test narrows a read by a cast that cannot fail; an object expression resolves enclosing locals before receivers' members, as Kotlin does.

Rejected: dense ids filled at link (+0.15 ns per test and call, tables that depend on link order); a searched list of interfaces per class (+0.25 ns per entry passed; a list class implements seven); an inline cache per call site (writable data per site; can be added in front of the probe later); code addresses in tables (every table rewritten at each reload); devirtualizing at link.

Open, with their figures: constructing a class two levels deep costs +3.3 to +3.7 ns against a target of 2.5 (the initializer shares `this`); `==` on an open class +0.4 to +0.6 ns, and the review argues the floor is 0.5; an object expression costs what a class instance costs, 6.5 ns more than a lambda. Generic interfaces move to `generic-classes` with generic classes.

Would reverse the id scheme: a real collision rate above the estimate, or a platform where 64-bit immediates in compares are costly. The tables' place: a megamorphic benchmark on x86-64 that favours a pointer.

## D-018 (2026-11-16): Errors unwind to a protected call, over frames that record what they hold (replaces D-010's mechanism)

D-010 stands for what errors are: Kotlin's exceptions, run-time errors thrown the same way, an error escaping a handler or a composable caught by the runtime at that boundary, and "may throw" in no signature and no ABI hash. Its mechanism, an error word returned by every function and tested after every call, is replaced.

**The mechanism.** Calls are untouched: no error word, no test, no error edge in the MIR or the backend. A function that holds a value needing cleanup across a call that can raise keeps a *shadow frame* in its stack frame: a link, a static table, and one record per such value, set when the value is initialized and cleared when it is moved or dropped. A raise walks the shadow frames down to the nearest *protected call*, releases what the records hold, and returns from that call with the error. The protected call is a small assembly trampoline that saves the callee-saved registers. Every call from the Rust runtime into generated code is a protected call, and a runtime entry that fails raises as its last action, so no Rust frame that holds anything is ever jumped over. A `try` body is outlined into a local function called through a protected call; `catch` and `finally` are ordinary code after it.

**Why.** `error-returns` implemented D-010 and met its run-time bounds, but every call ended a block and every body got error paths: the pipeline of the stress shapes cost +10% to +20% in instructions (+50% with thousands of live strings), the borrow-checking stage +21% to +56%, code +34% on a body of 53,000 calls, the todo app's cold first frame +4.4 ms. A spike measured this mechanism beside it in one binary ([study](design/studies/errors-unwinding.md)): +0.6% to +0.8% (+7.9%), the borrow-checking stage unchanged, code +1.8%, the cold first frame +1.7 ms, with all 94 timing shapes within their growth bounds. Under injection, 57,309 raised errors over 871 cases and sessions left memory balanced, with the outputs error returns gave. Compile speed is a primary criterion; D-010's own list of what would reverse it did not include compile time, and should have.

**What it costs, said plainly.** Frames run +1.0% to +2.1% more instructions, where error returns cost 0% to +0.8%. Of that, +1.2% to +1.4% is records for the field guard's accesses, which stage 7 deletes; +1.6% of the resize frame is 7,000 protected calls, one per measure policy called from Rust (about 40 instructions each). A loop that keeps a droppable value across calls costs +4.6%. The trampoline is assembly per target (aarch64 is measured; x86-64 System V and Windows are to be written and tested), hardware shadow stacks (Intel CET, Arm GCS) need the resume to pop them, and the list heads are statics while one thread runs generated code.

Kept from `error-returns`: the error object and its reports, the raise entries, the boundaries and what a composition does when a pass raises, the injection harness. Dropped: the error word, error edges, cleanup chains and the analysis they needed.

Rejected: making error returns unconditional with looser bounds (the cost is the block per call, which no tuning removes); Cranelift's `try_call` (an edge per call again); error returns at the Rust boundary only with shadow frames inside (not measured; a second convention for function values; kept in view if protected calls come to dominate a frame).

Would reverse it: x86-64 or a mandatory hardware shadow stack making the resume unworkable or slow; a toolkit that crosses from Rust into Prism tens of thousands of times a frame while layout stays in Rust; a kind of cleanup that records cannot express.

**As built and archived (`error-unwinding`, 2026-11-16).** Measured against the compiler before it, in instructions: the pipeline of three stress shapes -1.8% to -15.7% (the old fatal paths carried more code than the one cold block that replaces them) and +5.8% on the fourth; frames +0.8% to +1.9%; a protected call 44 instructions. What the implementation added to the decision: **one thread at a time runs Prism code, as a role** a thread takes around its outermost protected call and others wait for (a thread that bypasses it ends the program; isolates will need a role each); **the program exits with status 101 after `main` returns if an error was reported**, so a script sees that something failed though the app went on; a pass that raises keeps what it had replaced, handler registrations included, until the scope next ends without raising; an object whose construction raises is zeroed first, and a class's drop skips zero fields. Only aarch64 is written (macOS measured, Linux assembled); every other target fails to compile until `error-unwinding-targets`. Soundness rests on three things that run in the suite or nightly: injection at every function entry of the corpus and the example sessions (66,313 runs), a generator of programs that raise at sixteen kinds of site under every boundary (39,000 programs), and a test that lists every place the Rust runtimes call generated code.

## D-017 (2026-11-16): Numbers are Kotlin's; where Prism differs it rejects, it never computes something else

`Byte`, `Short`, `Int`, `Long`, `Float` and `Double` with Kotlin's widths, wrapping integer arithmetic, literal typing, conversions, operand ranks, shifts and text (`numeric-tower`). `Int` is 32 bits: a port's hash functions, colors and bit tricks mean what they meant, an `Int` fits in a tagged word without a box, and the overflow checks that went with the 64-bit `Int` were most of the code of an arithmetic body (the Cranelift stage of 4,096 arithmetic statements fell from 8.8 to 3.0 ms). Integer division by zero is a located run-time error, as in Kotlin. A list holds at most 2^31 - 1 elements and a string as many bytes, since sizes and indices are `Int`.

The rule the review of that change worked by, which holds for every later packet that follows Kotlin: for one source text there are three ways to differ from Kotlin, and they are not equal. **Both compile and give different results** is a bug, always fixed (four were: a literal-only expression under an expected `Long`, a negated negative literal, text of a number halfway between two decimals, a fingerprint tag). **Prism rejects what Kotlin accepts** is allowed when the feature is not there yet or is rare, with an error that says what to write, and is listed in the guide (`.5`, `c += 1` on a `Char`, `hashCode()` on a number, no unsigned types, no `LongRange`). **Prism accepts what Kotlin rejects** is tolerated only where it is harmless and removing it would cost a rule (`x == 0` for a `Long`). A generator with an oracle written apart from the compiler, checked against a real Kotlin compiler where one is at hand, is how the first kind is found.

Rejected: a 64-bit `Int` (not Kotlin's results, a box in every `Any`, and a different size for every structure a Rust or Kotlin binding describes); trapping on overflow (not Kotlin's results; checked operations go in the library); `Long` sizes and indices.

Would reverse it: nothing foreseen for the widths. The rule's third clause would tighten if ports start depending on something Kotlin rejects.

## D-016 (2026-11-16): No unit compiles in another file's class layout; a layout change restarts a watched program

A class's layout depends on its private properties and on types only its own Phase 2 knows, so it is in no ABI. A file reads a stored property of its own classes at a constant offset, and a property of another file's class at an offset loaded from a 4-byte cell that the linker fills from the layout the class's unit exports (measured: at most 0.4 ns more per read; +0.01 ns in `class_timing`). So a private property is added or changed without rechecking or regenerating any other file, which is what the hermetic-builds invariant asks.

Under `prism run --watch`, an edit that changes a class's layout (a stored property added, removed, reordered, renamed, retyped, or a `val` made a `var`) ends the program and runs `main` again, with a line saying which class changed. Edits to members, accessors, constructors, initializers and bodies keep the program and its state, as before. The layout fingerprint covers names and mutability because the review found two unsound reloads without them (two properties of one type swapped; a `val` made a `var` under code still lending it in place).

This is weaker than what structs do today (only the state that reaches a changed struct is reset), and it touches the hot-reload invariant, so it is said here: the restart is the sound floor, not the target. The target is `class-layout-reloads` in `ROADMAP.md` (contracts finished at link from layout fingerprints, about 500 lines), scheduled when ported apps show how often the restart is hit.

Rejected: accessor calls for every cross-file read (0.75 ns more and two shapes of access); the layout in dependents' code keys (a private edit regenerates every unit that reaches the class); a descriptor check at every property access.

Would reverse it: ahead-of-time builds wanting constant offsets across units of one binary (then the linker patches instructions instead of cells, with the same rule for what a unit may know).

## D-015 (2026-11-15): A symbol carries its parameter types only when its name is overloaded

With overloading, a function's symbol, its hot-reload slot and a composable's group key are built from its name alone unless the name is overloaded in its file's scope, in which case they include the parameter types. Programs without overloads keep every existing symbol, and a body edit never resets state. The cost is stated: a composable that becomes overloaded resets its state once, and while it is overloaded each edit of its parameter types resets it again. Ahead-of-time builds will make these symbols a link-time interface, which is when this choice becomes hard to change.

Rejected: parameter types in every symbol (every existing slot, key and snapshot changes, for programs that never overload).

## D-014 (2026-11-15): Gate 3 measures the app's work and the user's wait separately

The frame-time bullet of gate 3 was "toggle and typing frames at most 4 ms at the 99th percentile" on the 1,000-item list. It could not be judged: the paced figure swung between 0.5 and 6.6 ms for one program. Kernel per-thread counters around every frame showed why. A frame after a 100 ms pause runs the same instructions as one run back to back, within 1%; what varies is the core macOS runs the woken thread on (an efficiency core at 1.0 to 1.4 GHz for 83% of paced frames on an idle machine: 2.9 ms against 0.25 ms on a performance core), plus cold caches. The earlier explanation, that the core clocks down, was wrong.

So the bullet is restated as two figures, each the median over ten runs of each run's 99th percentile: under sustained input, at most 1 ms of UI-thread processor time on performance cores (the app's work, which the app controls); under isolated input, at most 8 ms of wall time, one 120 Hz refresh (what the user waits, scheduling included). The benchmark first compares each scenario with a record: the median frame's instruction count within 2% and its allocations exactly, which is what catches a regression in the app's work (instructions vary by 0.03% between runs; a 0.3 ms slowdown passed the timing targets and fails the record by 20%). The timing targets then fail only on a clear miss across the runs' spread, and a wall-clock miss on a machine busy with other work is reported as undecided. The UI thread asks for the user-interactive quality-of-service class, which removed efficiency-core frames in a window under load.

This loosens the wall-time bound for isolated input from 4 ms to 8 ms and adds a bound on work that is four times tighter than the old one. It is said plainly because moving a gate's number is otherwise how a gate stops meaning anything: the old number was not derived from anything, the new one is the display's refresh.

Would reverse it: evidence that users perceive the difference between 4 and 8 ms for an isolated input, or a platform where the app can choose its core.

## D-013 (2026-11-15): A file imports the files it depends on, and files stay small (the user's decision)

The user asked whether Kotlin's packages kept "our ability to understand the build graph of a file by just looking at the file", and they did not: a marked declaration of any file of the same directory was visible without an import, the compiler had to outline every file of a package to find where a name came from, a broken file that nothing used failed the build, and the cost of a run grew with the size of a package instead of with what a file used. Offered Kotlin-spelled imports resolved by a path rule, the user chose the original: "I really don't like the complexity and prefer the old syntax where we would explicitly import the files we were depending on." They added: "I want to make sure we avoid super monolithic files, the 'file is a compilation unit' is meant to make building super fast, and huge files go against that."

So: a file is a module and sees only what it imports (`import model` for a sibling, `import /prism/compose/material3/button` from the root). No implicit visibility between files of a directory, no dotted or star imports, no default imports. A file's check key is its content and its direct imports' ABI hashes. The bundled library returns under `/prism/...` and is split into small files along Compose's own source files; examples and library files stay small, and the compiler's per-file cost is a cost to drive down.

This reverses D-007's packages, imports and library package names, and D-011 (dependencies by mentioned name). `packages-and-imports` (archived 2026-11-15) is undone by `explicit-file-imports`, which keeps its fixes that do not depend on packages. `kotlin-sources` is withdrawn; Rust crates are imported by path (D-008 otherwise stands). Gate 1's line diff leaves import lines aside.

Kept from the reversed work: `internal` (visible within one root: the workspace, or the bundled library), which small library files need for plumbing they share without exposing it to apps.

## D-012 (2026-11-15): Visibility stays private by default (the user's decision)

The user asked why declarations were becoming public by default, and decided to keep Prism's default: a top-level declaration is private to its file unless marked. This reverses that part of D-007. Kotlin's keywords stay for the rest (`internal` for the workspace, `public` across packages, `protected` for classes), `package` stays as a narrower level, and a class's members are as visible as the class.

Why: private by default was a founding invariant with two measured-in-kind benefits. A file's ABI holds only what it exports, so adding or changing an unmarked declaration rechecks no other file; and nothing leaks by accident. The case for Kotlin's default was porting convenience that nobody had measured: the owner had traded a chosen property for an unmeasured one.

Consequences: the `public-by-default` packet is withdrawn. A marked declaration without a readable type is an error at the declaration (`E3001`), as today; the "error at the first use from another file" form remains only for class members (the `classes` packet). A port adds `internal` or `public` to what other files use, and the error for a private use must name the modifier to add.

Lesson for the owner: a founding invariant is not flipped for closeness to Kotlin without a measured benefit, and such a flip is put to the user explicitly rather than recorded among other decisions.

## D-011 (2026-11-15): A file depends on the names it mentions (reversed by D-013)

With Kotlin's packages (D-007), a file no longer lists the files it uses, so its dependencies are computed: for each name it mentions, the files that could declare it (its package, its imports, the defaults) and their ABI hashes. Adding a declaration to a package rechecks only the files that mention that name. Members need no import (`E4014` is retired), as in Kotlin. A declaration's identity stays the file that declares it, which symbols and hot-reload slots are built from. Rust packages (D-008) will fill the same form: a binding record's items are names with hashes.

Accepted cost: UI programs load 20 library files instead of 7, so the todo app starts in 5.5 ms warm (4.6 before) and 62 ms cold (57 before). The cold cost goes away when the bundled library is precompiled with the compiler, which D-009 makes possible once instances are deleted; the cold start's breakdown is in `ROADMAP.md`.

Would reverse the identity choice: ahead-of-time builds needing symbols that survive a declaration moving between files of a package.

## D-010 (2026-11-14): Errors are Kotlin's exceptions over one error-return convention

Every function returns an error word in a second return register, which its caller tests after the call; a body's cleanup paths are shared. `throw`, `try`/`catch`/`finally` and Kotlin's exception classes are built on it; run-time errors (index out of range, a failed cast, division by zero) are thrown the same way; an exception escaping an event handler or a composable is caught by the runtime at that boundary, so it does not end the app. Since every function has the error word, "may throw" is in no signature and no ABI hash. The measurements are in [`design/studies/errors.md`](design/studies/errors.md); the throwaway prototype is on the branch `worktree-agent-ad0570b146aa1ff8c`.

Why: gate 2 requires recoverable errors, ports expect `try`/`catch`, and Rust's `Result` and panics need something to become (D-008). Measured with the prototype on arm64: run time within about 1% on call-heavy code (9.5% on a tight loop around a function value) and unchanged frames; code size +5.5% for the todo app; pipeline compile time +4% to +8% on ordinary shapes; a raised error about 190 ns plus 3.5 ns per frame unwound.

Known costs to work on: the todo app's cold first frame moves from about 49.5 ms to 51.1 ms, past the 50 ms target, so the cold-start work (compiling only the library code a program reaches) must come with it; a block per call made two timing shapes quadratic until long-lived scalars were kept in the frame.

Rejected: Cranelift's `try_call` with an unwinder (no run-time test, but the same compile cost, every register spilled around calls and an unwinder to keep working through hot reload and ahead-of-time builds); a thread-local flag (13% on `fib`); checked errors with `throws` in signatures (not Kotlin, and it would enter binding records); keeping errors fatal behind an error boundary that discards the composition (loses the app's state on any bug).

Would reverse it: the per-call test costing more than 3% on real app frames under the decided memory model, or x86-64 behaving much worse than arm64 (not measured yet).

**Reopened on 2026-11-16.** The implementation (`error-returns`, behind `PRISM_ERROR_RETURNS=1`) meets every run-time bound and misses the compile-time ones by two to three times this entry's figures: pipeline +13% to +27% on ordinary stress shapes, code generation +11% to +30%, the cold first frame +5.8 ms. Compile time was not among the reasons to reverse above; it should have been. The mechanism stays off by default while a spike measures unwinding to a protected call with frames that record what they hold, which has no edge per call. D-018 replaces the mechanism; the rest of this entry stands.

## D-009 (2026-11-14): Generic code is compiled once, over a uniform word

Type arguments are erased, as on the JVM. Every generic function, class and interface has one compiled body. A value in a generic position is a 64-bit word: null, a pointer to an object, or a tagged immediate that carries a 32-bit value (`Int`, `Float`, `Char`, `Boolean`, `Byte`, `Short`, or a value class over one) together with its type. `Long`, `Double` and value classes over them are boxed there. Typed code keeps primitives raw, `inline` functions are expanded at their calls, and the library provides Kotlin's primitive arrays and Compose's primitive state holders. Data classes are objects for now. The design is [`design/generics.md`](design/generics.md).

Why:
- Kotlin's collections are interfaces, and a member of a generic interface has one table slot, so most generic code needs a uniform form whatever else is chosen. One instance per kind of type argument would add a second regime and a rule Kotlin does not have (a `List<Int>` not being a `List<Any>`).
- Measured on the reference machine: tagging costs 0.01 to 0.18 ns per value and a 64-bit box 1.0 to 1.6 ns. An `Int` meeting `Any?` (`key(id)`, `remember(count)`) allocates nothing, where the alternative would box.
- Instances are 57% to 76% of a cold build in generic-heavy programs today. Compiled once, a generic body edit regenerates one unit, library generics are compiled once per machine, and about 2,100 lines of instance machinery, fifteen spec requirements and two error codes are deleted.

Rejected: one instance per representation class (.NET's shape; it also removes the build-time growth, but keeps instance planning and the invariance rule); a hybrid specializing chosen library generics now (it keeps all the machinery; specialization can be added later, invisibly).

Would reverse it: a frame gate spending more than 5% in boxes, tags and checks after the primitive holders and wide immediates; or Cranelift generating the coercions more than twice as slowly as measured with no fix. The first step back is specialized copies of hot generics, which is invisible, not per-type instances.

## D-008 (2026-11-14): Rust interoperability is native, direct and written once in Rust

The design of [`design/interop.md`](design/interop.md) is accepted. A directory with a `Cargo.toml` is a Prism package; `#[prism::export]` on Rust items generates a C shim and a metadata record that the compiler reads from the built library as the package's ABI; calls are direct C calls with strings lent and no serialization; a Rust value held by Prism lives inside a Prism object and is dropped when its last reference goes; callbacks that are `Send` are posted to the UI loop; `Result` and panics become Kotlin exceptions; `async fn` is `suspend fun` and a `Stream` is a `Flow`. Foreign calls run on the calling thread unless marked `background`. `#[prism::export(uniffi)]` also exports the crate through UniFFI, which is how one Rust core serves a Prism UI and a Kotlin UI.

Kotlin: `.kt` files of the supported subset are accepted as sources of a package, and the shared Rust core above. A Kotlin/Native library behind the boundary and Prism inside a JVM app are not planned.

Rejected: building on UniFFI (every string, record and list serialized; objects forced to be `Arc`, `Send + Sync` and without `&mut self`); `external` declarations written in Prism (every item twice); a thread pool by default (every call asynchronous, every argument copied).

Would reverse the native choice: the macro crate's conversions costing as much to maintain as a UniFFI generator, or demand for unmodified UniFFI crates (then the optional UniFFI consumer packet comes first).

## D-007 (2026-11-14): The surface is Kotlin's, with a written type on what other files use

The design of [`design/surface.md`](design/surface.md) is accepted with amendments. Prism takes Kotlin's rule everywhere except where it would make a file's interface depend on bodies: classes with full inheritance, data, enum, sealed and value classes, interfaces, overloading, smart casts, property delegation with `by`, Kotlin's packages and imports with the directory required to match, Kotlin's visibility keywords (the default itself was reversed by D-012: it stays private), and the bundled library under Kotlin's and Compose's package names (`kotlin.*`, `kotlinx.*`, `androidx.compose.*`). `prism fmt` follows the Kotlin conventions and keeps the author's line breaks.

What differs from Kotlin: a declaration is usable from another file only if its type is written (Kotlin's explicit API rule, applied at the first use from another file); sealed subtypes live in the sealed type's file; type arguments are inferred in one pass; no reflection, JVM library, threads, annotation processors, class delegation or local classes.

Amendments to the design as first written:
- **Construction follows Kotlin with no restriction.** The design forbade using `this` before every property is initialized, which rejects how view models are written. Instead a too-early read of a non-null reference property throws Kotlin's `UninitializedPropertyAccessException`.
- **Strings are stored as UTF-8 and observed as Kotlin's UTF-16**, so that Rust borrows them as `&str` and the runtime's I/O and text shaping need no transcoding, while `length`, indexing and `Char` keep Kotlin's meaning. ASCII text is constant-time; other text gets an index built on demand, as in Swift.

Rejected: Kotlin's inference of exported types from bodies (a file's interface would depend on other files' bodies; revisit if the blind porting test fails mostly on the written-type error); private by default; the library under `prism.*` names (every import line of a port would change); compact UTF-16 storage (every non-ASCII string transcoded at each Rust call, file and text layout).

Open: whether generic code is compiled once over a uniform word (then `List<Int>` is a `List<Any>` as in Kotlin), studied in `design/generics.md`.

## D-006 (2026-11-14): Rust interoperability is a gate; Kotlin's is opportunistic

The user asked that Prism call into and be called from Rust, so that business logic can live in Rust, and, optionally, that it interoperate with Kotlin as long as that needs no big redesign. Rust interoperability becomes gate 7 of `north-star.md`. Its design is studied now rather than after the migration, because it constrains things being decided: the object header and release as a runtime interface foreign code can use, a string layout Rust can borrow as `&str`, how Rust's `Result` and panics meet Prism's errors, and how callbacks from Rust threads reach thread-confined objects.

It does not change D-004. Deterministic release is an advantage here: a Prism object that wraps a Rust value drops it when its last reference goes, with no finalizer.

Kotlin gets what is cheap: Kotlin's spellings (D-005) keep a pure-logic subset close to source-compatible, and a Kotlin/Native library can sit behind the same foreign boundary as a Rust one. No design choice is made for Kotlin alone.

The design, with what was rejected, will be `docs/design/interop.md`.

## D-005 (2026-11-14): The surface follows Kotlin's spellings

Where Prism spells the same thing differently from Kotlin for no gain, it adopts Kotlin's spelling: `@Composable fun` (not `compose fun`), `Boolean`, Kotlin's numeric types (`Int` 32-bit, `Long`, `Float`, `Double`), `++` and `--`, `const val`. Class, data class, enum class, sealed and interface declarations use Kotlin's syntax.

Why: in the user-code study, six programs differ from their Kotlin originals in 12.3% of lines as Prism is spelled today and 2.0% with Kotlin's spellings; gate 1 allows 10%. `compose fun` alone is 51 of 940 lines.

Still to design, in `docs/design/surface.md`: imports and packages against Kotlin's, the default visibility (Prism's is private, Kotlin's public), and the formatter's style.

Rejected: keeping Prism's own spellings where they are shorter (every one is a line a port must change and a thing to learn).

Would reverse it: a spelling whose Kotlin form forces an expensive analysis, which then gets its own entry.

## D-004 (2026-11-14): The memory model is automatic sharing

Prism gives up "one owner per value, zero hidden reference counting". Classes, strings, collections and stored lambdas are shared objects whose references the compiler counts; immutable data are values; ownership and borrowing become the compiler's internal analysis for removing counts. A cycle collector runs between frames. App code has no memory syntax. The design is [`design/memory-model.md`](design/memory-model.md).

Why:
- Compose's API assumes shared ownership. Three single-owner designs (state handles, owned state, C9's outlives rule) each left rules for the user; on 2026-11-14 the language still rejected ordinary patterns (`E5001`, `E4037`, `E4017`), panicked at run time on accepted code, and silently failed to redraw plain `var` fields.
- The checks that replaced counting cost more than counting: 3.9 ns per guarded field access and 3.1 ns per returned borrow, against 0.3 to 1.1 ns per count pair, measured on the reference machine. The 1,000-item typing frame would add about 1,000 pairs, under 1 µs of 1.2 ms.
- Compile time improves: the borrow checker's judging stage is about 37% of checking time on UI code and is deleted.
- In six paired programs the model costs 3 of 940 lines against Kotlin, with no memory syntax.
- Swift, Nim, Koka, Lean and Lobster converged on counts removed by ownership analysis; non-atomic counts and "no interior pointers" avoid Swift's two largest measured costs.

Changes the studies made to the first hypothesis: fixed calling conventions with nothing inferred across functions; no mutable value types anywhere; scope-anchored lifetimes; a cycle collector planned from the start, its tracer built first as the leak report; no destructors in app code; overflow wraps; one pipeline migrated in stages with the allocator first.

Rejected: more fixes to single ownership; checked (generational) references; a tracing garbage collector; state passed to callbacks; copy-on-write collections. Reasons are in the design.

Would reverse it: the frame gates failing because of count traffic that the planned removals cannot fix, or the collector's pauses breaking the frame gates. Stage 0's spikes and stage 4's exit test (`app_frame_timing` at or below today's figures) are the checks.

Not decided here: how errors propagate (measured in stage 0), and the isolate API.

## D-003 (2026-11-14): Decisions are no longer queued for the user

`docs/decisions-for-review.md` (about 900 rows) is frozen. The user delegated design decisions with the mandate, and a list that long cannot be reviewed anyway. From now on a change records its decisions in its own `design.md`; only major ones get an entry here.

Rejected: keeping the per-decision table (every packet added 5 to 40 rows that nobody read).

## D-002 (2026-11-14): Self-hosting is not a goal

The former Milestone 3, a compiler written in Prism, is dropped as a goal. The end goal is about apps: easy UI code, fast at run time, fast to build. A self-hosted compiler serves none of the gates, and would compete with the Rust compiler on the one thing it does well, compile speed. The language server and ahead-of-time builds, which were listed with it, stay (phases 4 and 5).

Would reverse it: a need the Rust compiler cannot meet, such as compiler plugins written in Prism.

## D-001 (2026-11-14): The plan is production readiness, defined by gates

The user's mandate sets the end goal. `north-star.md` turns "production ready" into six gates, each checked automatically. Work is ordered by which gate it moves, starting with the memory model, because every later feature (classes, collections, effects, the toolkit's signatures) is shaped by it.

Rejected: continuing the Milestone 2 backlog item by item (the probes of 2026-11-14 show its remaining problems come from the model itself, not from missing fixes).
