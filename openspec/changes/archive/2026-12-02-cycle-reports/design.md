# Design: cycle-reports

## Context

**Baseline.** Originally drafted against `main` at `bb32efc7` (2026-11-19). Under `--check-allocations` the runtime records each live object with its creation site, and at exit lists what is live and the cycles among it, found by calling each object's trace entry (`execution`, "Reference Cycles Are Reported": a shortest path per cycle, cut after 8 objects, 10 cycles). A path names types and creation sites, not properties. References held by the composition runtime, by handler entries and by frames are not traced. D-024: the report is the tracer of today's exit report, run in development, freeing nothing.

### Reconciliation with `main` (`1fac9cae`)

Between `bb32efc7` and `1fac9cae`, `shared-function-values` (Groups 1–6), `property-delegation`, `kotlin-collections`, and `state-objects` landed:

- **Closures are traced objects.** Function values are now single-word references to closure objects (`CLOSURE_FLAG = 1 << 7`, `ClosureTable`, `prism_rt_closure_trace`, `OBJECT_LAYOUT_VERSION = 7`). Closures live statically (`STATIC_BIT`), in a frame (`FRAME_BIT = 1 << 8`), or on the heap. Cycles through heap closures are therefore visible today — not deferred.
- **Part closures (`PART_FLAG = 1 << 9`, `PART_BIT = 1 << 63`).** A closure written inside a class that captures `this` can be stored in its own owner without retaining the owner (`owner` lives uncounted at capture offset 0). Every *outside* holder of a part closure retains both the part closure and its owner (`prism_rt_function_value_retain` / `release`). D1's inside-count calculation MUST therefore match the exact refcount accounting:
  - Always extract reference counts with `prism_object::reference_count(word)` so `PART_BIT` (bit 63) and flag bits 0–15 are stripped.
  - Count `owner` as referenced by holder `X` when `X != owner` holds part closure `P` (or when `X == owner` holds `P` through a word `Any?` or struct field where promotion/conversion took an outside share), and never double-count `owner` when both `prism_rt_word_trace`/`prism_rt_trace_function_outside` and `Graph::of` observe `P`.
  - Treat `STATIC_BIT`, `FRAME_BIT`, and `DESTROYING_BIT` live objects as outside roots, and skip any analysis pass while `DESTRUCTION.active` is set (dead objects queued for iterative destruction overwrite their count words with link pointers).
- **Precompiled library descriptors (`ArrayList`, `SnapshotMutableStateImpl`, etc.).** The bundled library is compiled with default codegen settings (cycle reporting off), so precompiled descriptors carry no property-name metadata (`FIELD_NAMES_FLAG == 0`). Paths through precompiled objects print without a property suffix (matching D3's `ArrayList -> ...` example), and user subclasses of precompiled classes (such as `Exception`) fall back to the superclass trace slot when the superclass has no field-name table.
- **Delegated properties and object expressions.** Delegated properties store their delegate in `<prop>#delegate` and object-expression captures in `<name>@capture` / `<name>@outer`; D4 strips those synthetic suffixes for display and does not suggest them as `@Weak` properties.
- **`weak-references` has not landed yet.** `WEAK_BIT` (bit 1) remains reserved and `@Weak` is not parsed yet; D3's help text still recommends `@Weak` per `proposal.md`, and Wave 2's `@Weak` negative assertions wait on `weak-references`.
- **Count-word bits 4–7 (`COLLECTOR_MASK = 0xF0`).** Still documented in `prism-object` as collector marks; updated to reserved with no collector.

## Goals / Non-Goals

**Goals.** A developer who writes a cycle sees it within a second of it becoming garbage, with the line to change. No cost in a run without the flag. No change to generated code.

**Non-Goals.** Freeing anything. Running in a release or ahead-of-time build. Leaks that are not cycles (a listener never removed is alive by a real reference: the exit report lists it). Suggesting where to dispose.

## Decisions

### D1. The analysis is one pass over the live objects, on the side

For each live object, count the references to it that the trace entries of all live objects show: its **inside** count. An object whose count is above its inside count is held from outside (a frame, the composition, a handler, a static): a root. Everything a root reaches through trace entries is alive. What is left is garbage that only counting keeps: it is made of cycles and what they hold. The pass is linear in the objects and their references, keeps its numbers in a table of its own, and writes no count word, so a program cannot observe it and an error in it cannot free anything.

It is conservative by construction: a reference the tracer cannot see (for example, a foreign holder or an untraced legacy environment) looks like an outside holder and hides a cycle rather than inventing one.

Rejected: recording candidates where a count falls without reaching zero (Bacon and Rajan), which is what a collector needs to be incremental and would put a branch on every release in development code; trial deletion in place, which writes counts.

*Compile time:* none.

### D2. When it runs

At exit of a checked run, as today (and at exit of a `--watch` run before `end_object_run()`). In a `--watch` session and in a checked run of an app: when the program has been idle for half a second (`500 ms`) after any allocation, destruction, UI event, composition pass, side effect, or reload since the last pass; never twice without activity between, so an idle app stays idle (`App::run` splits once into `run_untracked` with zero added instructions and `run_tracked` which blocks indefinitely in `next_event()` once the single idle pass for the current `object_activity()` has run). `object_activity()` combines `ObjectTable::{made, freed}` with explicit `record_object_activity()` calls (neither inlined count decrements nor `prism_rt_object_release` / `prism_rt_word_release` touch activity counters, keeping release paths at zero added instructions when cycle reporting is off). In non-UI programs without frames, `record_object()` arms a deferred doubling check (starting at 1,024 live objects) delivered via `stack::interrupt()` at the next `glue == 0` function-entry safe point (disabled while `reload::defer_to_reload_points` is active in UI apps). On demand: a `cycles` line on `--watch` stdin, in a `--events` script, or via `after line N: cycles` / `after exit: cycles` in `--edits`.

### D3. What it prints

Each cycle once per session, on stderr, when first found:

```
cycle: 2 objects that only each other keep alive (120 bytes with what they hold)
  main::Comment (main.prism:12:17) .replies -> ArrayList -> main::Comment (main.prism:14:21) .parent -> main::Comment (main.prism:12:17)
  = help: mark one reference of the cycle '@Weak', for example 'parent' of 'main::Comment', or clear it when the owner is done
```

The path is the shortest expanded path, as in the exit report, with the property each step goes through; a part closure held through an outside holder (`List`, `MutableState`, `Holder`, `Any?`, struct) expands into `holder .prop -> () -> T (<site>) .this -> owner` and is counted in the cycle's objects and bytes. The help names the property on the path whose type is a nullable class or interface, choosing the last such step visible within the first 8 steps (`REPORTED_PATH`) before falling back past `...` (a back link is usually written after the forward one); when the step is a lambda's capture of `this` (including a bypassed part closure), it writes `'@Weak { ... }'` instead. Retained bytes sum the unreachable traced objects reachable from the cycle (`NO_CYCLE_FLAG` leaf fields such as `String` or `IntArray` are not visited by class trace entries). An object reported is remembered until it is freed, so a cycle is not printed again. The exit report keeps its form and gains the property names.

### D4. Property names beside descriptors

In a run with the report on, the backend emits for each class and closure descriptor the names of its traced properties, in trace order, as static data the report reads; a run without it emits none. The code key of a unit includes the switch, so the cache holds both forms apart.

*Compile time:* a few bytes of data per class in development runs.

### D5. Bounds

| What | Bound | Measured (release, Apple Silicon) |
|---|---|---|
| A run without `--watch` or `--check-allocations` | no instruction added; frame records and cold start equal | **Met** (+0 instructions added on flag-off release/alloc/free/frame paths; `App::run` dispatches once to `run_untracked`): `app_frame_timing` 8/8 allocation records equal, 14/14 latency & stability targets met (`counter click` 46,175, `todo toggle` 3,732,446, `todo typing` 1,888,021, `counter empty click` 9,833, `todo empty click` 1,492,930, `todo resize` 19,209,609); `cold_start_timing` `println` 43.0 M; `compile_timing` 0 instruction-growth misses across 133 shapes, `class-objects` -0.13% |
| The registry of live objects in a `--watch` session | measured first; at most 10% of a frame's instructions, or the report becomes a switch of the session that is off by default | **Met — enabled by default in `--watch`.** See measurements below: steady-state frames `+0.001%` to `+0.649%`; even the 1,000-item initial composition frame (~111k objects) `+7.532%` |
| One pass | 50 ns an object (about 6 ms for the todo app's 111,000), at idle | **Met** (`cycle_report_timing::d1_pass_speed_on_111k_objects`, release median of 11): **37.0 ns/object** (`4.106 ms`) clean on 111,000 live objects; **37.1 ns/object** (`4.121 ms`) with a 2-object cycle |
| A session with no activity | no pass | **Met (0 passes, 0 wakeups):** enforced via `object_activity()` + `record_object_activity()` and `App::run_tracked` blocking indefinitely in `next_event()` once the single pass runs; verified via `cycle_pass_count()` in `d2_headless_app_idle_trigger_fires_once_and_not_on_second_pause`, `window_host_app_idle_cycle_pass_runs_once_and_never_without_activity`, and session fixtures `reported-once` / `a-watch-session-runs-no-pass-without-activity` |

#### Final Measurement: Live-object registry in `--watch` (`cycle_report_timing::watch_registry_overhead`)

Measured in release mode on the final Groups 1–5 code (5 interleaved runs per session, fresh subprocess per run, `allocation_counter` off so the baseline runs on the real uninstrumented `INSTRUMENTED = false` pool fast path, and the tracked run uses `TRACKING_OBJECTS = true, CHECKING = false` with `PointerHasher`, inline `ObjectsStore` spinlock, table-local `made + freed` activity counts, `ThreadId` skipped outside `--check-allocations`, doubling disabled inside UI apps, and direct program-thread pool reuse):

| Session | Median off (insns) | Median on (insns) | Median delta | Max off (insns) | Max on (insns) | Max delta |
|---|---:|---:|---:|---:|---:|---:|
| `todo/large` — first frame (~111k objs) | 132,906,831 | 142,917,282 | **+7.532%** | 132,906,831 | 142,917,282 | **+7.532%** |
| `todo/large` — toggle (100 frames) | 3,732,553 | 3,732,969 | **+0.011%** | 134,920,051 | 145,180,455 | +7.605% |
| `todo/large` — typing (100 frames) | 1,881,124 | 1,881,621 | **+0.026%** | 134,981,635 | 144,684,097 | +7.188% |
| `todo/large` — resize (40 frames) | 19,209,583 | 19,213,053 | **+0.018%** | 132,772,200 | 142,686,649 | +7.467% |
| `todo/large` — empty click (50 frames) | 1,492,170 | 1,492,179 | **+0.001%** | 131,647,137 | 142,169,858 | +7.993% |
| `todo/main` — add 20 items | 135,861 | 136,743 | **+0.649%** | 674,705 | 759,501 | +12.568% |

*(Progression on `todo/large` first frame: initial SipHash + `ThreadId` + `Mutex` was `+19.700%`; `PointerHasher` + pool reuse brought it to `+9.848%`; replacing `std::sync::Mutex` with an uncontended `ObjectsStore` spinlock, folding allocation/free activity into `ObjectTable::{made, freed}`, and disabling doubling inside UI apps lowered it to `+7.532%`.)*

**D5 decision:** Every session — including the worst-case 111,000-object first frame (`+7.532%`) — is comfortably below the 10% threshold (steady-state frames are `<= 0.65%`, and `<= 0.03%` on `todo/large`). Live-object tracking and cycle reporting are therefore **on by default in `prism run --watch`**.

#### Final Groups 1–5 Release Verification (Flag Off, `PRISM_ASSERT_TIMING=1`)

- **`app_frame_timing` (quiet machine — 15% other CPU):** 8/8 median allocation records equal (`2, 2, 3, 2, 3, 0, 0, 0`), 14/14 latency & stability targets met (first frame cold 18.730 ms <= 25 ms, warm 6.002 ms <= 20 ms, counter median 0.002 ms, todo toggle recomposition 0.013 ms, todo typing recomposition 0.001 ms, todo resize p99 1.187 ms <= 4 ms). Instructions (flag-off fast & slow paths unchanged, +0 instructions added): `counter click` 46,175 (-29.46% lighter than stale record), `todo toggle` 3,732,446 (+0.53%, met), `todo typing` 1,888,021 (-69.40% lighter than stale record), `todo toggle paced` 3,745,812 (+0.89%, met), `todo typing paced` 1,906,112 (-69.11% lighter than stale record), `counter empty click` 9,833 (-0.07%, met), `todo empty click` 1,492,930 (+0.09%, met), `todo resize` 19,209,609 (+7.83%, pre-existing open miss).
- **`cold_start_timing` (5 runs, `PRISM_CACHE=off`):** `println` 43.0 M (1.30 ms; bound 45.0 M — met), `todo` 227.1 M (19.10 ms; pre-existing over 207.0 M bound since `property-delegation` added 6 `State.getValue`/`MutableState.setValue` instances at `e8d20406` -> 226.8 M), `todo-warm` 93.1 M (5.46 ms), `list` 228.8 M (19.22 ms), `map-set` 251.6 M (21.28 ms vs 250.0 M bound, same pre-existing `property-delegation` instances).
- **`compile_timing`:** 0 instruction-growth misses across all 133 shapes in `every_stage_compiles_in_linear_time` and `instances_are_collected_in_linear_time`; `library_imports_cost_per_file`, `member_files_cost_per_file` (80,643 insns vs 300,000 bound), `programs_of_many_files_compile_in_linear_time`, and `the_precompiled_library_loads_in_linear_time` all pass. 9/10 construct records within -0.13%..+1.36% (`class-objects` 6,041,276, -0.13%); only pre-existing `many-closures` 612,154 vs 509,670 (+20.11% from `shared-function-values`) over record. (Wall-clock time misses occurred only because the 7 tests ran across parallel threads.)
- **User guide:** `docs/guide/cycles.md` (linked from `docs/guide/prism-for-kotlin-developers.md` §5 and §10); all 5 Prism snippets and 3 stderr blocks verified verbatim with `prism fmt --check`, `prism check`, `prism run --watch`, and `prism run --check-allocations`.

*Safety contract (`D2`):* `prism_runtime::report_new_cycles()` dereferences raw object headers, fields, `TypeDescriptor`s, and `TraceFieldTable`s without holding `OBJECTS`, and checks thread-local `DESTRUCTION.active` and `ANALYZING`. Callers invoke it only (1) on the active program thread at an idle/function-entry safe point outside destruction, or after `finish()` completes and the run is quiescent — enforced at runtime by an assertion against `ObjectTable::owner_thread` / `run_active` — and (2) while the owning `Program` / `CompiledProgram` is still alive (`WatchSession` calls `clear_tracked_objects()` before restarting or dropping `Program`).

### D6. Staging

1. Deltas; the registry's cost in a session measured. 2. The pass (D1) behind the exit report, replacing its cycle search, with the existing scenarios unchanged. 3. Property names (D4) and the new lines (D3). 4. The session's trigger (D2). 5. The study's three shapes as session fixtures (the cycle is printed after the screen closes); the guide's page.

## Risks / Trade-offs

- **The registry may cost too much to be on by default in a session.** D5 decides by measurement; sampling creation sites is the fallback.
- **A cycle through a lambda is now visible** because `shared-function-values` Groups 1–6 landed (`prism_rt_closure_trace`, part closures); only untraced foreign/legacy holders remain invisible by design.
- **The suggested property may be the wrong end.** It is a suggestion; the path is printed whole.

## What a reviewer should attack

1. A false report: any counted reference the trace entries do not show must look like an outside holder. Try the composition's slots, handlers, the toolkit's nodes, values on the stack during the pass, statics, objects under construction.
2. The pass running during a reload, during destruction, and in a program that raises.
3. That a run without the flag is bit-for-bit what it was.

## Open Questions

1. Whether the report should also run in `prism test` once it exists. Recommended: yes, failing a test that leaves a cycle.
