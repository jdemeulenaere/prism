//! The counting allocator as a process's global allocator, as the `prism` binary declares it
//! (D7 of `reactive-app-verification`): allocating on a thread that never touched its counts
//! does not recurse into the allocator, and the counts follow what the thread allocates,
//! through Rust's allocator or through the runtime's allocation functions, which reach the
//! pool without it (D3 of `pool-allocator`).

use prism_runtime::allocation_counter::{enable, thread_counts, CountingAllocator};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn a_fresh_thread_allocates_through_the_counting_allocator() {
    enable();
    let counts = std::thread::spawn(|| {
        // The thread's first allocation is also its first touch of the counts.
        let before = thread_counts();
        let boxed = std::hint::black_box(Box::new([0u8; 64]));
        let mut grown = std::hint::black_box(vec![1u8; 8]);
        grown.reserve(1024);
        drop(boxed);
        drop(grown);
        let after = thread_counts();
        (after.0 - before.0, after.1 - before.1)
    })
    .join()
    .unwrap();
    // The box, the vector and its growth (one of each), then the two frees.
    assert_eq!(counts, (3, 3));
}

/// code-generation: "Runtime allocations are counted once".
#[test]
fn runtime_allocations_are_counted_once() {
    enable();
    let counts = std::thread::spawn(|| {
        let before = thread_counts();
        let pointer = prism_runtime::prism_rt_allocate(40, 8);
        // SAFETY: each call gives the size and alignment the allocation has.
        unsafe {
            let grown = prism_runtime::prism_rt_reallocate(pointer, 40, 400, 8);
            prism_runtime::prism_rt_free(grown, 400, 8);
        }
        drop(std::hint::black_box(Box::new(7u64)));
        // A zero-sized request allocates nothing and counts for nothing.
        let empty = prism_runtime::prism_rt_allocate(0, 8);
        // SAFETY: a zero-sized allocation is freed with its size.
        unsafe { prism_runtime::prism_rt_free(empty, 0, 8) };
        let after = thread_counts();
        (after.0 - before.0, after.1 - before.1)
    })
    .join()
    .unwrap();
    // The allocation, the reallocation (one of each), the free, then the box and its drop.
    assert_eq!(counts, (3, 3));
}

/// The pool is this process's allocator: a thread's blocks come from it, zeroed when asked,
/// and move between classes and out of the pool as they grow.
#[test]
fn rust_allocations_come_from_the_pool() {
    std::thread::spawn(|| {
        let mut values: Vec<u64> = Vec::new();
        for value in 0..100_000 {
            values.push(value);
        }
        assert!(values.iter().copied().eq(0..100_000));
        // A zeroed allocation of a block that held something else before.
        drop(std::hint::black_box(vec![0xFFu8; 100]));
        let zeroed: Vec<u8> = std::hint::black_box(vec![0u8; 100]);
        assert!(zeroed.iter().all(|byte| *byte == 0));
        let strings: Vec<String> = (0..1000).map(|n| "x".repeat(n)).collect();
        assert!(strings.iter().enumerate().all(|(n, s)| s.len() == n));
    })
    .join()
    .unwrap();
}
