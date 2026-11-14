# Proposal: pool-allocator

## Why

Stage 0 of the memory-model migration ([`docs/design/memory-model.md`](../../../docs/design/memory-model.md), [`studies/migration.md`](../../../docs/design/studies/migration.md) verdict item 5): the target model makes every class instance, string, collection and stored closure its own allocation, and today an allocation and its free cost 15 to 16 ns, because `prism_rt_allocate` and `prism_rt_free` go through Rust's global allocator to the system's `malloc`. A per-thread free list by size class costs under 3 ns, and `prism_rt_free` already receives the size so that one can be dropped in.

Measuring first corrected the study's picture of today's apps: of the 97,344 allocations of the 1,000-item app's first frame, only 6,022 are made by generated code. The other 91,322 are the Rust allocations of the compose and UI runtimes (groups, slots, nodes, records), which reach the same `malloc` through the same global allocator. A pool behind `prism_rt_allocate` alone would leave 94% of them where they are.

## What Changes

- **A pool allocator in `prism-runtime`**: requests of at most 1,024 bytes aligned to at most 16 come from the calling thread's free lists, one per size class (24 classes), carved from 64 KiB chunks obtained from the system; larger requests go to the system allocator as before. Blocks have no header: the free is told the size.
- **`prism_rt_allocate`, `prism_rt_free` and `prism_rt_reallocate` use the pool directly**, in every binary that links the runtime. Their signatures do not change, so generated code does not change.
- **The `prism` binary's global allocator becomes the pool** (under its counter), so the compose and UI runtimes and the compiler allocate from it too. `--frame-stats` counts exactly what it counted: one per allocation and free of the program thread, the pool's chunks not at all.
- **Frees are correct on any thread.** A block joins the list of the thread that frees it; a list over its limit gives half to a pool the threads share, a thread that ends gives everything, and the program's thread parked after a runtime error under `--watch` gives its free memory to the next run.
- **Freed memory is kept**: chunks are never returned to the system, and a free block stays in its size class. The trade-off is stated in `design.md` (D5).
- **`--check-allocations` makes a use of freed memory show**: allocations are filled with `0xAA` before the program gets them and with `0xDD` when freed, freed memory waits in a quarantine instead of being given again at once, a reallocation always moves, and a write to freed memory is reported as `allocation check: freed memory was written` with status 102. Leaks and invalid frees are reported exactly as today.
- **A benchmark**, `allocation_timing`, measures an allocation and its free in a Prism program against a 6 ns target.
- **Not in scope**: returning memory to the system (a trim between frames), inlining the allocation fast path in generated code, object headers (`object-headers`), arenas inside the compose and UI runtimes.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `code-generation`: the runtime's allocator: the pool, its size classes, frees on any thread, what happens to freed memory, the `prism` binary's own allocations, and the cost target.
- `execution`: what `--check-allocations` does to fresh and freed memory, the report of a write to freed memory, and runs after a stopped run under `--watch`.

## Impact

- `crates/prism-runtime`: a new `pool` module; `allocation.rs` (entry points over the pool, fills, quarantine, the new report), `allocation_counter.rs` (the counter over the pool), `panic.rs` (the parked thread releases its cache). Still no dependency.
- `crates/prism-cli`: the global allocator's documentation, fixtures, the `allocation_timing` benchmark and its programs.
- `crates/prism-codegen`, `crates/prism-compose`, `crates/prism-ui`, `crates/prism-desktop`: no source change; in the `prism` binary their allocations come from the pool.
- No compiler stage changes, so no `compile_timing` shape is added; the compiler's own allocations get cheaper.
