# Design: pool-allocator

## Context

`prism_rt_allocate(size, alignment)`, `prism_rt_reallocate` and `prism_rt_free(pointer, size, alignment)` (`crates/prism-runtime/src/allocation.rs`) call `std::alloc`, which in the `prism` binary is `CountingAllocator` over `System` (`allocation_counter.rs`, declared in `crates/prism-cli/src/main.rs`): macOS's `malloc`. The compose and UI runtimes are Rust and allocate through the same global allocator (`Box`, `Vec`, and `prism-compose`'s slot blocks through `std::alloc::alloc`). Under `--check-allocations` the runtime keeps a map of the live allocations made through `prism_rt_*` only; under `--frame-stats` the counter counts every allocation and free of the program thread, Prism's and Rust's alike.

Measured before writing this design, on the reference machine (M4 Pro), release build:

| What | Number |
|---|---|
| Allocate-and-free pair through the runtime's entry points, 32 to 128 bytes | 15.0 to 16.6 ns |
| Allocations of the 1,000-item app's first frame (`examples/apps/todo/large.prism`) | 97,344 |
| ... of which made through `prism_rt_allocate` | 6,022 (strings and list buffers of the model) |
| ... of which Rust allocations of the compose and UI runtimes | 91,322 |
| Sizes of those 97,344: at most 32 bytes / 128 / 656 | 68% / 86.5% / 99.9% |
| Largest alignment asked | 8 |
| Allocations of the whole `prism run` of that app, compiler included (debug build, cold) | 1.1 million |

Which threads allocate and free (D4 asked for it): a temporary trace recorded the thread of every `prism_rt_allocate` and `prism_rt_free` during `cargo test --workspace` (4,400 tests) and the opt-in window tests. Every allocation was freed by the thread that made it: the program's thread (named `main`, a new one for each run of a watch session) or the thread of a Rust test. The window thread, the watch session's thread and the debounce thread never call the runtime's allocation functions. Top-level values and the check's end-of-run drops run on the program's thread.

## Goals / Non-Goals

**Goals:** an allocation and its free under 3 ns at the runtime's entry points; the same pool for the Rust runtimes' per-object allocations; frees correct on any thread; every report of `--check-allocations` and every number of `--frame-stats` unchanged; a use of freed memory by generated code visible in the fixtures.

**Non-Goals:** returning memory to the system; an allocation fast path inlined in generated code; object headers and type descriptors (`object-headers`); replacing the compose runtime's per-group and per-slot allocations by arenas; a sanitizer build (gate 2 has its own).

## Decisions

### D1. The pool is a module of `prism-runtime`, called directly by the entry points

`crates/prism-runtime/src/pool.rs` holds the allocator, with no dependency (the crate must stay linkable into ahead-of-time executables). `prism_rt_allocate`, `prism_rt_reallocate` and `prism_rt_free` call it directly rather than through `std::alloc`, so that every binary that runs generated code gets the pool and the check's fills: `prism`, the Rust tests of `prism-codegen` that run compiled code in-process, and later the executables of `prism build`.

*Rejected:* making the pool only a `GlobalAlloc` and leaving the entry points on `std::alloc`. Test binaries and embedders would keep the system allocator, the fills of D6 would depend on which binary runs the code, and every allocation would pay Rust's `Layout` round trip.

### D2. Size classes up to 1,024 bytes, no header, 64 KiB chunks of one class each

A request of 1 to 1,024 bytes aligned to at most 16 is pooled. There are 24 classes: every 16 bytes up to 256, then four per doubling (320, 384, 448, 512, 640, 768, 896, 1,024). The class is one byte read from a 65-entry table indexed by the size in 16-byte units. A block has no header: both the allocation and the free are given the size and the alignment, and "pooled or not" and the class are functions of those two numbers alone. Blocks are aligned to 16 whatever the class.

- *Why these classes:* the waste is at most 15 bytes up to 256 and at most 24% above (257 bytes in a 320-byte block). The measured sizes are small (99.9% at most 656 bytes), and the target model's objects (a 16-byte header and a few fields) are too.
- *Why 1,024:* above it the only frequent producers are list buffers, which double: a buffer over 1 KiB is reallocated once per 128 or more elements added, so the system allocator's 15 ns disappears in the copy. Large blocks must also be returned to the system when freed (D5), which only the system allocator does.
- *Chunks:* a thread carves the blocks of a class from that class's region, the unused end of a 64 KiB chunk obtained from `std::alloc::System`, about 1 KiB of blocks at a time (4 to 64 blocks), in address order. **A chunk holds blocks of one class.** So the blocks of a class are next to one another in the order they were first given, whatever was allocated in between, as in the system allocator's small zones; a fresh allocation costs a list pop plus one carve per batch. What is left of a chunk after its last block is under a block long and is not used (at most 0.4% of a chunk).
- *Measured, and the reason chunks are not shared between classes:* the first implementation carved every class from one region per thread, so that objects allocated together (an item, its title, its state) were adjacent. The 1,000-item app's typing frames, paced 100 ms apart as a person's, then took 1.12 to 1.27 ms against 0.86 to 0.97 ms with the system allocator (display list 0.41 ms against 0.26 ms, recomposition 0.70 against 0.59 to 0.69), while back-to-back frames were equal. The runtimes walk objects of one type in sequence (nodes, groups, slot vectors); with every class in one region the hot objects are spread among the cold ones over the whole heap, and after a pause, with cold caches, each is a miss the prefetcher cannot see coming. With a chunk per class the same frames take 0.85 ms.
- *Cost:* a thread holds a partly used chunk per class it allocates in, at most 24 × 64 KiB of address space; only the pages it carved are resident.
- *Rejected:* power-of-two classes (up to 50% waste); one region for every class (measured above); a higher limit (more classes and more memory held per thread, for sizes that are rare); a header with the size (16 bytes per object, which `prism_rt_free`'s signature was designed to avoid).

### D3. The `prism` binary's global allocator is the pool

`PoolAllocator` (in `pool.rs`) implements `GlobalAlloc` over the same functions, and `CountingAllocator` forwards to it instead of `System`. So in the `prism` binary the compose and UI runtimes' groups, slots, nodes and records, and the compiler's own data, come from the pool: this is the same code path the brief asked to cover, and it holds 94% of the first frame's allocations.

- `alloc_zeroed` zeroes a pooled block itself and uses the system's zeroed allocation otherwise. `realloc` keeps the address when both sizes have one class, uses the system's `realloc` when both are large, and otherwise allocates, copies and frees.
- **`--frame-stats` counts what it counted.** `CountingAllocator` still counts one per call. `prism_rt_allocate`, `prism_rt_reallocate` and `prism_rt_free`, which no longer pass through the global allocator, count themselves (`allocation_counter::count_allocation`, `count_free`), a reallocation as one of each. The chunks come from `System` directly and are not counted. The first frame of the 1,000-item app reports 97,344 allocations and 95,270 live before and after. A handler that builds and drops 1,000 strings counts 3,010 allocations per frame before and after, which a test of `run_cli_tests.rs` now pins as a range.
- **The Rust tests with their own counting allocators** (`crates/prism-compose/tests/allocations.rs`, `prism-ui`, `prism-desktop`) keep theirs: their global allocator is not the pool, and what they count, the runtimes' Rust allocations, still goes through it. Their test support allocates environments with `Box`, never with `prism_rt_allocate`, so nothing they count moved out of sight.
- *Cost at compile time:* none added. The compiler's allocations get cheaper (see Measurements).
- *Rejected:* routing only `prism-compose`'s slot blocks to the pool (a few thousand of 91,322); arenas inside the runtimes (a redesign of their data structures, worth doing on its own evidence); leaving the runtimes on `malloc` (the first frame would not move).
- *Risk taken:* every thread of `prism` now uses the pool, and Rust code does free on other threads (a display list built by the program's thread and dropped by the window's). D4 is what makes that correct.

### D4. A block belongs to whoever frees it; lists are bounded through a shared pool

Each thread has a cache: per class, a list of free blocks linked through their first word, its length and its limit. Freeing pushes on the calling thread's list and allocating pops it. **A block freed by another thread than its allocator simply joins the freeing thread's list**: with no header and no chunk table there is no owner to find, and none is needed, since a block of a class is the same anywhere and chunks are never unmapped (D5).

What that alone would break is memory bounds: a thread that only frees would grow its lists forever while the allocating thread carves new chunks. So:

- **Limit.** A list holds at most 256 KiB of blocks, between 64 and 4,096 blocks. A free that finds the list at its limit keeps the newer half and gives the older half to the **shared pool** as one chain.
- **Shared pool.** Per class, a stack of chains under a spin lock. A chain is a list of blocks; the second word of its first block links the stack, and the second word of its second block holds its length, so giving or taking a chain of any length is a constant number of writes under the lock, with no walk. A thread whose list is empty takes one chain before carving. The lock is a spin lock because `std::sync::Mutex` may allocate, and the allocator may be this one; it is held for a few pointer writes and never across an allocation.
- **A thread that ends** gives every list and every region to the shared pool, which keeps a stack of regions per class beside the chains, from a thread-local guard's destructor. The cache itself is a `const` thread-local without destructor (its accesses are a plain thread-local address); the guard is a second thread-local, registered on the cache's first slow path. A list's limit is zero until then, so a thread's first free takes the slow path and registers the guard too.
- **After the guard ran**, destructors of other thread-locals may still allocate or free. The cache then takes single blocks from, and gives single blocks to, the shared pool directly, so nothing is stranded in a dead thread.
- **A parked thread.** Under `--watch`, a runtime error or `exitProcess` parks the program's thread forever (`panic::stop_program`). It calls `pool::release_thread_cache()` first, so its free memory serves the next run. What the stopped run never freed stays allocated, as today: no drop runs after a runtime error.

Compile-time cost: none. Run-time cost: a length and a limit compared on each free, 0.25 ns per pair in the prototype.

*Rejected:*
- *An owner per block or per chunk, with frees sent back to the owner's queue* (mimalloc). It needs chunks aligned to their size, a header per chunk and an atomic list per thread, to keep blocks near their allocator. No workload here frees across threads in volume; migration is simpler and has no per-block cost.
- *One lock around one pool:* an atomic exchange on every allocation and free, and threads waiting on one another.
- *No bound on the lists:* unbounded growth with a producer and a consumer thread.
- *Finding "the program's thread" by its stack range and giving it a static pool, to avoid thread-local access:* measured in the prototype, 2.55 ns per pair against 2.30 ns for the thread-local, so it only adds a special case.

### D5. Freed memory is kept in the pool

A chunk is never returned to the system, and a free block stays in its size class. Blocks over 1,024 bytes go back to the system allocator when freed, as before.

**The trade-off.** The pool's footprint is the sum, over the classes, of each class's peak. An app that builds a large screen and leaves it keeps that memory for its next screens, which is what an interactive app wants, but it never gives it back to the system, and memory freed as 48-byte blocks cannot serve a later peak of 64-byte blocks. In exchange a free is a push with no bookkeeping per chunk, no frame ever pauses to trim, and a block's address stays valid memory for ever, which is what lets D4 ignore owners. The system allocator behaves much the same for small blocks (it returns pages only when a whole region empties).

Measured on the 1,000-item app, peak resident memory is lower with the pool than with `malloc` (see Measurements).

*Rejected for now:*
- *Trimming between frames or at a threshold.* Since a chunk holds one class, a trim is a pass over the shared pool's chains that counts the free blocks of each chunk (chunks aligned to their size, so that a block's address gives its chunk) and releases, or hands to another class, the chunks that are entirely free. It costs nothing on the fast path, but it is a pass whose pacing belongs with the cycle collector's (run between frames with a time budget), and no measurement asks for it yet. `ROADMAP.md` gets the line.
- *Returning a chunk as soon as it is empty:* a count per chunk touched by every allocation and free.

### D6. The allocation check fills fresh and freed memory, and quarantines freed memory

Under `--check-allocations` (and only there):

- an allocation is filled with `0xAA` before the program gets it, so that a read of memory the program never wrote does not find the zeros of a fresh page;
- a free fills the memory with `0xDD` and puts it in a **quarantine** instead of the allocator: a ring of the 1,024 allocations freed last, at most 1 MiB in all, held in the check's own static state so that it allocates nothing and counts for nothing in `--frame-stats`. An allocation over 1 MiB is filled and freed at once;
- when an allocation leaves the quarantine (to make room, or when the run ends), its bytes are compared with the fill: a difference is a write to freed memory, reported as `allocation check: freed memory was written` with status 102, at once when making room and as a last report line when `main` returns;
- `prism_rt_reallocate` always moves the allocation, so that a pointer into a list's old buffer finds `0xDD`;
- `start` empties the quarantine a stopped run left.

Both bytes make a pointer no address can equal (`0xAAAA…`, `0xDDDD…` are not canonical addresses), and a length or a count that is absurd. A stale read therefore faults, raises "out of memory", or prints garbage that a snapshot rejects; a stale write, such as a count decremented in a freed share, is found by the comparison.

- *Cost:* the check already takes a lock and a hash-map operation per allocation and per free. The fills add a `memset` each and one comparison per freed block: 6 ns more per allocation and free on a program that does nothing else (59 against 53 ns), and nothing measurable on the apps (see Measurements).
- *Why under the check and not always:* outside the check the fills would double the cost of a pair; and every executable fixture and every example session already runs under the check, so the fixtures are where generated code's mistakes are caught.
- *Rejected:* linking the quarantine through the blocks themselves (the first two words would not hold the fill, and they are where count words and pointers live); a guard page per allocation (a system call per allocation, across 880 programs); reporting stale reads directly (it needs a sanitizer's shadow memory: gate 2's sanitizer build).

### D7. The fast path

`prism_rt_allocate` and `prism_rt_free` test one flag, `INSTRUMENTED` (allocations are tracked or counted), and the request's size and alignment, then pop or push the thread's list inline; everything else (a list empty or full, the check, the counter, large and zero-sized requests, invalid layouts) is one out-of-line function each, so the fast path saves no register but the link register around the thread-local access. Measured at the entry points: 2.9 ns per pair, 3.4 ns for bursts of 1,000, against 15.5 ns.

## Measurements

Release builds on the reference machine, the executable before the change against the one after, run in turn so that drift hits both; medians. Other agents were building at times: the load average went from 7.9 to 0.9 during the main run, and the paced sessions were repeated on the idle machine (see below).

| What | Before | After |
|---|---|---|
| An allocation and its free at the runtime's entry points (a Rust loop) | 15.5 ns | 2.9 ns |
| The same, bursts of 1,000 | 14.8 ns | 3.4 ns |
| In a Prism program, a 32-byte box (`allocation_timing`) | 15.3 ns | 3.2 ns |
| ... a 128-byte box, copy of the value included | 16.5 ns | 4.4 to 5.1 ns |
| ... bursts of 1,000 boxes of 32 bytes | 15.7 ns | 3.5 ns |
| 1,000-item app, first frame: recomposition | 6.19 ms | 5.45 ms |
| ... frame | 7.10 ms | 6.35 ms |
| ... first frame after `prism`'s start, warm cache | 12.7 ms | 11.0 ms |
| ... allocations of that frame, live after it | 97,344, 95,270 | 97,344, 95,270 |
| ... with `--check-allocations` too | 97,357, 95,272 | 97,357, 95,272 |
| Toggle frames back to back: frame median | 0.194 ms | 0.198 ms |
| Start to `main`, `examples/run/main.prism`: cold, warm | 14.8 ms, 2.81 ms | 11.9 ms, 2.39 ms |
| Start to `main`, the 1,000-item app: cold, warm | 49.2 ms, 5.30 ms | 37.9 ms, 4.43 ms |
| Peak resident memory of the 1,000-item app: cold, warm | 51.6 MiB, 41.4 MiB | 48.3 MiB, 38.8 MiB |
| ... after 100 typed characters and 100 toggles, warm | 41.5 MiB | 38.9 MiB |
| Peak memory footprint: cold, warm | 40.9 MiB, 33.3 MiB | 37.7 MiB, 30.8 MiB |

**Paced frames** (an input every 100 ms, as `app_frame_timing` drives them) depend on what the machine does between two inputs more than on the allocator, in two regimes that the same executable shows minutes apart:

| Session, regime | Before: frame median, p99 | After: frame median, p99 |
|---|---|---|
| Toggle, cores kept awake by other work | 0.48 ms, 2.6 ms | 0.50 ms, 2.6 ms |
| Typing, the same | 0.86 ms, 2.0 ms | 0.85 ms, 1.8 ms |
| Toggle, idle machine | 3.4 ms, 5.3 to 5.9 ms | 3.6 ms, 5.0 to 5.3 ms |
| Typing, idle machine | 4.2 ms, 6.5 ms | 4.2 ms, 5.3 ms |

Recomposition and event handling are equal in both regimes. The display list of a paced toggle frame is about a tenth slower after the change (0.12 against 0.14 ms awake, 0.85 to 0.93 against 1.06 ms idle); finer size classes (every 16 bytes up to 1,024) and never reusing another thread's freed blocks were tried and did not change it, and the cause is not found. With one region for every class (D2) it was 0.20 and 1.16 ms.

The 99th percentile of paced frames is over the 4 ms target before and after the change, on the idle machine and with other agents working: over ten runs of each executable in turn (load average 6 to 9), the toggle session's p99 had a median of 4.88 ms before and 4.92 ms after (largest 6.8 and 6.7), and the typing session's 4.98 and 5.08 ms (largest 8.9 and 6.5), with frame medians of 0.96 and 0.82 ms, and 1.29 and 1.29 ms. So `app_frame_timing` under `PRISM_ASSERT_TIMING=1` misses its two paced p99 targets (6.3 and 5.5 ms in the run made for this change) and meets the ten others, and the executable before the change misses the same two: the misses `docs/north-star.md` puts down to load are there on an idle machine too, whose cores slow down between inputs.

**The timing benchmarks** under `PRISM_ASSERT_TIMING=1`, with other agents working (load averages of 5 to 13): `allocation_timing` (3.2, 4.4 and 3.6 ns), `run_timing`, `list_timing`, `share_timing`, `access_timing`, `equality_timing`, `warm_run_timing`, `ui_run_timing`, `reload_timing`, `ui_reload_timing` and `prism-compose`'s `runtime_timing` pass. `app_frame_timing` meets ten targets of twelve and misses the two paced p99 ones, as said above. `compile_timing` passes two of its three tests; `every_stage_compiles_in_linear_time` named two shapes over their bound on one run and six others on another, at load averages of 8 to 13 and of 74. It compiles inside the test binary, whose allocator is the system's, so this change cannot move it; it needs a run on a quiet machine.

**The check's fills and quarantine** (D6), on checked runs: the 1,000-item app 22.2 ms before and 20.5 ms after; a million adds to a list 8.5 and 9.6 ms; ten million boxes in bursts 531 and 587 ms.

## Risks / Trade-offs

- [Memory is never returned (D5)] → stated; peak resident memory measured; the trim is designed and deferred.
- [Every thread of `prism` uses the pool (D3)] → the limit and the shared pool (D4); Rust tests free across threads, end threads and allocate from thread-local destructors; the whole suite and the window tests run on it.
- [A spin lock] → held for a few writes; taken only when a list is empty or full, a thread starts or ends.
- [Code that frees Rust memory with C's `free`, or the reverse, would now break in `prism`] → none exists in the workspace (`Box::from_raw` pairs with `Box::into_raw`, slot blocks with their own free); the opt-in window tests cover the platform crates.
- [The path of a thread whose guard already ran is rarely taken] → a Rust test forces it.
- [The fills change what a buggy program reads under the check] → that is their purpose; every fixture passes with them.

## Review (2026-11-14)

A fresh reviewer attacked the change before archiving it. Its measurements ran the executable of the change's last commit against the same sources with only the runtime's allocation files of before the change, in turn, on the reference machine while other agents worked (load averages of 5 to 18).

### R1. No fault found in the pool

Every `unsafe` block was read against its stated invariant, and the pool was run under checkers the nightly toolchain gives: Miri (the unit tests and the threaded stress tests, four seeds each), ThreadSanitizer with an instrumented standard library, and AddressSanitizer, besides debug and release. Nothing was reported.

The tests written for it stay (`tests/pool_stress.rs`, unit tests of `pool.rs`, two more cases of the allocation check): blocks of every class crossing a ring of threads with lists overflowing; threads that end, or give their cache away, while others use their blocks; destructors working from the shared pool while other threads refill from it; the shared pool's lock under contention with exact counts of blocks and regions; a panic while the lock is held; every layout at the edges of what is pooled (0, 1, 1,024 and 1,025 bytes, alignments up to a page, reallocations between all of them, zeroed blocks); and a system without memory, through a test-only switch that makes `new_chunk` fail.

*Not verified:* a real refusal of memory by the system; the order of thread-local destructors on Linux and Windows (only macOS ran); the opt-in window tests were not run again.

### R2. The check does not see a write that lands after the quarantine let go

A freed allocation is checked when it leaves the quarantine, after 1,024 later frees or 1 MiB. A write that lands afterwards is not found: the block is then in a free list, or someone else's. If the write changes the block's first word while it is free, it changes the list's link, and a later allocation gives a wrong address. The first word is where a share keeps its count, and where `object-headers` puts every object's.

Before the change the same write landed in a block `malloc` had freed, with no quarantine at all; but this macOS's allocator keeps its free lists outside the blocks, so the write broke nothing until the block was given again (tried: 64 blocks of 32 to 900 bytes freed, the first word of one decremented, 200 allocations: no report, no fault). The pool links free blocks through their first word, so the same write now reaches the allocator, with or without the check. A double free and a free or a reallocation with another size are still found whenever they come, since the map decides, not the memory.

*Follow-up (ROADMAP), not done here because it changes what D6 decided:* under the check, a pooled block that leaves the quarantine goes to a store of the check's own, a stack of addresses per class outside the blocks, instead of the pool; a checked allocation takes from the store first, after comparing the whole block with the fill; `finish` compares what is left and gives it to the pool. A freed block then holds its fill until it is given again, so every write to freed memory is found unless the block was given again in between, and no such write can reach a link. The store's memory is 8 bytes per free block, which the pool would hold anyway; its growth allocates through the global allocator, which `--frame-stats` would count on the program's thread unless it is excluded. The slot blocks of the compose runtime, which generated code also points into, are Rust allocations and stay outside the check as today.

### R3. Where the 2.8 ns of a pair go

`docs/design/memory-model.md` expected 1.5 ns; the entry points measure 2.8 ns (3.1 ns in a Prism program, 3.4 ns in bursts). Replicas of the fast path with one thing added at a time, best of 25 runs of 10 million pairs:

| The list popped and pushed | A pair |
|---|---|
| A static list behind two calls | 1.3 ns |
| ... with a length compared with a limit | 2.6 ns |
| The thread's list (a `thread_local!`), no length | 2.3 ns |
| ... with the length and the limit | 2.85 ns |
| The runtime's entry points | 2.8 ns |

So the 1.5 ns was a list reached without a thread-local access. On macOS each access calls the thread-local accessor through a pointer (three loads), 1.0 ns for the two of a pair; the length adds 0.5 ns on top, and the request's validation (size, alignment, the instrumented flag, the class table) nothing measurable.

*Tried and not kept:* one word of room left in place of the length and the limit, which saves an instruction and a load in the free: 2.79 against 2.78 ns at the entry points, although the replica gained 0.6 ns.

*Nothing clean to fix here.* What removes the thread-local access is generated code holding the thread's cache, the inlined fast path already on the ROADMAP. A reserved thread-specific slot read with one instruction, as mimalloc does on macOS, depends on a private interface.

### R4. The paced display list is a tenth slower, and why is still not known

Reproduced: toggles 100 ms apart on the 1,000-item app, six runs each in turn, the `display list` median is 0.134 ms before (0.125 to 0.140) and 0.146 ms after (0.146 to 0.148); back to back it is 0.109 and 0.110 ms. The frame median goes from 0.537 to 0.553 ms; the frame's 99th percentile varies more from one run to the next than between the two executables.

The display list allocates nothing once its vectors have grown: the stage is a read of every node, its chain's buffer and its text, with caches gone cold during the pause. So the difference is where those blocks are, not what an allocation costs.

Two experiments on a copy of the sources, five paced runs of each executable in turn (the machine was busy, so the medians are higher than above, and the two runs agree):

| The allocations that come from the pool | `display list` median |
|---|---|
| None (before the change) | 0.146 ms |
| All (the change) | 0.163 ms |
| All, a thread never taking another thread's chains from the shared pool | no different from "all" (0.142 against 0.142 ms in its own run) |
| Rust's only: the runtime's entry points on the system allocator | 0.144 ms |
| The runtime's entry points only: Rust's on the system allocator | 0.175 ms |

So the cost follows the 6,000 allocations made through the runtime's entry points, not the 91,000 of the Rust runtimes, and of those the display list reads only the nodes' texts (`OwnedText`, a string of the runtime per text node): 12 to 17 ns more per text, about a cache line missed each. Why 1,000 texts of the 16-byte class are further apart in the pool than in the system allocator, which also shares the class with the Rust runtimes' small blocks, was not found; the next step is to print their addresses under both. It is 12 to 17 µs of a 0.55 ms frame, and nothing was changed for it.

### R5. The trim stays a follow-up

Gate 3 asks that an idle app use no CPU and that frames that change nothing allocate nothing; it sets no bound on memory. A pool that does nothing when nothing is freed meets both, and a trim paced by a timer would be the only work of an idle app.

What it costs was measured: a handler that builds and drops a million boxed rows with their titles (96 MiB of 48-byte blocks) leaves a footprint of 126 MiB, from 27 MiB, against 68 MiB, from 29 MiB, with the system allocator, which gives the pages of its free blocks back but keeps 39 MiB too. In steady state the pool uses less (38.9 against 41.5 MiB on the 1,000-item app).

It stays a ROADMAP line because nothing depends on it yet and nothing is closed by waiting: chunks aligned to their size, which the trim needs, are a change inside `pool.rs` with no effect on generated code or on a spec; its trigger should be the bytes freed since the last trim, not time; its pacing belongs with the cycle collector's pass between frames, which does not exist; and object headers and uniform words will change the sizes it must be tuned on. It becomes due with the first app that leaves a large screen (navigation, lazy lists).

### R6. Smaller notes

- **The "allocation kept per click" was the frame statistics.** A headless run clones its event script on the program's thread, so each pending `click "<text>"` line was a live allocation until it ran: the range `--frame-stats` prints fell by one per click, and finding a text's node counted as an allocation of the frame. Fixed apart from this change (`Fix frame statistics counting an event script's own allocations`): what a script does for itself is not measured.
- **A stopped run shares no block with the next.** What the stopped run never freed stays allocated for ever; its thread's free blocks go to the shared pool before it parks, and the quarantine's when the next run starts. A second watch fixture stops an app in a handler, with its composition, nodes and 300 strings live, and runs it again under the check.
- **The lock spins.** A thread that is descheduled while it holds the shared pool's lock makes the others yield until it runs again. It is held for a few writes and taken only on slow paths, and no thread of `prism` runs at a lower priority than another today; an unfair lock of the platform, which does not allocate either, would hand over the holder's priority if that changes.

## Open Questions

- When the trim of D5 is built: whether it runs in the frame loop's idle time or with the cycle collector.
