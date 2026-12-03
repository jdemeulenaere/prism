# Design: weak-references

## Context

**Baseline.** Reconciled against `main` at `cfcd3c7c` (2026-12-03), after `shared-function-values` (D-025), `property-delegation` (D-031), and `cycle-reports` (D-032) landed. D-024: no collector; `@Weak` is the one memory marker a port may need (gate 1).

The count word (`crates/prism-object/src/lib.rs`, `OBJECT_LAYOUT_VERSION = 7`):
- bit 0 `STATIC_BIT`: static data, never destroyed or freed
- bit 1 `WEAK_BIT`: a weak reference to the object exists (reserved, now activated by this change)
- bit 2 `SHARED_BIT`: immutable and shared between threads (reserved)
- bit 3 `DESTROYING_BIT`: the object's drop entry is running
- bits 4–7 `COLLECTOR_MASK`: permanently reserved (D-024: no cycle collector)
- bit 8 `FRAME_BIT`: closure object in a frame
- bit 9 `PART_FLAG` & bit 63 `PART_BIT`: part closure (`shared-function-values` D11)
- bits 10–15: zero; bits 16–62: reference count (`ONE_REFERENCE = 1 << 16`)

Objects belong to one thread. The grammar already accepts annotations before declarations, class members, constructor parameters, locals, types, and expressions (`syntax`, "Annotations"); the library's nine library-only annotations are refused in workspace files (`E3002`), while `@Composable` and ignored Kotlin annotations are accepted everywhere. The leak report and live `--watch` cycle reports (`cycle-reports` D1–D4) trace live objects through descriptor trace entries and static `TraceFieldTable` metadata.

The three shapes that need a marker, from the stage 0 study: a parent link (`class Comment(@Weak val parent: Comment?)` with a list of replies), a callback held by something the object owns (`_uiState.value = Error(message, onRetry = @Weak { refresh() })`), and two models that name each other.

## Goals / Non-Goals

**Goals.** One marker, valid Kotlin, that reads as what it does. A weak read that cannot observe a dead or queued-for-destruction object. Zero extra cost on retains and non-final releases for programs that do not use `@Weak`.

**Non-Goals.** Weak references across threads. Soft or phantom references, reference queues. A weak capture of something other than `this` by lambda annotation (a `@Weak` local does it). Reporting which reference to mark (already delivered by `cycle-reports`).

## Decisions

### D1. A weak reference is a counted reference to a 24-byte cell

A **weak cell** is a 24-byte runtime object: the 16-byte `ObjectHeader` plus an 8-byte `target: *mut u8` (object reference, or null once cleared), within D7's 32-byte budget. Its static `WEAK_CELL_DESCRIPTOR` carries `NO_CYCLE_FLAG` (no trace entry; a weak cell never forms a strong edge to its target) and a `drop` entry (`weak_cell_drop`): if `cell.target != null`, `weak_cell_drop` removes `target -> cell` from the thread-local weak table and clears `WEAK_BIT` on `target`.

The first weak reference to a counted heap object allocates its weak cell, sets `WEAK_BIT` on the object's count word, and inserts `target -> cell` into the thread-local `PointerMap<*mut u8>` weak table (using `PointerHasher`, zero SipHash overhead); later weak references find and retain the same cell. If `target` already has `DESTROYING_BIT` set, making a weak reference returns null immediately.

**Destruction-queue safety (D6):** in `object::destroy(reference)` — the single path entered only when an object's strong count reaches zero — the runtime checks `count & (STATIC_BIT | WEAK_BIT)` in one bitmask test (zero extra instructions over the existing `STATIC_BIT` test for non-`@Weak` objects!). When `WEAK_BIT` is set (and `STATIC_BIT` is not), `clear_weak_cell(reference)` runs **immediately, before `destroy_in_turn` overwrites the count word with a destruction-queue link pointer and before any drop entry runs**: it removes `reference -> cell` from the weak table, zeroes `cell.target`, clears any part-closure weak cells registered under `reference` in the `PART_WEAK_TARGETS` side map (populated only when a `PART_FLAG` closure receives a weak cell, zero cost for non-part objects), and clears `WEAK_BIT`. Consequently, neither a drop hook nor another object destroyed in the same release batch can ever read or retain a dying or queued object or its part closures.

A weak cell is tracked and freed under `--check-allocations` / `--watch` like any runtime object, and the weak table is reset in `clear_objects()` / `clear_tracked_objects()` between runs.

Rejected: a weak count inside every object (keeps object memory alive until all weak holders die and adds a second count word); a back-pointer list of weak slots (adds work on every weak write and every holder's destruction).

*Compile time:* none.

### D2. `@Weak` on class properties and locals

`@Weak` may stand on:
- a stored `val` or `var` property of a `class` (primary constructor or class body, including `open`/`override` stored properties and `private set`; rejected with `E4029` on `abstract`, `interface`, delegated `by`, custom `get()`/`set()`, `struct`, `enum`, top-level, functions, plain parameters, written twice, or with arguments/use-site target);
- a local `val` or `var` (rejected on delegated `by` locals).

Its explicit type MUST be a nullable class or interface type whose identity is defined (`Comment?`, `Listener?`, a `data class` with a `var`). Types without identity (`String?`, numbers, `Boolean?`, `Char?`, `enum class`, a `data class` of all `val`s), non-nullable types, function types (`(() -> Unit)?`), `struct`, `enum`, `Any?`, and type parameters are rejected with `E4029` and help saying a weak reference names a nullable class or interface with identity. An unannotated `@Weak` local (`@Weak val nav = navController`) or private class property whose initializer has a valid weak-target class or interface type `T` or `T?` infers `T?` so D3's `@Weak val nav = navController; onPostClick = { nav?.navigate(it) }` compiles directly.

A `@Weak` property or local stores a nullable weak cell pointer (for class types) or word (for interface types, which may hold immediates like `Comparable<Int>` or static `KProperty<*>`). In MIR, writes lower through `Rvalue::WeakMake(Place)` (reads the target without consuming it, returns an owned weak cell / word) and reads lower through `Rvalue::WeakRead(Place)` (reads the cell without consuming it, yields an owned nullable target):
- Class-typed `WeakRead` lowers inline to ~6 instructions (null check cell, load target, null check target, retain target).
- Interface-typed `WeakRead` lowers inline (~11 instructions: null check, immediate check, `WEAK_CELL_DESCRIPTOR` check, load target, retain) so both hit D7's 12-instruction bound while safely handling `Comparable` immediates and static `KProperty` values.
- In `counts.rs`, `WeakRead` destinations are always owned (never lent by R1), and `WeakMake`/`WeakRead` read their source `Place` without consuming it. In R3 (`hand_on`), an already-consumed pending hand-on is cancelled before `Drop(root)` if a subsequent `Call`, `Rvalue::WeakRead`, or `Drop` whose type `may_run_drop_hook` (conservatively including `Any`, interfaces, `WordArray`, closures, type parameters, `open`/`abstract` classes, and imported classes, while proving scalars, `String`, and local hook-free final classes hook-free) executes between the consumption and `Drop(root)`, so a local passed to `WeakReference(model)`, a `@Weak` constructor parameter, or a store overwritten before a weak read stays alive until its scope ends — preserving exact equivalence between `PRISM_COUNTS=all` and `PRISM_COUNTS=naive` while keeping end-of-scope hand-ons (`return Box(n)`, `h.node = n`, loop-end stores) intact.
- Owning lambdas capturing a `@Weak val` local share its weak cell (`CaptureMode::Share`); a reassigned `@Weak var` local captured by an owning lambda uses a `Cell<word>` holding the weak cell (`CaptureMode::Cell`); object expressions capturing a `@Weak` local keep it weak. Neither keeps the target alive.
- Mutable borrows (`&mut w`) of a `@Weak` local or property are rejected (`E4003`), since writing through `&mut` would bypass weak-cell wrapping.
- `AbiProperty::is_weak` (hashed into the class ABI; `cache::FORMAT_VERSION` 22 -> 23, `IMAGE_FORMAT_VERSION` 8 -> 9) lets cross-file importers read and write `@Weak` properties through the same weak entries and treat them as unstable for smart casts. `ClassLayout::fingerprint` hashes `is_weak` for every stored property so hot reload restarts cleanly when `@Weak` is added or removed, and `LocalDeclaration::is_weak` is hashed into `BodyOwner::Closure` and `BodyOwner::Try` `slot_contract`s so hot reload splits rather than repointing in place when a captured local gains or loses `@Weak`.

A `@Weak` property or local is not a stable path for smart casts: after `if (parent != null)`, `parent` stays nullable, and the error's help names both `val p = parent ?: return` and `parent?.<member>` (or `parent?.`).

Class trace glue, `holds_reference`/`needs_trace`, `TraceFieldTable`, and `weak_candidates` skip `@Weak` properties, and `WEAK_CELL_DESCRIPTOR` carries `NO_CYCLE_FLAG`, so weak references never appear as cycle edges in `--check-allocations` or `--watch`.

*Compile time:* one O(1) annotation/type check per `@Weak` declaration and O(1) lowering per read/write; zero work on programs without `@Weak`.

### D3. `@Weak` on a lambda (Wave 2, Task 5.1)

`@Weak { … }`, written in a member of a class, is a lambda that captures `this` through a weak cell. Called while the object is alive, it holds the object for the call and runs its body; called after, it does nothing. Its result type MUST be `Unit`. Its other captures are ordinary. It is never a part closure (`shared-function-values` D11): it does not hold its object at all.

For another object, a `@Weak` local does the same without a new form: `@Weak val nav = navController; onPostClick = { nav?.navigate(it) }`.

### D4. `WeakReference<T>`

`public class WeakReference<T : Any>(referent: T)` in `/prism/core/weak_reference.prism` (under 200 lines), with `public fun get(): T?` and `public fun clear()`, implemented over `private var storage: Any?` and two private runtime externals `prism_rt_weak_make_word(referent: Any?): Any?` and `prism_rt_weak_read_word(storage: Any?): Any?`:
- For a counted heap object (not `STATIC_BIT`, not `BOX_FLAG`), `prism_rt_weak_make_word` returns a counted reference to its weak cell (`WEAK_CELL_DESCRIPTOR`, `NO_CYCLE_FLAG`); `get()` reads and retains the live target via `prism_rt_object_retain` (with part-closure weak cells registered under their owner so owner death clears them before queueing/drop) or returns `null` once gone.
- For a narrow immediate (`Int`, `Byte`, `Short`, `Char`, `Boolean`, `Float`, `enum class`), a static object (`STATIC_BIT`), or a 64-bit number box (`BOX_FLAG`: `Long`, `Double`), `prism_rt_weak_make_word` retains (if reference) and keeps the word itself so all six number types and static objects remain readable until `clear()` or drop, with zero leaks under `--check-allocations`.
- **Non-identity values (matching Kotlin's `WeakReference` and `@Weak`'s identity rule):** only reference objects with identity (class and interface instances) have guaranteed strong-reference lifetime tracking. Value-semantic types without identity — immediates, boxed numbers (`Long`/`Double`), strings (static literals vs heap strings), `val`-only data classes, and function values (static capture-free lambdas vs frame-allocated capturing lambdas promoted on share, preserving `shared-function-values`'s zero-alloc frame-closure optimization for Compose) — do not guarantee reference identity across shares.
- `clear()` sets `storage = null`, releasing only this `WeakReference`'s reference to the weak cell (or box) without affecting other weak holders of the same target.

### D5. An annotation every file may write

`@Weak` is accepted in both workspace and library files (not `E3002`); the library's nine library-only annotations stay rejected with `E3002` in workspace files. Misuse of `@Weak` (wrong declaration/statement kind, disallowed target type, repeated, arguments or use-site target) is `E4029` (with arguments/use-site target rejected as a syntax error like `@Composable`).

### D6. What stays out of reach

A weak reference never makes an object's destruction observable out of order: the cell is cleared in `destroy()` before queueing or running any drop entry, so nothing reads a dying or queued object. A hook that stores `this` somewhere during destruction is the library bug it is today.

### D7. Bounds

| What | Bound |
|---|---|
| A program without `@Weak` | no instruction added on retains or non-final releases, at most one bit test on destruction (zero added instructions via combined `STATIC_BIT \| WEAK_BIT` test); frame records equal |
| Reading a weak property | two loads, a test and the count of the object it yields: 12 instructions |
| The first weak reference to an object | one allocation of 24 bytes (<= 32 bytes) and one table insert: 40 ns |
| A later weak reference to the same object | one table lookup: 15 ns |
| Destroying an object with a weak cell | one lookup and one store over an object without |
| Compile time | no shape heavier |

### D8. Staging

1. Deltas (Group 1). 2. The runtime's cells, table and entries, with Rust tests (Group 2). 3. `@Weak` properties and locals, smart casts, ABI/hot-reload, trace/cycle skipping (Group 3). 4. `WeakReference` (Group 4). 5. `@Weak` lambdas (Group 5, Wave 2). 6. The three study shapes as fixtures, `docs/guide/cycles.md`, and D7 timing measurements (Group 6, Wave 2).

## Risks / Trade-offs

- **No smart cast on a weak `val`** is a difference a Kotlin developer meets at the first use. Binding the read of the condition for the branch it guards would remove it; left as the open question.
- **A table lookup per weak write.** A parent link is written once per child. If a profile shows it, a class whose instances are often weakly held can carry its cell's address in a property the compiler adds.

## What a reviewer should attack

1. A weak read during the target's destruction, from a drop hook and from another object destroyed in the same release (destruction queue).
2. The cell's lifetime: the target gone first, the holders gone first, `clear()`, a weak property overwritten, self-weak reference (`m.other = m`).
3. Hot reload of a class with a weak property (adding/removing `@Weak`); an importer reading and writing one across files.
4. The leak report and the cycle report with weak edges (including `@Weak` locals captured in closures).

## Open Questions

1. Whether the read in a condition should be held for the branch it guards, so that Kotlin's smart cast compiles. Recommended: after the first version, from the errors ports actually hit.
