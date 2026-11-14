//! The pool allocator (`pool-allocator`, the `code-generation` delta): size classes, blocks
//! without header, reuse, frees on other threads, threads that end, and what the pool keeps.
//!
//! The tests read how many bytes of chunks the pool obtained, which is process-wide, so they
//! run one at a time ([`lock`]). This binary's global allocator is the system's: only the calls
//! below reach the pool.

use prism_runtime::pool::{
    allocate, chunk_bytes, class_size, free, is_pooled, list_limit, reallocate,
    release_thread_cache, size_class, thread_cache_ended, BLOCK_ALIGNMENT, CHUNK_SIZE, CLASSES,
    SMALL_LIMIT,
};
use std::cell::Cell;
use std::process::Command;

fn lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A pointer another thread may free.
struct Sent(*mut u8);
// SAFETY: a block of the pool is plain memory; the tests hand each to one thread at a time.
unsafe impl Send for Sent {}

/// Allocates `count` blocks of `size` bytes and fills each with a byte of its index.
fn allocate_filled(count: usize, size: usize) -> Vec<Sent> {
    (0..count)
        .map(|index| {
            // SAFETY: a positive size and a valid alignment.
            let block = unsafe { allocate(size, 8) };
            assert!(!block.is_null());
            // SAFETY: the block is `size` bytes long.
            unsafe { block.write_bytes(index as u8, size) };
            Sent(block)
        })
        .collect()
}

/// Checks that each block still holds its fill, and frees it.
fn check_and_free(blocks: Vec<Sent>, size: usize) {
    for (index, block) in blocks.into_iter().enumerate() {
        // SAFETY: the block is live and `size` bytes long, and freed once.
        unsafe {
            let bytes = std::slice::from_raw_parts(block.0, size);
            assert!(
                bytes.iter().all(|byte| *byte == index as u8),
                "block {} lost its bytes",
                index
            );
            free(block.0, size, 8);
        }
    }
}

/// code-generation: "Requests map to size classes".
#[test]
fn requests_map_to_size_classes() {
    for size in 1..=SMALL_LIMIT {
        let class = size_class(size);
        assert!(class < CLASSES);
        assert!(class_size(class) >= size, "size {}", size);
        assert_eq!(class_size(class) % BLOCK_ALIGNMENT, 0);
        if class > 0 {
            assert!(
                class_size(class - 1) < size,
                "size {} fits a smaller class",
                size
            );
        }
    }
    let class_of = |size: usize| class_size(size_class(size));
    assert_eq!(class_of(1), 16);
    assert_eq!(class_of(16), 16);
    assert_eq!(class_of(17), 32);
    assert_eq!(class_of(256), 256);
    assert_eq!(class_of(257), 320);
    assert_eq!(class_of(513), 640);
    assert_eq!(class_of(1024), 1024);
    assert!(is_pooled(1024, 16));
    assert!(!is_pooled(1025, 8));
    assert!(!is_pooled(64, 32));
    // Every 16 bytes up to 256, then four classes per doubling.
    let sizes: Vec<usize> = (0..CLASSES).map(class_size).collect();
    assert_eq!(&sizes[..4], &[16, 32, 48, 64]);
    assert_eq!(
        &sizes[15..],
        &[256, 320, 384, 448, 512, 640, 768, 896, 1024]
    );
    // A list holds 256 KiB of blocks, between 64 and 4,096 blocks.
    assert_eq!(list_limit(size_class(16)), 4096);
    assert_eq!(list_limit(size_class(128)), 2048);
    assert_eq!(list_limit(size_class(1024)), 256);
}

/// The variable telling a child process which test it is the child of.
const CHILD: &str = "PRISM_POOL_CHILD";

/// code-generation: "Blocks have no header". The child process is the first user of its pool,
/// so its blocks are carved in a row from a new chunk.
#[test]
fn blocks_have_no_header() {
    if std::env::var(CHILD).as_deref() == Ok("blocks_have_no_header") {
        let blocks: Vec<*mut u8> = (0..64)
            .map(|index| {
                // SAFETY: a positive size and a valid alignment; the block is 16 bytes long.
                unsafe {
                    let block = allocate(16, 8);
                    block.write_bytes(index as u8, 16);
                    block
                }
            })
            .collect();
        for (index, block) in blocks.iter().enumerate() {
            assert_eq!(*block as usize % 16, 0);
            assert_eq!(*block as usize, blocks[0] as usize + 16 * index);
            // SAFETY: the block is live and 16 bytes long.
            let bytes = unsafe { std::slice::from_raw_parts(*block, 16) };
            assert!(bytes.iter().all(|byte| *byte == index as u8));
        }
        assert_eq!(chunk_bytes(), CHUNK_SIZE);
        return;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "blocks_have_no_header", "--test-threads", "1"])
        .env(CHILD, "blocks_have_no_header")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// code-generation: "Blocks of a class are next to one another". The child process is the
/// first user of its pool, so each class carves its blocks from a new chunk of its own.
#[test]
fn blocks_of_a_class_are_next_to_one_another() {
    let name = "blocks_of_a_class_are_next_to_one_another";
    if std::env::var(CHILD).as_deref() == Ok(name) {
        let sizes = [24usize, 200, 1000];
        let mut previous = [std::ptr::null_mut::<u8>(); 3];
        for round in 0..60 {
            for (index, size) in sizes.iter().enumerate() {
                // SAFETY: a positive size and a valid alignment; the block is `size` bytes
                // long.
                let block = unsafe {
                    let block = allocate(*size, 8);
                    block.write_bytes(round as u8, *size);
                    block
                };
                if round > 0 {
                    let class = class_size(size_class(*size));
                    assert_eq!(block as usize, previous[index] as usize + class);
                }
                previous[index] = block;
            }
        }
        assert_eq!(class_size(size_class(24)), 32);
        assert_eq!(class_size(size_class(200)), 208);
        assert_eq!(class_size(size_class(1000)), 1024);
        assert_eq!(chunk_bytes(), 3 * CHUNK_SIZE);
        return;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--test-threads", "1"])
        .env(CHILD, name)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The runtime's entry points are the pool: nothing in this process tracks or counts
/// allocations, so they take their inline fast paths, and what one frees the other gives.
#[test]
fn the_entry_points_reach_the_pool() {
    use prism_runtime::{prism_rt_allocate, prism_rt_free, prism_rt_reallocate};
    let _lock = lock();
    // SAFETY: every free and reallocation gives the size and alignment of its allocation.
    unsafe {
        let first = prism_rt_allocate(48, 8);
        prism_rt_free(first, 48, 8);
        assert_eq!(prism_rt_allocate(40, 8), first, "the block freed last");
        free(first, 40, 8);
        assert_eq!(allocate(48, 8), first);
        prism_rt_free(first, 48, 8);
        // More blocks than a list keeps: the frees give half of the list to the shared pool,
        // several times, and the allocations of the next round take the chains back.
        let mut after_first_round = None;
        for _ in 0..3 {
            let blocks: Vec<*mut u8> = (0..20_000usize)
                .map(|index| {
                    let block = prism_rt_allocate(48, 8);
                    block.cast::<usize>().write(index);
                    block
                })
                .collect();
            for (index, block) in blocks.into_iter().enumerate() {
                assert_eq!(block.cast::<usize>().read(), index);
                prism_rt_free(block, 48, 8);
            }
            // Only the first round obtains chunks.
            let chunks = *after_first_round.get_or_insert(chunk_bytes());
            assert_eq!(chunk_bytes(), chunks);
        }
        // A list buffer growing through the classes and out of the pool keeps its elements.
        let mut size = 32;
        let mut buffer = prism_rt_allocate(size, 8);
        buffer.write_bytes(9, size);
        while size < 100_000 {
            buffer = prism_rt_reallocate(buffer, size, size * 2, 8);
            assert!(std::slice::from_raw_parts(buffer, size)
                .iter()
                .all(|byte| *byte == 9));
            buffer.add(size).write_bytes(9, size);
            size *= 2;
        }
        prism_rt_free(buffer, size, 8);
        // A zero-sized request allocates nothing.
        let empty = prism_rt_allocate(0, 8);
        assert_eq!(empty as usize, 8);
        prism_rt_free(empty, 0, 8);
    }
}

/// code-generation: "A loop reuses one block".
#[test]
fn a_loop_reuses_one_block() {
    let _lock = lock();
    // SAFETY: each block is freed once, with its size and alignment.
    unsafe {
        let first = allocate(48, 8);
        free(first, 48, 8);
        let chunks = chunk_bytes();
        for _ in 0..1_000_000 {
            let block = allocate(48, 8);
            assert_eq!(block, first);
            free(block, 48, 8);
        }
        assert_eq!(chunk_bytes(), chunks);
    }
}

/// code-generation: "A reallocation within a class keeps the address".
#[test]
fn a_reallocation_within_a_class_keeps_the_address() {
    let _lock = lock();
    let kept = |block: *mut u8| {
        // SAFETY: the block is at least 33 bytes long.
        let bytes = unsafe { std::slice::from_raw_parts(block, 33) };
        assert!(bytes.iter().enumerate().all(|(i, byte)| *byte == i as u8));
    };
    // SAFETY: each size is the one the block was last given, and the block is freed once.
    unsafe {
        let block = allocate(33, 8);
        for index in 0..33 {
            block.add(index).write(index as u8);
        }
        // 33 and 48 bytes have the 48-byte class.
        let same = reallocate(block, 33, 48, 8);
        assert_eq!(same, block);
        kept(same);
        let moved = reallocate(same, 48, 49, 8);
        assert_ne!(moved, same);
        kept(moved);
        // Out of the pool, then between two sizes the system allocator serves.
        let large = reallocate(moved, 49, 2000, 8);
        assert_ne!(large, moved);
        kept(large);
        let larger = reallocate(large, 2000, 4000, 8);
        kept(larger);
        // And back into the pool.
        let small = reallocate(larger, 4000, 40, 8);
        kept(small);
        free(small, 40, 8);
    }
}

/// code-generation: "A block freed on another thread is reused".
#[test]
fn a_block_freed_on_another_thread_is_reused() {
    let _lock = lock();
    const COUNT: usize = 100_000;
    let blocks = allocate_filled(COUNT, 48);
    std::thread::spawn(move || check_and_free(blocks, 48))
        .join()
        .unwrap();
    let chunks = chunk_bytes();
    let blocks = allocate_filled(COUNT, 48);
    assert_eq!(chunk_bytes(), chunks, "the second round obtained chunks");
    check_and_free(blocks, 48);
}

/// code-generation: "A thread that only frees keeps a bounded list".
#[test]
fn a_thread_that_only_frees_keeps_a_bounded_list() {
    let _lock = lock();
    const COUNT: usize = 100_000;
    let blocks = allocate_filled(COUNT, 48);
    let (freed, wait_for_freed) = std::sync::mpsc::channel();
    let (end, wait_for_end) = std::sync::mpsc::channel::<()>();
    let consumer = std::thread::spawn(move || {
        check_and_free(blocks, 48);
        freed.send(()).unwrap();
        // The thread stays alive, with what its list holds.
        let _ = wait_for_end.recv();
    });
    wait_for_freed.recv().unwrap();
    let chunks = chunk_bytes();
    let blocks = allocate_filled(COUNT, 48);
    let obtained = chunk_bytes() - chunks;
    assert!(
        obtained <= 256 * 1024,
        "the second round obtained {} bytes of chunks",
        obtained
    );
    check_and_free(blocks, 48);
    end.send(()).unwrap();
    consumer.join().unwrap();
}

/// code-generation: "A thread's memory serves the next thread".
#[test]
fn a_threads_memory_serves_the_next_thread() {
    let _lock = lock();
    let mut after_first = 0;
    for thread in 0..10 {
        std::thread::spawn(|| check_and_free(allocate_filled(10_000, 64), 64))
            .join()
            .unwrap();
        if thread == 0 {
            after_first = chunk_bytes();
        }
    }
    assert_eq!(chunk_bytes(), after_first);
}

/// code-generation: "A parked thread's memory serves the next run". The thread releases its
/// cache as the program's thread does before it parks under a watch session.
#[test]
fn a_parked_threads_memory_serves_the_next_run() {
    let _lock = lock();
    let (released, wait_for_released) = std::sync::mpsc::channel();
    let (go_on, wait_to_go_on) = std::sync::mpsc::channel::<()>();
    let parked = std::thread::spawn(move || {
        check_and_free(allocate_filled(10_000, 64), 64);
        release_thread_cache();
        released.send(()).unwrap();
        wait_to_go_on.recv().unwrap();
        // A thread that released its cache may still allocate: its cache starts anew.
        check_and_free(allocate_filled(100, 64), 64);
    });
    wait_for_released.recv().unwrap();
    let chunks = chunk_bytes();
    std::thread::spawn(|| check_and_free(allocate_filled(10_000, 64), 64))
        .join()
        .unwrap();
    assert_eq!(chunk_bytes(), chunks, "the next run obtained chunks");
    go_on.send(()).unwrap();
    parked.join().unwrap();
    assert_eq!(chunk_bytes(), chunks);
}

thread_local! {
    /// A block the thread's destructor frees, and what the destructor saw.
    static LATE: Late = const { Late(Cell::new(std::ptr::null_mut())) };
}
static SAW_ENDED_CACHE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct Late(Cell<*mut u8>);

impl Drop for Late {
    fn drop(&mut self) {
        // SAFETY: the block was allocated with this size and alignment, and so is the next.
        unsafe {
            free(self.0.get(), 200, 8);
            let block = allocate(200, 8);
            assert!(!block.is_null());
            block.write_bytes(7, 200);
            SAW_ENDED_CACHE.store(thread_cache_ended(), std::sync::atomic::Ordering::SeqCst);
            free(block, 200, 8);
        }
    }
}

/// code-generation: "A destructor allocates after the pool's own". Thread-local destructors
/// run in the reverse order of their registration, so the value registered before the thread's
/// first allocation is destroyed after the pool's exit guard.
#[test]
fn a_destructor_allocates_after_the_pools_own() {
    let _lock = lock();
    std::thread::spawn(|| {
        // Registers the destructor of `LATE`, then allocates, which registers the pool's.
        LATE.with(|late| late.0.set(std::ptr::null_mut()));
        // SAFETY: a positive size and a valid alignment.
        let block = unsafe { allocate(200, 8) };
        LATE.with(|late| late.0.set(block));
    })
    .join()
    .unwrap();
    assert!(
        SAW_ENDED_CACHE.load(std::sync::atomic::Ordering::SeqCst),
        "the destructor ran before the pool's exit guard"
    );
    let chunks = chunk_bytes();
    std::thread::spawn(|| {
        // SAFETY: a positive size and a valid alignment; freed once.
        unsafe {
            let block = allocate(200, 8);
            assert!(!block.is_null());
            free(block, 200, 8);
        }
    })
    .join()
    .unwrap();
    assert_eq!(chunk_bytes(), chunks);
}

/// code-generation: "Freed memory serves the next allocations".
#[test]
fn freed_memory_serves_the_next_allocations() {
    let _lock = lock();
    let before = chunk_bytes();
    check_and_free(allocate_filled(100_000, 64), 64);
    let chunks = chunk_bytes();
    assert!(chunks >= before);
    check_and_free(allocate_filled(100_000, 64), 64);
    assert_eq!(chunk_bytes(), chunks);
}

/// Every class and the sizes around the pool's limit, allocated together, hold their bytes.
#[test]
fn blocks_of_every_size_are_apart() {
    let _lock = lock();
    let sizes: Vec<usize> = (1..=1100).chain([2048, 4096, 70_000]).collect();
    let blocks: Vec<(*mut u8, usize)> = sizes
        .iter()
        .map(|size| {
            // SAFETY: a positive size and a valid alignment; the block is `size` bytes long.
            unsafe {
                let block = allocate(*size, 16);
                assert_eq!(block as usize % 16, 0);
                block.write_bytes(*size as u8, *size);
                (block, *size)
            }
        })
        .collect();
    for (block, size) in blocks {
        // SAFETY: the block is live and `size` bytes long, and freed once.
        unsafe {
            let bytes = std::slice::from_raw_parts(block, size);
            assert!(
                bytes.iter().all(|byte| *byte == size as u8),
                "size {}",
                size
            );
            free(block, size, 16);
        }
    }
    // An alignment over the pool's goes to the system allocator, whatever the size.
    for alignment in [32usize, 64, 4096] {
        for size in [8usize, 64, 1024, 5000] {
            // SAFETY: a positive size and a power-of-two alignment; freed once.
            unsafe {
                let block = allocate(size, alignment);
                assert_eq!(block as usize % alignment, 0);
                block.write_bytes(1, size);
                let grown = reallocate(block, size, size * 3, alignment);
                assert_eq!(grown as usize % alignment, 0);
                assert!(std::slice::from_raw_parts(grown, size)
                    .iter()
                    .all(|byte| *byte == 1));
                free(grown, size * 3, alignment);
            }
        }
    }
}
