# The Compiler Migration for the Memory Model

A study for [`../memory-model.md`](../memory-model.md), written 2026-11-14 at commit `c64a4568`. It asks whether, and how, the existing Rust compiler reaches "automatic sharing".

How to read it: sizes are lines before a file's test module. Fixture counts are case directories under `crates/prism-cli/tests/fixtures` (2,782 in all), found with `grep`. Timings are from the release binary on the reference machine (M4 Pro, 14 cores) at load averages of 1.1 to 2.3; other agents ran builds at times, so each figure is a best of 7 or a median of 10. Scratch programs are in `/private/tmp/claude-501/migration-study/`. Estimates are marked as such.

Two corrections to the brief: `crates/prism-cli/tests/runtime_timing.rs` does not exist (the benchmarks are `access_timing.rs`, `share_timing.rs` and `app_frame_timing.rs`), and `prism run --timings` prints four lines only, so the stage split comes from `compile_timing.rs` and a profile.

## Verdict in brief

**Go, with changes.** The compiler is closer to the target than the hypothesis assumes. The MIR already separates copies from moves and has explicit drops and drop flags; a counted share with inline increment and out-of-line release exists (`Rc<T>`); closures the composition keeps are already built in the creating frame and copied to the heap only when stored; the compose runtime already keeps shares (`keep_share`) and has a per-type record that is most of a type descriptor (`SlotType`). What the hypothesis removes is a judge, not a pipeline: about 12,000 lines, including the stage that takes 48% of `prism check` on closure-heavy UI code.

The changes: fix the calling convention and infer nothing across functions; keep two-word function values that are promoted on store, with Kotlin's `inline` for parameters that do not escape; remove mutable value types entirely; make strings and collections objects before deleting anything; replace the allocator first. Migrate in one pipeline, additive stages first and the deletion last.

## 1. Inventory

| Area | Where | Lines | Under the hypothesis |
|---|---|---|---|
| Moves, references, markers in the type checker | `prism-typechecker/src/checker.rs` (12,828): `consume`, `check_move_source`, `implicit_borrow`, `borrow`, `write_through`, `check_marker_declarations`, `infer_heap_construction`, `infer_unbox_call`, `infer_clone_call`; `Type::Reference` is matched at 123 places in the crate | about 3,000 (estimate) | Rewritten in place: `consume` emits a share for an object. Reference, marker, `Heap`, `Rc`, `clone` and `consuming` paths deleted |
| Capture analysis | `captures.rs`, `decide_captures` | 1,833 | Half kept as an optimizer (the flow graph, `search`, `extents`: frame or heap environment, boxed or plain `var`). Half deleted (`decide_kept`, `decide_owned`, `prepare_kept`, `E4028`) |
| Durability | `durability.rs`, `decide_durability` | 1,168 | Deleted |
| Borrow checker, stage 1 | `prism-borrowck`: `dataflow.rs` 1,096, `elaborate.rs` 611, `move_paths.rs` 391, `analyses.rs` 181, `liveness.rs` 146, and `location.rs`, `places.rs`, `uses.rs`, `dominators.rs` (806) | 3,231 | Kept as the optimizer. `elaborate_body` becomes the count pass; `verify_elaborated` becomes its checker |
| Borrow checker, the judge | `conflicts.rs` 953, `loan_flow.rs` 847, `escapes.rs` 798, `returns.rs` 572, `check.rs` 421, `error.rs` 339, `borrows.rs` 317, `captures.rs` 174, `elision.rs` 152 | 4,573 | Deleted. `check.rs` keeps the uninitialized read (`E5002`) |
| MIR | `build/access.rs` 484, `kept_argument` in `build/call.rs`, `StatementKind::{BeginAccess, AccessDepth, EndAccesses, KeepShare}`, `LocalKind::AccessRecord`, `CaptureMode::{Shared, Mutable, Pointer}` and their arms in `codec.rs`, `validate.rs`, `dump.rs`, `instantiate.rs` | about 1,000 | Deleted. `Operand::{Copy, Move}`, `TerminatorKind::Drop` and `LocalKind::DropFlag` stay; one statement is added (`Retain`) |
| Code generation | `glue.rs` 1,716 (`drop_share`, `clone_share_inline`, `allocate_share`, `free_share`, `drop_box`, `clone_box`, `clone_list`, `call_hook`), `layout.rs` 697, `begin_access` in `lower.rs`, `access_holes` in `unit.rs`, `contract.rs` 380, `instances.rs` 343 | about 3,500 touched | Share glue generalized to objects. Box and clone glue and access lowering deleted (about 650). String and list layouts rewritten |
| Compose transform | `stability.rs` (`is_keepable`), `rewrite.rs` 1,519 (`keep_parameter`, `KeepValue`, `KeepShare`) | 2,027 | Kept. Every parameter becomes keepable; kept-value paths (about 150) deleted |
| Compose runtime | `prism-compose`: `slot.rs` (`SlotType`), `entry.rs` (`prism_compose_keep`, `_keep_value`, `_keep_share`, `_keep_for_readers`), `observation.rs` | 4,632 | Kept. `keep_share` becomes the general keep; `keep_value` and `keep_for_readers` deleted (about 300) |
| Runtime | `prism-runtime`: `access.rs` 159, `string.rs` 467, `list.rs` 265, `function_value.rs` 275, `allocation.rs` 391 | 3,058 | `access.rs` deleted, strings rewritten as counted objects, lists get a header, a new `object.rs`, a new allocator |
| ABI | `prism-abi`: markers and marker parameters, `AbiType::{Ref, Heap, Rc}`, receiver modes, `escaping` kinds, `HookTypes`, `@Keeper` | 2,360 | About 250 deleted; declaration kind and `inline` added |
| Library | `library/prism`, 2,305 lines of Prism: 61 `&`, 9 `mut fun`, 6 `escaping`, 2 `@Keeper`, `State` over `Rc<T>` with `keepForReaders` | | `compose/runtime.prism` (353) and `collections.prism` (136) rewritten, signatures elsewhere |

The deletions add up to about 12,000 lines of Rust, a tenth of the compiler, plus the `references` spec (1,160 lines, 227 scenarios) and most of `ownership` (667 lines, 139 scenarios).

## 2. Target internals

### Objects and descriptors

An object is one allocation: a 16-byte header, then the fields. The header is a 64-bit count and a pointer to a static **type descriptor**. Today's `Rc<T>` has the count alone, one word before the contents (`share_allocation` in `glue.rs`), and its drop glue is chosen statically, so a share cannot be released by code that does not know its type.

The descriptor generalizes `SlotType` (`prism-compose/src/slot.rs`), which already holds a 256-bit type fingerprint, size, alignment, a drop entry, an equality entry and a name. It adds a hash entry, a text entry, a trace entry (for the leak report and a later cycle collector) and, with interfaces, method tables. Static objects (string literals, empty collections) start with a count of 2^62, so they need no test. Weak references and the reserved header bits the prior-art study asks for fit in the count word; the creation site of a leak report belongs in the allocation check's side table, not in the header.

### Representations

| Value | Today | Target |
|---|---|---|
| Class instance | none (`Rc<struct>` by hand) | pointer to header and fields |
| Immutable data class, enum | inline struct | unchanged; copy glue retains the object fields it holds |
| `String` | four words inline, single owner, `clone` copies the buffer (`PrismString`) | one word: pointer to header, byte length, character count and text in one allocation. Copies share |
| `List<T>` | three words inline, single owner | pointer to header, buffer pointer, size, capacity, modification count. Objects are stored as pointers, values inline. `List` is the read-only type of the same object |
| Map, set | none | one type-erased hash table in `prism-runtime` over the descriptor's hash and equality entries |
| Function value | descriptor and environment word; environment in the frame, in one allocation, or inline in one word | the same two words. A heap environment is a counted object |
| Captured `var` | a pointer into the frame, or `E4028` | a counted cell when a closure that may be stored captures it and it is assigned after the capture; otherwise a copy |

Closures need care. A callee may store any function value it is given, so the caller cannot know whether an environment may live in its frame. The compose runtime's answer generalizes. A closure the composition keeps is built in the frame today and copied to the heap, through the descriptor's `duplicate_environment` entry (`prism-runtime/src/function_value.rs`), only when it is stored. The target does that at every store, and the copy retains what it holds. That keeps `list.count { ... }` and unchanged composable calls free of allocation with no escape inference. A captured `var` must then be boxed up front whenever its closure may be stored. Kotlin's `inline fun` is the explicit, signature-level way to say that a lambda parameter is not stored; it replaces `escaping` with the opposite default and puts nothing inferred in the ABI.

### Counts in the MIR

Lowering already marks every operand `Copy` or `Move`, emits a `Drop` where a scope ends, and `elaborate_body` removes drops of moved values and guards conditional ones with flags. The count pass replaces it:

- a `Copy` of an object into an owning position (a binding, a field, an element, a capture of a heap environment, a returned value) is preceded by `Retain`;
- `Drop` of an object is a release: decrement, test, and a call through the descriptor at zero;
- a fresh result or construction moves into its consumer, as temporaries do today.

Removals, in order of cost:

1. **Borrowed parameters and receivers.** A convention, no analysis. Results and constructor arguments are owned.
2. **Borrowed reads.** A local, a parameter, or a path of `val` fields from one is passed without a count. This is syntactic.
3. **Last-use moves.** One backward liveness solve per body turns the last owning `Copy` of a local into a `Move`, and the existing elaboration removes or flags its drop.
4. **Frame environments**, as above.

An argument read from a `var` field, an element or a captured cell is retained for the call, because the callee can reach a write that frees it. That pair replaces the field guard. Not planned: loop hoisting, uniqueness and reuse, and any inference of ownership from a body, which would put body facts into the ABI hash and break compilation avoidance.

### Glue and hooks

`clone_share_inline` and `drop_share` become retain and release with the header offset changed. Drop glue per type stays and is reached through the descriptor. A drop hook becomes a class destructor, called by `call_hook` as today before the fields are released; release must become iterative, since today a long chain ends in "stack overflow". Clone hooks, clone glue of boxes and lists, and `prism_rt_string_clone` go.

### Generic instances

Today an instance is keyed by its record and its type arguments (`plan_instances`, `instantiate`). In the target the key is the record and each argument's **representation class**: one class for every object type, one per inline value type. "Per value layout", as the hypothesis says, is not enough: two values of one layout can differ in copy, drop and equality. Inside the object instance, copy and release are uniform, and `==`, hashing and text go through the descriptor. Pointers may be null in it, which replaces the flattening of nullable arguments for objects.

The todo app needs 25 instances and gains nothing, since each generic meets one object type. The gain grows with the number of model classes: instances go from generics times classes to generics, and an object instance in the build cache serves every program, so library generics are compiled once per machine.

### Compose

`is_keepable` accepts every type: objects are kept as a pointer with a share and compared by identity; values and strings by `==`; function values by their environments, as today. `prism_compose_keep_share` already has the right contract ("the same share again keeps the slot as it is, another one is counted and stored, the old one released at the end of the pass"). The durable, share and moved keep kinds, `keep_value`, `kept_argument`, `Source::Different`, keepers and `E4037` go. A kept object needs no block of its own, where every typed slot allocates one today.

In the library, `MutableState<T>` becomes a class whose `value` returns a copy or a share rather than `&T`. That removes `keepForReaders`, `@ObservableRead` and the access brackets around every state read. `@Embedded` waits for interfaces.

### Hot reload and the build cache

Type fingerprints keep their structure; the marker is replaced by the declaration kind. Each object carries its descriptor, and old modules stay mapped, so an object created before a reload is always released by the glue of its own layout. A slot whose type's fingerprint changed is reset, as today. Slot contracts lose capture modes and "how the environment is held".

The ABI hash loses markers, marker parameters, receiver modes, `escaping`, `Ref`, `Heap`, `Rc`, keeper and clone-hook flags; it gains the declaration kind and `inline`. Because the convention is fixed, it still covers no body. A file that only passes an object along no longer needs its definition.

## 3. The staged plan

What the fixtures hold today:

| Expected error | Cases | Feature used | Cases |
|---|---|---|---|
| `E5001` | 57 | `&mut` | 171 |
| `E5003` to `E5008` (30, 25, 11, 16, 27, 15) | 123 | `Rc<` | 30 (41 with `Rc(`) |
| `E5009` | 10 | `Heap<` | 110 (125 with `Heap(`) |
| `E4017` | 76 | `.clone()` | 112 |
| `E4022` | 10 | `escaping` | 44 |
| `E4028` | 7 | `consuming` | 43 |
| `E4037` | 7 | `Copy` or `Clone` marker | 266 |
| any of these | 290 | any `&` in a type or expression | 800 |

A further 137 cases declare a `mut fun` and 41 snapshot a `field accessed while borrowed` error. Cases that expect one of the errors or use `&mut`, `Rc`, `Heap`, `.clone()`, `escaping`, `consuming` or `unbox()`: 698 (25%). Adding any `&` and the markers: 1,264 (45%). Of the 144 cases expecting `E5001`, `E4017` or `E5005`, 121 use `String` as their single-owner value. There are 296 MIR, typed-tree and layout snapshots.

Each stage is one to five change packets, and every commit keeps `cargo test --workspace` green because stages 0 to 6 add or convert and only stage 7 removes. Sizes are estimates.

| Stage | Delivers | Deletes | Fixtures invalidated | Size | Main risk |
|---|---|---|---|---|---|
| 0. Spikes and allocator | A faster first frame; the numbers that retire risks 1 and 4 | nothing | none | +400 | low |
| 1. Object header and descriptors under `Rc` | Leak reports that name the type | nothing | at most 15 layout snapshots | +800 | low |
| 2. `class`, and function values that can be shared | Objects shared freely and captured by lambdas; callbacks typed `() -> Unit`; no `E5001`, `E4028` or `E4037` on objects | nothing | none; about 200 added | +4,500 | objects beside borrows |
| 3. Strings and collections as objects, maps and sets | No `.clone()` on strings; `mutableListOf`, maps, sets | string clone, inline list layout | the 121 string cases become accepted programs; up to 69 list cases edited; up to 276 snapshots re-blessed | +4,500, −800 | widest churn; runtime layout |
| 4. Compose keeps by sharing; state library, toolkit signatures and apps ported | `todo: Todo`, `onClick: () -> Unit`, `remember { Model() }`; apps with no memory syntax, so gate 1 can be measured | `keepForReaders`, kept values | up to 207 (170 use state, 37 a function reference); 13 composed snapshots | +2,500, −600, 700 lines of Prism | frame regressions |
| 5. The count optimizer | Speed: last-use moves, borrowed reads | nothing | 24 elaborated snapshots | +1,200 | unsound removal |
| 6. Shared generic instances | Less code to generate, more cache hits | per-class instances | 7 instance snapshots, cache tests | +1,300, −300 | dispatch through descriptors |
| 7. The deletion, in five steps, each removing a feature and then the rules it was the last client of: `Heap`, written `Rc` and `.clone()`; mutable structs, `&mut`, `mut fun` and the guard; `&`, function references, `escaping`, then durability, keepers and the judge; markers and moves; the specs and the ABI | Nothing new: the concepts leave the language, the diagnostics and the documents | about 12,000 lines, two specs, twelve error codes | the remaining 169 error cases converted or deleted; about 800 rewritten by a codemod | +500, −12,000 | weakened tests |

Three rules make the hybrid period sound. First, a class is lowered as today's share of a struct, so a program mixing objects with borrows is judged by the machinery that already handles `Rc<struct>`, guard included. Second, counting starts naive (every owning use retains, every scope end releases); stage 5 only removes, and each removal is checked by a differential run of the 880 executable fixtures. Third, a rejected program is converted, not deleted: `// expect: E5001` becomes `// expect: ok` with `// run: 0` and its output. Those 290 cases are the best regression suite the new model can get.

The system invariant "zero hidden reference counting" (`AGENTS.md` §2, `system-invariants`) must change before stage 2. That is a decision-log entry.

### The alternative: a new middle end beside the old one

Build a second type checker mode, MIR builder and count pass behind a flag, port the fixtures, switch, delete the old.

For it: no hybrid semantics, and the final checker is not shaped by a transitional lowering.

Against it:

- Most of what would be duplicated does not change: inference, generics, operators, patterns, extensions, compose checks, control flow, code generation. About 6,000 of the type checker's 24,032 lines and 1,000 of the MIR's 13,454 are ownership-specific.
- The bundled library is checked by the same compiler as user code, so a second pipeline needs a second library or must accept the old dialect anyway.
- Phase 2 features (interfaces, smart casts, collections) would have to land twice or wait.
- The switch is one commit that changes 1,264 fixtures, the library and the examples at once.

The prior-art study warns against keeping two models alive. That warning is about released languages and their ecosystems. Here the hybrid lives only inside an unreleased compiler, the guide documents the target alone, and two pipelines would be two models alive in a worse place.

**Recommendation: one pipeline, staged as above**, with one thing built beside the old: the count pass is a new module next to `elaborate.rs`, and the judge keeps running on bodies that still hold references until stage 7 deletes it.

## 4. Measurements

`prism-runtime` allocates through Rust's global allocator (`std::alloc::alloc` in `prism_rt_allocate`), which in the `prism` binary is `CountingAllocator` over `System`: macOS's `malloc`, plus a relaxed atomic load at each of the two layers.

| Operation | Cost |
|---|---|
| Non-atomic increment and decrement with zero test, 1,000 objects in turn | 0.32 ns per pair |
| The same, all retained and then all released | 0.53 ns |
| The same object back to back (a dependency chain through memory) | 1.1 to 2.6 ns |
| Atomic pair, for comparison | 3.2 ns |
| `Rc` clone and drop in Prism today (`shares.prism` against `share_borrows.prism`) | 1.11 ns |
| A closure taking a share today (`share_captures.prism`) | 2.6 ns |
| Guarded field access, begin and end (`guarded_borrows.prism`) | 3.88 ns |
| A call returning a borrow, with its bracket (`returned_borrows.prism`) | 3.08 ns |
| Allocate and free, 32 to 128 bytes, system allocator through the runtime's entry shape | 13.6 to 16.4 ns per pair |
| The same with a per-thread size-class free list | 1.5 ns (2.0 ns for bursts of 1,000) |

The pool is a hand-written fast path, the best case of any size-class allocator. `prism_rt_free` already takes the size so that one can be dropped in.

The 1,000-item screen today (`examples/apps/todo/large.prism`, headless, single runs):

| Frame | Recomposition median | Frame median, p99 | Allocations |
|---|---|---|---|
| First | 6.3 ms | 7.2 ms | 97,344 (95,270 stay live) |
| Toggle, paced | 0.20 ms | 1.48 ms, 3.59 ms | 13 |
| Typing, paced | 1.22 ms | 1.86 ms, 3.13 ms | 4 |

Under the hypothesis, read from `screen.prism` and its composed MIR:

- **Typing frame.** `TodoScreen` reruns and 1,000 rows skip. Per row: one pair for the loop's element; `todo.id`, `shows(todo)` and `TodoRow(todo, ...)` are borrowed reads; the `onRemove` closure is built in the frame and compared with the kept one. That is about 1,000 pairs, 0.3 to 0.5 µs, and no allocation. What disappears per row: two access-depth brackets and an access end around `filter.value` (about 3 ns), and the `keep_share` and `keep_value` calls. The frame gets slightly cheaper.
- **The same frame with no removals** (every use retains, every closure is allocated): about 6 pairs and 2 allocations per row, so 6,000 pairs and 2,000 allocations: about 3 µs plus 29 µs (3 µs with a pool), 2% of the frame.
- **Toggle frame.** `LeftCount` walks the items: 1,000 pairs, 0.5 µs against 0.20 ms.
- **First frame.** About 8 retains per row (the row's slot, three environments, the title in its node, the callback in its button): 8,000, under 10 µs of 6.3 ms. Allocations stay near 97,000: a `Todo`, its title and its state are three allocations in both models. The allocator is the lever: at 7 to 10 ns each (an estimate from the pair), the first frame spends 0.7 to 1.0 ms in `malloc`.

Against gate 3: counts are under 0.1% of the 4 ms budget with the cheap removals and under 1% with none. Frames that change nothing run no code and still allocate nothing. The p99 margin (3.1 to 3.6 ms today) is set by event dispatch and the display list, not by memory management.

## 5. Compile time

`prism run --timings` on the same app, cache off: front end 17.5 ms, code generation 30.3 ms, linking 0.8 ms, 49.5 ms to `main`. `compile_timing` splits the stages; at 4,096 items, in milliseconds:

| Shape | type | mir | borrow | compose | lower | clif |
|---|---|---|---|---|---|---|
| `ui-calls` | 66 | 55 | 237 | 53 | 207 | 232 |
| `kept-callbacks` | 115 | 100 | 387 | 96 | 498 | 1,247 |
| `durable-arguments` | 102 | 77 | 313 | 96 | 307 | 686 |
| `guarded-field-accesses` | 83 | 70 | 292 | 1 | 159 | 529 |

`borrow` is the largest front-end stage on every UI shape: half or more of the front end, 15% to 27% of the total.

A profile of `prism check` on 24,000 `kept-callbacks` composables (144,009 lines, 5.7 s, 3,735 samples) splits it. The borrow checker takes 1,795 samples (48%). Inside it, the judge takes 1,035 (`check_body` 300, `check_conflicts` 257, the loan flow 263, `BorrowSet::gather` 92, capture modes 69, escapes and returns 54), liveness 121, and what the hypothesis keeps 543 (`elaborate_body` 192, `MoveData::gather` 172, the two initialization solves 179). Outside it, `kept_argument` takes 216 of the MIR's 470, guarded fields 64, `decide_durability` 41 and `decide_captures` 47 of the type checker's 445.

**Disappear:** loans, loan flow, conflicts, escapes, returned-borrow elision, capture-mode inference, the use-after-move check, durability, kept arguments, access records: about 1,380 samples, 37% of that check. **Appear:** one liveness solve over object locals and the insertion walk, about what liveness costs today (3% to 5%); descriptors in code generation (one static record per class per unit).

By stage, as estimates on UI code: stages 1 to 4, front end +1% to +3% (class checks, naive counts) with code generation flat (guard calls leave where state reads stop borrowing, retains arrive inline); stage 5, front end +3% to +5%; stage 6, code generation down with the number of model classes, nothing for the todo app; stage 7, front end −30% to −40%. For the todo app that is a front end of about 11 to 12 ms instead of 17.5 ms.

Gate 4 asks for 100,000 lines checked in 2 s. The profiled shape runs at 4.0 s per 100,000 lines today and would run at about 2.7 s. The model closes about two thirds of the gap; the rest needs the parallel Phase 2 of `docs/architecture.md`. New `compile_timing` shapes are due with stage 2 (`class-objects`), stage 5 (`last-use-moves`) and stage 6 (`shared-instances`).

## 6. Verdict

**Go, with changes.**

1. **Fixed conventions.** Borrowed parameters, owned results and constructor arguments, nothing inferred across a function boundary. This keeps the ABI hash free of bodies.
2. **Closures stay two words and are promoted on store**, with `inline` for parameters that are not stored. One-word object closures would cost an allocation at every call that takes a lambda.
3. **No mutable value types**, in the library either. A `struct` with `var` fields is the last client of `&mut`, exclusivity and the guard; keeping it keeps 4,573 lines of judge. The library loses nothing: its only such structs are the state types (`State.stored`, `SnapshotStateList.items` and `length`), which become classes, and its only `mut fun`s are six list intrinsics and three drop hooks.
4. **Strings and collections become objects before anything is deleted.** Until then a class can hold a single-owner value, and only today's guard makes that safe.
5. **The allocator first.** It is worth ten times more per operation than every count removal together.
6. **Instances per representation class**, not per layout.
7. **Scope-end release** through the existing drop elaboration, not release at last use.

### The five biggest technical risks

1. **Cycles.** Closures that capture a model which holds them, and parent links, leak under counting. Retire early: stage 0 ports the reference apps and a few Compose samples onto today's `Rc`, whose cycles `--check-allocations` already reports, and counts them. Stage 1 gives the descriptor its trace entry so a collector needs no layout change.
2. **Objects beside borrows during stages 2 to 6.** A wrong interaction is a use after free. Retire early: the lowering as `Rc<struct>`, a program-generating fuzzer under `--check-allocations` and a sanitizer build from stage 2 on (gate 2 needs it anyway), and `verify_elaborated` extended to check that counts balance on every path.
3. **Unsound count removal.** A borrowed read whose owner a callee overwrites, or a destructor that re-enters. Retire early: naive insertion is the reference; each removal ships behind a switch, and the 880 executable fixtures must give the same output and pass the allocation check both ways.
4. **Skipping.** If closures are allocated on every pass, or compare unequal, 1,000 rows stop skipping and the typing frame leaves its gate. Retire early: stage 0 writes `large.prism` by hand as the target would lower it (every model an `Rc`, every capture a share) and records allocations and recomposition per frame. Stage 4's exit test is `app_frame_timing` at or below today's 4 allocations and 1.3 ms.
5. **Stage 7's churn.** 1,264 cases and 296 snapshots change, and a blind bless can turn a test into a tautology. Retire early: write the codemod in stage 2 and run it on the examples and fifty cases; convert error cases to accepted programs as their type becomes shared (stages 3 and 4) so that stage 7 is mostly mechanical; bless per spec with a reviewer.

Smaller ones: release must be iterative before long chains of objects are common; `==` in shared instances costs an indirect call; the string layout change touches every text entry point of `prism-ui`.

### Features with no place in the target

| Today | Replacement |
|---|---|
| `Rc<T>`, `Rc(value)` | every class |
| `Heap<T>`, `unbox()`, `E4023` on recursive types | classes are already indirections; a recursive enum's payload is boxed by the compiler |
| `.clone()`, clone hooks, `Copy` and `Clone` markers | sharing is implicit; `copy()` on data classes, `toList()` and `toMutableList()` on collections |
| `&T` and `&mut T` parameters; `(&T) -> R` callbacks in `/prism/collections` | plain `T`, `(T) -> R` |
| `mut fun`, `consuming fun` (`List<T>.filter`) | methods of classes; `filter` returns a new list |
| the cursor protocol's `next(cursor: &mut Int)` | Kotlin's `Iterator<T>`, with an index-loop intrinsic for lists |
| `escaping` | `inline fun` on library helpers; other lambdas may be stored |
| function references `&() -> Unit` | `() -> Unit` |
| struct with `var` fields | `class`, or a `data class` of `val`s with `copy` |
| `@Keeper`, `@ObservableRead`, `keepForReaders`, `structurallyEqual` | nothing; `==` |
| `@Embedded` (`MutableState` over `State`) | an interface, once Phase 2 has them |
| drop hooks on any struct | a destructor on library classes |
| the field guard, `field accessed while borrowed` | a count pair around the call |
| `E4017`, `E4022`, `E4028`, `E4037`, `E5001`, `E5003` to `E5009` | retired |

### Not verified

The split of first-frame allocations between Prism code and the Rust runtimes; the frame figures beyond single runs; every size in section 3; the percentages of section 5 beyond the one profiled shape; and how many of the 290 error cases make sense as accepted programs.
