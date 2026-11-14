# Tasks

Fixtures go under `crates/prism-cli/tests/fixtures/<spec>/`, one case per scenario, named after it, as the header of `fixture_tests.rs` describes; executable cases run under `--check-allocations`. Scenarios whose WHEN is a Rust test are Rust tests of `crates/prism-runtime`, named after the scenario.

## 1. The pool (D1, D2, D4, D5)

- [x] 1.1 Add `crates/prism-runtime/src/pool.rs`: size classes and their table, the thread cache (lists, limits, a region per class), carving from 64 KiB chunks of `std::alloc::System`, one class per chunk (D2, after measuring one region for every class), the shared pool of chains and regions under a spin lock, the exit guard, `release_thread_cache`, `allocate`, `free`, `reallocate`, `chunk_bytes`, and `PoolAllocator` as a `GlobalAlloc`.
- [x] 1.2 Rust tests in `crates/prism-runtime/tests/pool.rs`, serialized: "Requests map to size classes", "Blocks have no header", "Blocks of a class are next to one another", "A loop reuses one block", "A reallocation within a class keeps the address", "A block freed on another thread is reused", "A thread that only frees keeps a bounded list", "A thread's memory serves the next thread", "A parked thread's memory serves the next run", "A destructor allocates after the pool's own", "Freed memory serves the next allocations"; unit tests of the shared pool's chains and regions on a pool of their own in `pool.rs`.

## 2. The runtime's entry points and the counter (D1, D3, D7)

- [x] 2.1 In `crates/prism-runtime/src/allocation.rs`, make `prism_rt_allocate`, `prism_rt_reallocate` and `prism_rt_free` call the pool, with the inline fast paths behind `INSTRUMENTED` and the rest out of line; keep zero-sized requests, invalid layouts and "out of memory" as they are.
- [x] 2.2 In `allocation_counter.rs`, forward `CountingAllocator` to `PoolAllocator` and add `count_allocation` and `count_free`, called by the entry points. Update the documentation of the global allocator in `crates/prism-cli/src/main.rs`.
- [x] 2.3 Rust test "Runtime allocations are counted once" in `crates/prism-runtime/tests/allocation_counter.rs`, and "Frame statistics count a handler's allocations" in `crates/prism-cli/tests/run_cli_tests.rs`.

## 3. The allocation check (D6)

- [x] 3.1 Fill fresh and freed memory, add the quarantine to the check's state, move on every checked reallocation, compare on leaving the quarantine and at `finish_tracking`, empty it in `start_tracking`; add `FREED_MEMORY_WRITTEN_MESSAGE`.
- [x] 3.2 Rust tests: "Fresh and freed memory read as their fills", "A reallocation under the check moves", "A freed block is not given again at once", "The quarantine is bounded" (unit tests of `allocation.rs`, with the quarantine filled by four threads at once), and the child-process tests "A write to freed memory is reported when main returns" and "... when it leaves the quarantine" in `tests/allocation_check_tests.rs`.

## 4. Threads and stopped runs (D4)

- [x] 4.1 In `crates/prism-runtime/src/panic.rs`, release the thread's cache before the program's thread parks under watch mode; its test checks that the next allocation gets the parked thread's block.
- [x] 4.2 Watch fixture "A run after a runtime error passes the allocation check" (`execution`).

## 5. Programs

- [x] 5.1 Fixtures "Allocations of every size class" and "A list grows out of the pool" (`code-generation`), "A program reads only what it wrote" (`execution`).
- [x] 5.2 `crates/prism-cli/tests/allocation_timing.rs` with its programs under `tests/benchmarks/` ("Allocation benchmark"), ignored, asserting under `PRISM_ASSERT_TIMING=1`. It stays out of `.github/workflows/nightly.yml`, as `list_timing` and `share_timing` do: its target is nanoseconds on the reference machine.

## 6. Measurements and checks

- [x] 6.1 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism` and the headless UI entries; the opt-in window tests once.
- [x] 6.2 Before and after: the pair cost in Prism, the 1,000-item app's first, toggle and typing frames and live allocations, cold and warm start to `main`, peak resident memory, recorded in `design.md` with the machine's load. Run `allocation_timing`, `app_frame_timing`, `compile_timing`, `run_timing`, `list_timing` and the other ignored benchmarks with `PRISM_ASSERT_TIMING=1`: all pass but `app_frame_timing`'s two paced p99 targets, which the executable before the change misses alike, and `compile_timing`'s `every_stage_compiles_in_linear_time`, which the pool cannot affect and which needs a quiet machine.
- [x] 6.3 Add the trim of D5 to `ROADMAP.md` as a follow-up, with the inlined fast path and the runtimes' arenas.

## 7. Review (2026-11-14)

- [x] 7.1 Read every `unsafe` block against its invariant; stress tests in `crates/prism-runtime/tests/pool_stress.rs`, unit tests of the shared pool under contention, of its lock after a panic and of a system without memory, two more cases of the allocation check; all under Miri, ThreadSanitizer and AddressSanitizer, in debug and release (`design.md`, R1).
- [x] 7.2 Watch fixture "An app's run after a runtime error passes the allocation check" (`execution`).
- [x] 7.3 Plain fix outside the change: frame statistics no longer count an event script's own allocations and frees, which had been read as an allocation kept per click (`ui`, "A script's targets and lines are not the app's allocations").
- [x] 7.4 Profiles of a pair's cost and of the paced display list, the memory kept after a peak, and the trim's decision, recorded in `design.md` (R3 to R5), the specs' `rationale.md` and `ROADMAP.md`.
