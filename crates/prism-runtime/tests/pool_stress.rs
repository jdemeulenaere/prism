//! Stress tests of the pool allocator (`pool-allocator`): blocks that cross threads in every
//! class, threads that end or give their cache away while others still use their blocks, the
//! shared pool under contention, and the edges of what is pooled.
//!
//! Every block is written with a tag only its owner knows and read back before it is freed, so
//! a block given to two owners, or one whose words the pool still uses, fails its check. The
//! tests run at the same time on purpose: they share the pool, as the threads of `prism` do.
//!
//! They are worth the most under a checker, which a nightly toolchain gives:
//!
//! ```text
//! cargo +nightly miri test -p prism-runtime --test pool_stress
//! RUSTFLAGS=-Zsanitizer=thread TSAN_OPTIONS=allocator_may_return_null=1 \
//!     cargo +nightly test -Zbuild-std --target <host triple> -p prism-runtime --test pool_stress
//! ```
//!
//! and the same with `-Zsanitizer=address` and `ASAN_OPTIONS`. Under Miri they run the same
//! paths with fewer blocks; `-Zmiri-many-seeds` tries other interleavings of the threads.

use prism_runtime::pool::{
    allocate, class_size, free, list_limit, reallocate, release_thread_cache, size_class,
    thread_cache_ended, PoolAllocator, CLASSES,
};
use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Barrier};

/// A pooled or system block and what its owner wrote in it.
struct Owned {
    block: *mut u8,
    size: usize,
    alignment: usize,
    tag: u64,
}

// SAFETY: a block is plain memory, and each is handed to one thread at a time.
unsafe impl Send for Owned {}

impl Owned {
    /// Allocates `size` bytes aligned to `alignment` and writes `tag` over them.
    fn new(size: usize, alignment: usize, tag: u64) -> Owned {
        // SAFETY: a positive size and a power-of-two alignment.
        let block = unsafe { allocate(size, alignment) };
        assert!(!block.is_null());
        assert_eq!(block as usize % alignment, 0);
        let owned = Owned {
            block,
            size,
            alignment,
            tag,
        };
        owned.write();
        owned
    }

    /// The tag at the start and, complemented, at the end of the block; one byte of it
    /// everywhere else.
    fn write(&self) {
        // SAFETY: the block is `size` bytes long and this thread's.
        unsafe {
            self.block.write_bytes(self.tag as u8, self.size);
            if self.size >= 8 {
                self.block.cast::<u64>().write_unaligned(self.tag);
            }
            if self.size >= 16 {
                self.block
                    .add(self.size - 8)
                    .cast::<u64>()
                    .write_unaligned(!self.tag);
            }
        }
    }

    /// Whether the block still holds what [`Owned::write`] wrote.
    fn holds_its_tag(&self) -> bool {
        // SAFETY: the block is `size` bytes long and this thread's.
        unsafe {
            if self.size >= 8 && self.block.cast::<u64>().read_unaligned() != self.tag {
                return false;
            }
            if self.size >= 16
                && self.block.add(self.size - 8).cast::<u64>().read_unaligned() != !self.tag
            {
                return false;
            }
            let (from, to) = match self.size {
                0..8 => (0, self.size),
                8..16 => (8, self.size),
                // Every byte is read natively; Miri reads the two words and a few bytes.
                _ if cfg!(miri) => (8, 12.min(self.size - 8)),
                _ => (8, self.size - 8),
            };
            std::slice::from_raw_parts(self.block.add(from), to - from)
                .iter()
                .all(|byte| *byte == self.tag as u8)
        }
    }

    fn check(&self) {
        assert!(
            self.holds_its_tag(),
            "a block of {} bytes lost what its owner wrote",
            self.size
        );
    }

    fn check_and_free(self) {
        self.check();
        // SAFETY: the block is live, allocated for this size and alignment, and freed once.
        unsafe { free(self.block, self.size, self.alignment) };
    }
}

/// A sequence of numbers that differs per seed.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

/// A tag no other block of the tests has.
fn tag(thread: usize, round: usize, index: usize) -> u64 {
    static TEST: AtomicUsize = AtomicUsize::new(1);
    let unique = TEST.fetch_add(1, Ordering::Relaxed) as u64;
    (unique << 40) ^ ((thread as u64) << 32) ^ ((round as u64) << 20) ^ index as u64 ^ 0x5a5a
}

/// The smallest and the largest size of every class, and sizes the system allocator serves.
fn sizes_of_every_class() -> Vec<usize> {
    let mut sizes = Vec::new();
    for class in 0..CLASSES {
        let smallest = if class == 0 {
            1
        } else {
            class_size(class - 1) + 1
        };
        sizes.push(smallest);
        sizes.push(class_size(class));
    }
    sizes.extend([1025, 3000]);
    sizes
}

/// How many times a test repeats its rounds.
fn rounds(native: usize) -> usize {
    if cfg!(miri) {
        2
    } else {
        native
    }
}

/// Blocks of every class are allocated on one thread and freed on the next, in a ring of
/// threads that all allocate and free at once, with more blocks than a list keeps in every
/// other round so that lists overflow to the shared pool and refill from it.
#[test]
fn blocks_of_every_class_cross_threads() {
    const THREADS: usize = if cfg!(miri) { 3 } else { 8 };
    let sizes = Arc::new(sizes_of_every_class());
    let (senders, receivers): (Vec<_>, Vec<_>) =
        (0..THREADS).map(|_| mpsc::channel::<Vec<Owned>>()).unzip();
    let start = Arc::new(Barrier::new(THREADS));
    let threads: Vec<_> = receivers
        .into_iter()
        .enumerate()
        .map(|(thread, receiver)| {
            let sender = senders[(thread + 1) % THREADS].clone();
            let (sizes, start) = (sizes.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                for round in 0..rounds(12) {
                    let mut blocks = Vec::new();
                    for (index, size) in sizes.iter().enumerate() {
                        // Over the list's limit every other round, for a few classes in turn.
                        let overflowing = !cfg!(miri) && round % 2 == 1 && index % 5 == round % 5;
                        let count = if overflowing && *size <= 1024 {
                            list_limit(size_class(*size)) as usize + 37
                        } else if cfg!(miri) {
                            3
                        } else {
                            40
                        };
                        for n in 0..count {
                            blocks.push(Owned::new(*size, 8, tag(thread, round, n)));
                        }
                    }
                    sender.send(blocks).unwrap();
                    for block in receiver.recv().unwrap() {
                        block.check_and_free();
                    }
                }
            })
        })
        .collect();
    drop(senders);
    for thread in threads {
        thread.join().unwrap();
    }
}

/// Threads end while the blocks they allocated are still in use: what an ended thread kept
/// stays apart from what the next threads are given, whose free blocks come from the shared
/// pool the ended threads filled.
#[test]
fn blocks_outlive_the_thread_that_allocated_them() {
    const THREADS: usize = if cfg!(miri) { 2 } else { 6 };
    let sizes = Arc::new(sizes_of_every_class());
    let mut live: Vec<Owned> = Vec::new();
    for generation in 0..rounds(8) {
        let threads: Vec<_> = (0..THREADS)
            .map(|thread| {
                let sizes = sizes.clone();
                std::thread::spawn(move || {
                    let mut random = Random(0x9e37_79b9 + (generation * 31 + thread) as u64);
                    let mut kept = Vec::new();
                    let per_size = if cfg!(miri) { 4 } else { 60 };
                    for (index, size) in sizes.iter().enumerate() {
                        for n in 0..per_size {
                            let block = Owned::new(*size, 8, tag(thread, generation, index + n));
                            // A thread ends with free blocks in its lists and live ones out.
                            if random.below(2) == 0 {
                                kept.push(block);
                            } else {
                                block.check_and_free();
                            }
                        }
                    }
                    kept
                })
            })
            .collect();
        for thread in threads {
            live.extend(thread.join().unwrap());
        }
        // No two live blocks share an address, and each holds its owner's bytes.
        let mut addresses = HashSet::new();
        for block in &live {
            block.check();
            assert!(
                addresses.insert(block.block as usize),
                "a live block was given twice"
            );
        }
        // This thread frees a third of them: blocks of ended threads join its lists.
        let mut random = Random(0xdead_beef + generation as u64);
        let mut index = 0;
        while index < live.len() {
            if random.below(3) == 0 {
                live.swap_remove(index).check_and_free();
            } else {
                index += 1;
            }
        }
    }
    // The rest is freed by one more thread, which ends in turn.
    std::thread::spawn(move || {
        for block in live {
            block.check_and_free();
        }
    })
    .join()
    .unwrap();
}

thread_local! {
    /// What a thread's late destructor does: nothing unless the thread set a seed.
    static CHURN: Churn = const { Churn(Cell::new(0)) };
}

/// Destructors that found the thread's cache ended, as they must.
static CHURNED_FROM_THE_SHARED_POOL: AtomicUsize = AtomicUsize::new(0);

struct Churn(Cell<u64>);

impl Drop for Churn {
    fn drop(&mut self) {
        let seed = self.0.get();
        if seed == 0 {
            return;
        }
        // The pool's exit guard ran: every allocation and free below takes or gives single
        // blocks under the shared pool's lock (`Central::take_block`, `give_block`).
        let mut random = Random(seed);
        let mut held: Vec<Owned> = Vec::new();
        let sizes = [16, 48, 64, 200, 1024];
        for step in 0..if cfg!(miri) { 40 } else { 4000 } {
            if held.len() < 24 && random.below(3) != 0 {
                let size = sizes[random.below(sizes.len())];
                held.push(Owned::new(size, 8, tag(seed as usize & 0xff, 0, step)));
            } else if !held.is_empty() {
                let index = random.below(held.len());
                held.swap_remove(index).check_and_free();
            }
        }
        for block in held {
            block.check_and_free();
        }
        if thread_cache_ended() {
            CHURNED_FROM_THE_SHARED_POOL.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Threads whose destructors run after the pool's own allocate and free single blocks from
/// the shared pool all at once, while other threads overflow their lists into it and refill
/// from it: the lock is contended by chains given, chains taken whole and chains split.
#[test]
fn destructors_share_the_pool_with_running_threads() {
    const ENDING: usize = if cfg!(miri) { 2 } else { 6 };
    const RUNNING: usize = if cfg!(miri) { 1 } else { 3 };
    for round in 0..rounds(6) {
        let start = Arc::new(Barrier::new(ENDING + RUNNING));
        let mut threads = Vec::new();
        for thread in 0..ENDING {
            let start = start.clone();
            threads.push(std::thread::spawn(move || {
                // The destructor of `CHURN` is registered before the pool's exit guard, so
                // it runs after it.
                CHURN.with(|churn| churn.0.set(0x1234_5678 + (round * 16 + thread) as u64));
                // Blocks the thread leaves in its lists for the others.
                let blocks: Vec<Owned> = [16, 48, 64, 200, 1024]
                    .iter()
                    .flat_map(|size| (0..30).map(move |n| Owned::new(*size, 8, tag(thread, 1, n))))
                    .collect();
                start.wait();
                for block in blocks {
                    block.check_and_free();
                }
            }));
        }
        for thread in 0..RUNNING {
            let start = start.clone();
            threads.push(std::thread::spawn(move || {
                start.wait();
                for class_size in [16usize, 48, 64, 200, 1024] {
                    let count = if cfg!(miri) {
                        8
                    } else {
                        list_limit(size_class(class_size)) as usize * 2 + 11
                    };
                    let blocks: Vec<Owned> = (0..count)
                        .map(|n| Owned::new(class_size, 8, tag(100 + thread, round, n)))
                        .collect();
                    for block in blocks {
                        block.check_and_free();
                    }
                }
            }));
        }
        for thread in threads {
            thread.join().unwrap();
        }
    }
    assert_eq!(
        CHURNED_FROM_THE_SHARED_POOL.load(Ordering::SeqCst),
        ENDING * rounds(6),
        "a destructor ran before the pool's exit guard"
    );
}

/// Threads give their cache away and stay alive, as the program's thread parked under a watch
/// session does, while the others allocate what they gave; then they allocate and free again,
/// and what they still held when they gave their cache is untouched.
#[test]
fn threads_that_gave_their_cache_keep_their_live_blocks() {
    const THREADS: usize = if cfg!(miri) { 2 } else { 6 };
    let sizes = Arc::new(sizes_of_every_class());
    let all_released = Arc::new(Barrier::new(THREADS + 1));
    let go_on = Arc::new(Barrier::new(THREADS + 1));
    let threads: Vec<_> = (0..THREADS)
        .map(|thread| {
            let (sizes, all_released, go_on) = (sizes.clone(), all_released.clone(), go_on.clone());
            std::thread::spawn(move || {
                let per_size = if cfg!(miri) { 3 } else { 50 };
                let mut held = Vec::new();
                for round in 0..rounds(5) {
                    for size in sizes.iter() {
                        for n in 0..per_size {
                            let block = Owned::new(*size, 8, tag(thread, round, n));
                            if n % 3 == 0 {
                                held.push(block);
                            } else {
                                block.check_and_free();
                            }
                        }
                    }
                    release_thread_cache();
                }
                all_released.wait();
                go_on.wait();
                // The cache starts anew, next to the blocks the thread still holds.
                let more: Vec<Owned> = sizes
                    .iter()
                    .map(|size| Owned::new(*size, 8, tag(thread, 99, *size)))
                    .collect();
                for block in held.into_iter().chain(more) {
                    block.check_and_free();
                }
            })
        })
        .collect();
    all_released.wait();
    // The next run: every free block of the parked threads may be given here.
    let per_size = if cfg!(miri) { 4 } else { 200 };
    let taken: Vec<Owned> = sizes
        .iter()
        .flat_map(|size| (0..per_size).map(move |n| Owned::new(*size, 8, tag(77, 0, n))))
        .collect();
    go_on.wait();
    for thread in threads {
        thread.join().unwrap();
    }
    for block in taken {
        block.check_and_free();
    }
}

/// Producers only allocate and consumers only free, as a window's thread drops what the
/// program's thread built: the consumers' lists overflow into the shared pool, the producers
/// refill from it, and the chunks obtained stop growing once the blocks in flight are
/// bounded.
#[test]
fn producers_and_consumers_keep_the_pool_bounded() {
    if cfg!(miri) {
        // The bound is about hundreds of thousands of blocks; the paths are covered above.
        return;
    }
    const PAIRS: usize = 4;
    const BATCH: usize = 500;
    const SIZES: [usize; 4] = [24, 100, 400, 1000];
    let run = |batches: usize| {
        let threads: Vec<_> = (0..PAIRS)
            .flat_map(|pair| {
                // At most eight batches in flight per pair.
                let (sender, receiver) = mpsc::sync_channel::<Vec<Owned>>(8);
                let producer = std::thread::spawn(move || {
                    for batch in 0..batches {
                        let blocks = (0..BATCH)
                            .map(|n| Owned::new(SIZES[(n + batch) % 4], 8, tag(pair, batch, n)))
                            .collect();
                        sender.send(blocks).unwrap();
                    }
                });
                let consumer = std::thread::spawn(move || {
                    for blocks in receiver {
                        for block in blocks {
                            block.check_and_free();
                        }
                    }
                });
                [producer, consumer]
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
    };
    run(300);
    let warm = prism_runtime::pool::chunk_bytes();
    run(1200);
    let grown = prism_runtime::pool::chunk_bytes() - warm;
    // Four times the blocks went through; the pool may obtain what the scheduling of a run
    // leaves in flight and in the lists of threads that are still alive, never a share of the
    // 2.4 million blocks (900 MiB) allocated. The other tests of this binary allocate
    // meanwhile.
    assert!(
        grown <= 96 * 1024 * 1024,
        "the pool obtained {} more bytes of chunks",
        grown
    );
}

/// The edges of what is pooled, through the global allocator's entry points: sizes around
/// each class and the pool's limit, alignments up to a page, zeroed allocations of blocks
/// that held other bytes, and reallocations between every pair of them.
#[test]
fn the_global_allocator_serves_every_layout() {
    let sizes = [
        1usize, 15, 16, 17, 255, 256, 257, 1023, 1024, 1025, 4096, 70_000,
    ];
    let alignments = [1usize, 2, 8, 16, 32, 64, 4096];
    for alignment in alignments {
        for size in sizes {
            let layout = Layout::from_size_align(size, alignment).unwrap();
            // SAFETY: non-zero layouts; each block is freed once with its last layout.
            unsafe {
                // A block that held other bytes comes back zeroed.
                let dirty = PoolAllocator.alloc(layout);
                assert!(!dirty.is_null());
                assert_eq!(dirty as usize % alignment, 0);
                dirty.write_bytes(0xff, size);
                PoolAllocator.dealloc(dirty, layout);
                let zeroed = PoolAllocator.alloc_zeroed(layout);
                assert_eq!(zeroed as usize % alignment, 0);
                assert!(std::slice::from_raw_parts(zeroed, size)
                    .iter()
                    .all(|byte| *byte == 0));
                PoolAllocator.dealloc(zeroed, layout);
                for new_size in sizes {
                    let block = PoolAllocator.alloc(layout);
                    for index in 0..size.min(64) {
                        block.add(index).write(index as u8 ^ 0x3c);
                    }
                    block.add(size - 1).write(0x77);
                    let moved = PoolAllocator.realloc(block, layout, new_size);
                    assert!(!moved.is_null());
                    assert_eq!(moved as usize % alignment, 0);
                    let kept = size.min(new_size);
                    for index in 0..kept.min(64) {
                        let expected = if index == size - 1 {
                            0x77
                        } else {
                            index as u8 ^ 0x3c
                        };
                        assert_eq!(moved.add(index).read(), expected);
                    }
                    if new_size >= size {
                        assert_eq!(moved.add(size - 1).read(), 0x77);
                    }
                    // The whole new block is this caller's to write.
                    moved.write_bytes(0x11, new_size);
                    let new_layout = Layout::from_size_align(new_size, alignment).unwrap();
                    PoolAllocator.dealloc(moved, new_layout);
                }
            }
        }
    }
}

/// The runtime's entry points at the same edges: zero-sized requests allocate nothing, the
/// last pooled size and the first one that is not are both served, an alignment over the
/// pool's goes to the system allocator, and a buffer reallocated down and up keeps its bytes.
#[test]
fn the_entry_points_serve_the_edges() {
    use prism_runtime::{prism_rt_allocate, prism_rt_free, prism_rt_reallocate};
    // SAFETY: every free and reallocation gives the size and alignment of its allocation.
    unsafe {
        for alignment in [1usize, 2, 4, 8, 16, 32, 64, 4096] {
            let empty = prism_rt_allocate(0, alignment);
            assert_eq!(empty as usize, alignment, "a dangling pointer, aligned");
            prism_rt_free(empty, 0, alignment);
            let mut held = Vec::new();
            for size in [1usize, 16, 17, 1023, 1024, 1025, 2048, 100_000] {
                let block = prism_rt_allocate(size, alignment);
                assert_eq!(block as usize % alignment, 0);
                block.write_bytes(size as u8, size);
                held.push((block, size));
            }
            for (block, size) in held {
                assert!(std::slice::from_raw_parts(block, size)
                    .iter()
                    .all(|byte| *byte == size as u8));
                // Down into the smallest class, up across the pool's limit, and back.
                let mut block = block;
                let mut current = size;
                for next in [1usize, 1024, 1025, 16, 5000, 1000] {
                    let first = block.read();
                    block = prism_rt_reallocate(block, current, next, alignment);
                    assert_eq!(block as usize % alignment, 0);
                    assert_eq!(block.read(), first, "the first byte is kept");
                    block.add(1).write_bytes(0x42, next - 1);
                    current = next;
                }
                prism_rt_free(block, current, alignment);
            }
        }
        // A reallocation within a class keeps the address; one to the next class moves.
        let block = allocate(100, 8);
        assert_eq!(reallocate(block, 100, 112, 8), block);
        let moved = reallocate(block, 112, 113, 8);
        assert_ne!(moved, block);
        free(moved, 113, 8);
    }
}

/// A request no system can serve gives null through the global allocator, and leaves the
/// pool as it was.
#[test]
fn a_request_too_large_gives_null() {
    if cfg!(miri) {
        // Miri's allocator ends the program instead of giving null.
        return;
    }
    // SAFETY: valid layouts; null is not freed.
    unsafe {
        let huge = Layout::from_size_align(isize::MAX as usize - 4095, 4096).unwrap();
        assert!(PoolAllocator.alloc(huge).is_null());
        assert!(PoolAllocator.alloc_zeroed(huge).is_null());
        let layout = Layout::from_size_align(64, 8).unwrap();
        let block = PoolAllocator.alloc(layout);
        block.write_bytes(5, 64);
        // A failed reallocation leaves the block allocated, with its bytes.
        assert!(PoolAllocator
            .realloc(block, layout, isize::MAX as usize - 4095)
            .is_null());
        assert!(std::slice::from_raw_parts(block, 64)
            .iter()
            .all(|byte| *byte == 5));
        PoolAllocator.dealloc(block, layout);
    }
}
