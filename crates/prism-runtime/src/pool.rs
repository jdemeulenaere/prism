//! The pool allocator (`pool-allocator`): per-thread free lists by size class over chunks
//! obtained from the system, behind [`crate::prism_rt_allocate`] and [`crate::prism_rt_free`]
//! and, in the `prism` binary, behind Rust's global allocator ([`PoolAllocator`]).
//!
//! # What is pooled
//!
//! A request of at most [`SMALL_LIMIT`] bytes aligned to at most [`BLOCK_ALIGNMENT`] is served
//! from the pool, by one of [`CLASSES`] size classes: every 16 bytes up to 256, then four
//! classes per doubling (320, 384, 448, 512, 640, 768, 896, 1,024). Any other request goes to
//! the system allocator. Both the allocation and the free are given the size and the
//! alignment, so a block has no header: the free finds the class, or the system allocator,
//! from the same two numbers (D2 of `pool-allocator`).
//!
//! # A thread's cache
//!
//! Each thread has a cache ([`ThreadCache`], a `const` thread-local without destructor): per
//! class, a list of free blocks linked through their first word, its length, and a region.
//! Allocating pops the list's head and freeing pushes it, so the block freed last is the next
//! one given. When a list is empty, the thread takes a chain of blocks from the shared pool, or
//! else carves a few blocks from the class's region, the unused end of a chunk of
//! [`CHUNK_SIZE`] bytes. A chunk holds blocks of one class only, so the blocks of a class are
//! next to one another in the order they were first given, whatever else was allocated in
//! between: the runtimes walk objects of one type in sequence, and with chunks shared between
//! classes the 1,000-item app's frames after a pause were a quarter slower (D2).
//!
//! # Threads
//!
//! A block may be freed by any thread, whichever allocated it: it joins the freeing thread's
//! list, since a block of a class is the same anywhere. A list that reaches its limit
//! ([`list_limit`]) gives its older half to the shared pool ([`Central`]), from which any
//! thread refills; a thread that ends gives every list and every region (D4). So memory freed on
//! one thread serves the others, and a thread's cache is bounded. A thread whose cache was
//! given away and that still allocates, as destructors of other thread-locals may, works
//! straight from the shared pool.
//!
//! # The program thread
//!
//! Reaching a thread's cache is a thread-local access, which on macOS is a call of the
//! system's resolver: with it, an entry point that pops a block needs a frame, and saves what
//! it was given around the call. One thread at a time, the one that runs a program's
//! generated code ([`adopt_program_thread`]), finds its cache through a static instead, behind
//! one comparison of the thread register that proves the caller is that thread. The runtime's
//! entry points build their fast paths on that alone ([`pop_program_block`],
//! [`push_program_block`]): no call, no frame. Measured by `word_timing` and `share_timing`
//! (release, 2026-11-15): a `Double` boxed, cast back and released went from 3.3 ns to
//! 2.25 ns, and an object constructed and dropped from 3.3 ns to 2.6 ns. Every other thread
//! takes an entry point's out-of-line path, and Rust's own allocations ([`PoolAllocator`])
//! keep the thread-local access on every thread.
//!
//! # Memory is kept
//!
//! A chunk is never returned to the system, and a free block stays in its class (D5): the
//! pool's footprint is the sum over the classes of each class's peak. Requests above
//! [`SMALL_LIMIT`] are freed to the system as before.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, UnsafeCell};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

/// The largest request the pool serves, in bytes.
pub const SMALL_LIMIT: usize = 1024;

/// The alignment of every block of the pool, and the largest alignment it serves.
pub const BLOCK_ALIGNMENT: usize = 16;

/// The size of the chunks obtained from the system, in bytes.
pub const CHUNK_SIZE: usize = 64 * 1024;

/// How many size classes there are.
pub const CLASSES: usize = 24;

/// The classes of 16-byte steps: 16, 32, ... 256.
const LINEAR_CLASSES: usize = 16;

/// The block size of each class.
const CLASS_SIZES: [usize; CLASSES] = {
    let mut sizes = [0; CLASSES];
    let mut class = 0;
    while class < CLASSES {
        sizes[class] = if class < LINEAR_CLASSES {
            (class + 1) * 16
        } else {
            // Four classes per doubling above 256.
            let octave = (class - LINEAR_CLASSES) / 4;
            (256 << octave) + ((class - LINEAR_CLASSES) % 4 + 1) * (64 << octave)
        };
        class += 1;
    }
    sizes
};

/// The class of a request, by its size in 16-byte units rounded up: the smallest class that
/// holds it.
const CLASS_OF_UNITS: [u8; SMALL_LIMIT / 16 + 1] = {
    let mut table = [0u8; SMALL_LIMIT / 16 + 1];
    let mut units = 1;
    while units < table.len() {
        let mut class = 0;
        while CLASS_SIZES[class] < units * 16 {
            class += 1;
        }
        table[units] = class as u8;
        units += 1;
    }
    table
};

/// The bytes of free blocks a thread keeps per class before it gives half to the shared pool.
const LIST_BYTES: usize = 256 * 1024;

/// How many free blocks of `class` a thread keeps before it gives the older half to the shared
/// pool: [`LIST_BYTES`] of them, and between 64 and 4,096.
pub const fn list_limit(class: usize) -> u32 {
    let blocks = LIST_BYTES / CLASS_SIZES[class];
    if blocks > 4096 {
        4096
    } else if blocks < 64 {
        64
    } else {
        blocks as u32
    }
}

/// How many blocks of `class` a thread carves from its region at a time: about 1 KiB of them,
/// and between 4 and 64.
const fn carve_count(class: usize) -> usize {
    let blocks = 1024 / CLASS_SIZES[class];
    if blocks < 4 {
        4
    } else {
        blocks
    }
}

/// The size class of a request of `size` bytes, at most [`SMALL_LIMIT`].
#[inline]
pub fn size_class(size: usize) -> usize {
    CLASS_OF_UNITS[(size + 15) >> 4] as usize
}

/// The block size of `class`.
pub fn class_size(class: usize) -> usize {
    CLASS_SIZES[class]
}

/// Whether a request of `size` bytes aligned to `alignment` is served from the pool rather
/// than by the system allocator.
#[inline]
pub fn is_pooled(size: usize, alignment: usize) -> bool {
    size <= SMALL_LIMIT && alignment <= BLOCK_ALIGNMENT
}

/// The word at `index` of the free block `block`.
///
/// # Safety
///
/// `block` must be a free block of the pool, which is at least two words long and aligned.
#[inline]
unsafe fn word(block: *mut u8, index: usize) -> *mut *mut u8 {
    block.cast::<*mut u8>().add(index)
}

/// A thread's free blocks of one class: a list, and the region it carves new blocks from. A
/// free block holds the next block of its list in its first word.
struct FreeList {
    head: Cell<*mut u8>,
    count: Cell<u32>,
    /// The length at which the list gives half of its blocks away: [`list_limit`] while the
    /// cache is live, and zero before its first use and once it is released, so that the first
    /// free of a thread and every free after its release take the slow path.
    limit: Cell<u32>,
    /// The region: the unused end of a chunk of this class, empty or at least a block long.
    bump: Cell<*mut u8>,
    end: Cell<*mut u8>,
}

/// A thread's cache of free blocks.
struct ThreadCache {
    lists: [FreeList; CLASSES],
    state: Cell<CacheState>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CacheState {
    /// Never used, or released: the next use registers the thread's exit guard.
    Idle,
    Live,
    /// The thread's exit guard already ran: the thread works from the shared pool.
    Ended,
}

thread_local! {
    static CACHE: ThreadCache = const {
        ThreadCache {
            lists: [const {
                FreeList {
                    head: Cell::new(std::ptr::null_mut()),
                    count: Cell::new(0),
                    limit: Cell::new(0),
                    bump: Cell::new(std::ptr::null_mut()),
                    end: Cell::new(std::ptr::null_mut()),
                }
            }; CLASSES],
            state: Cell::new(CacheState::Idle),
        }
    };
    /// Gives the thread's cache to the shared pool when the thread ends. It is apart from
    /// [`CACHE`] so that the cache itself needs no destructor and no lazy initialization: its
    /// accesses compile to a thread-local address.
    static EXIT: ExitGuard = const { ExitGuard };
}

struct ExitGuard;

impl Drop for ExitGuard {
    fn drop(&mut self) {
        release_thread_cache();
    }
}

/// The thread pointer of the program thread ([`adopt_program_thread`]), or 0 when no thread
/// is: the thread whose cache the fast paths reach without a thread-local access.
static PROGRAM_THREAD: AtomicUsize = AtomicUsize::new(0);

/// The cache of the thread [`PROGRAM_THREAD`] names. Read by that thread alone, and written
/// only while no thread is the program thread, under [`ADOPTION`].
static PROGRAM_CACHE: AtomicPtr<ThreadCache> = AtomicPtr::new(std::ptr::null_mut());

/// Held while a thread becomes the program thread, so that two threads never write
/// [`PROGRAM_CACHE`] at once.
static ADOPTION: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A word that tells the calling thread from every other live thread, never 0, read without a
/// call wherever that is possible. On macOS on arm64, where a thread-local access is a call
/// of the system's resolver, it is the thread register: `TPIDRRO_EL0` holds the address of
/// the thread's descriptor above three bits of processor number, which the system's own
/// resolver masks the same way. Elsewhere (and under Miri, which runs no assembly) it is the
/// address of a thread-local byte, which is an offset from the thread register on the
/// targets where thread-locals are cheap.
#[inline(always)]
fn thread_pointer() -> usize {
    #[cfg(all(target_arch = "aarch64", target_os = "macos", not(miri)))]
    {
        let pointer: usize;
        // SAFETY: reading the thread register has no effect.
        unsafe {
            std::arch::asm!(
                "mrs {pointer}, tpidrro_el0",
                pointer = out(reg) pointer,
                options(nomem, nostack, preserves_flags, pure)
            );
        }
        pointer & !7
    }
    #[cfg(not(all(target_arch = "aarch64", target_os = "macos", not(miri))))]
    {
        thread_local! {
            static MARK: u8 = const { 0 };
        }
        MARK.with(|mark| mark as *const u8 as usize)
    }
}

/// Makes the calling thread the program thread, when no live thread is: the one thread whose
/// allocations and frees through the runtime's entry points reach its cache through a static
/// instead of a thread-local access, which is a call on macOS, and so make no call at all on
/// their fast paths ([`pop_program_block`], [`push_program_block`]). The thread that runs a
/// program's generated code asks for it when a run starts ([`crate::start`]).
///
/// It changes nothing but the cost. Every thread has its own cache, adopted or not; only the
/// adopted thread ever reads [`PROGRAM_CACHE`], which is its own cache; and any other thread
/// that calls an entry point takes its out-of-line path, which reaches that thread's cache.
/// While a thread is adopted, another one that asks is not. The adoption ends when the thread
/// says so ([`leave_program_thread`], at the end of a run) or gives its cache away
/// ([`release_thread_cache`], which its exit guard calls): always by the thread itself and
/// before its thread-locals are freed, so the pointer compared never names a dead thread.
pub fn adopt_program_thread() {
    let _adoption = ADOPTION
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if PROGRAM_THREAD.load(Ordering::Acquire) != 0 {
        return;
    }
    CACHE.with(|cache| {
        // The exit guard is what ends the adoption of a thread that ends: a cache without
        // one (a thread whose guard already ran) is not adopted.
        if cache.state.get() == CacheState::Idle {
            cache.start();
        }
        if cache.state.get() == CacheState::Live {
            PROGRAM_CACHE.store(cache as *const ThreadCache as *mut _, Ordering::Release);
            PROGRAM_THREAD.store(thread_pointer(), Ordering::Release);
        }
    })
}

/// Ends the calling thread's adoption as the program thread, if it has it: what the thread
/// that ran a program does when the run is over, before it tells anyone, so that the thread
/// of the next run finds the place free.
pub fn leave_program_thread() {
    let pointer = thread_pointer();
    let _ = PROGRAM_THREAD.compare_exchange(pointer, 0, Ordering::AcqRel, Ordering::Acquire);
}

/// Whether the calling thread is the program thread ([`adopt_program_thread`]).
pub fn is_program_thread() -> bool {
    thread_pointer() == PROGRAM_THREAD.load(Ordering::Relaxed)
}

impl ThreadCache {
    /// Makes an idle cache live: sets the lists' limits and registers the exit guard. A thread
    /// whose guard already ran works from the shared pool instead.
    fn start(&self) {
        // Live, with its limits, before the registration, which may allocate.
        self.state.set(CacheState::Live);
        for (class, list) in self.lists.iter().enumerate() {
            list.limit.set(list_limit(class));
        }
        if EXIT.try_with(|_| ()).is_err() {
            self.give_everything();
            self.state.set(CacheState::Ended);
        }
    }

    /// Gives every list and every region to the shared pool, and makes every free take the
    /// slow path.
    fn give_everything(&self) {
        for (class, list) in self.lists.iter().enumerate() {
            list.limit.set(0);
            let head = list.head.replace(std::ptr::null_mut());
            let count = list.count.replace(0);
            if !head.is_null() {
                // SAFETY: the list is `count` free blocks of `class`, ended by null.
                unsafe { CENTRAL.give_chain(class, head, count as usize) };
            }
            let bump = list.bump.replace(std::ptr::null_mut());
            let end = list.end.replace(std::ptr::null_mut());
            // SAFETY: the region is the unused end of a chunk of `class`.
            unsafe { CENTRAL.give_region(class, bump, end) };
        }
    }

    /// Pushes the free block `block` on the list of `class`.
    ///
    /// # Safety
    ///
    /// `block` must be a block of `class` that nothing else uses.
    #[inline]
    unsafe fn push(&self, class: usize, block: *mut u8) {
        let list = &self.lists[class];
        word(block, 0).write(list.head.get());
        list.head.set(block);
        list.count.set(list.count.get() + 1);
    }

    /// Carves blocks of `class` from its region, replacing the region when it is used up by
    /// one the shared pool holds or by a new chunk, gives the first block and keeps the others
    /// on the class's list, in address order. Null when the system has no memory.
    fn carve(&self, class: usize) -> *mut u8 {
        let size = CLASS_SIZES[class];
        let list = &self.lists[class];
        let mut bump = list.bump.get();
        let mut end = list.end.get();
        if (end as usize) - (bump as usize) < size {
            // What is left of a chunk after its last block is under a block long.
            let Some(region) = CENTRAL.take_region(class).or_else(|| CENTRAL.new_chunk()) else {
                return std::ptr::null_mut();
            };
            (bump, end) = region;
            list.end.set(end);
        }
        let blocks = carve_count(class).min(((end as usize) - (bump as usize)) / size);
        // SAFETY: the region holds `blocks` blocks of `size` bytes from `bump`, which nothing
        // else uses.
        unsafe {
            if blocks > 1 {
                let first = bump.add(size);
                let mut block = first;
                for _ in 2..blocks {
                    let next = block.add(size);
                    word(block, 0).write(next);
                    block = next;
                }
                word(block, 0).write(list.head.get());
                list.head.set(first);
                list.count.set(list.count.get() + blocks as u32 - 1);
            }
            list.bump.set(bump.add(blocks * size));
        }
        bump
    }
}

/// The pool every thread shares: per class, a stack of chains of free blocks and a stack of
/// regions.
///
/// A chain is a list of blocks linked through their first word. The second word of its first
/// block holds the next chain of the stack, and the second word of its second block, when it
/// has one, how many blocks the chain has; so giving and taking a chain of any length is a
/// constant number of steps under the lock. A region is the unused end of a chunk, at least a
/// block long: its first word holds the next region of the stack and its second word its end.
struct Central {
    locked: AtomicBool,
    /// Written under the lock; read without it only to skip the lock when a class has no
    /// chain, which a thread may miss without harm (it carves fresh blocks instead).
    chains: [AtomicPtr<u8>; CLASSES],
    /// The regions threads left when they ended, under the lock.
    regions: [UnsafeCell<*mut u8>; CLASSES],
    /// The bytes of the chunks obtained from the system.
    chunk_bytes: AtomicUsize,
}

// SAFETY: the regions are only read and written under the lock, and the blocks the chains link
// belong to the pool.
unsafe impl Sync for Central {}

static CENTRAL: Central = Central::new();

/// The shared pool's lock, held for a few pointer writes and never while allocating: a spin
/// lock, since the allocator behind `std::sync::Mutex` may be this one.
struct CentralLock<'a>(&'a AtomicBool);

impl Drop for CentralLock<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Central {
    const fn new() -> Self {
        Central {
            locked: AtomicBool::new(false),
            chains: [const { AtomicPtr::new(std::ptr::null_mut()) }; CLASSES],
            regions: [const { UnsafeCell::new(std::ptr::null_mut()) }; CLASSES],
            chunk_bytes: AtomicUsize::new(0),
        }
    }

    /// A new chunk from the system, as a region; `None` when the system has no memory.
    fn new_chunk(&self) -> Option<(*mut u8, *mut u8)> {
        #[cfg(test)]
        if tests::SYSTEM_HAS_NO_MEMORY.get() {
            return None;
        }
        // SAFETY: the layout has a non-zero size and a power-of-two alignment.
        let chunk = unsafe {
            System.alloc(Layout::from_size_align_unchecked(
                CHUNK_SIZE,
                BLOCK_ALIGNMENT,
            ))
        };
        if chunk.is_null() {
            return None;
        }
        self.chunk_bytes.fetch_add(CHUNK_SIZE, Ordering::Relaxed);
        // SAFETY: the chunk is `CHUNK_SIZE` bytes long.
        Some((chunk, unsafe { chunk.add(CHUNK_SIZE) }))
    }

    fn lock(&self) -> CentralLock<'_> {
        let mut spins = 0u32;
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            spins += 1;
            if spins < 64 {
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
        CentralLock(&self.locked)
    }

    /// Pushes the chain of `count` blocks from `first` on the stack of `class`.
    ///
    /// # Safety
    ///
    /// The lock must be held, and the chain must be `count` free blocks of `class` linked
    /// through their first word and ended by null, with its length in its second block.
    unsafe fn push_chain(&self, class: usize, first: *mut u8) {
        word(first, 1).write(self.chains[class].load(Ordering::Relaxed));
        self.chains[class].store(first, Ordering::Relaxed);
    }

    /// Gives the chain of `count` blocks from `first` to the shared pool.
    ///
    /// # Safety
    ///
    /// The chain must be `count` free blocks of `class`, at least one, linked through their
    /// first word and ended by null.
    unsafe fn give_chain(&self, class: usize, first: *mut u8, count: usize) {
        let second = word(first, 0).read();
        if !second.is_null() {
            word(second, 1).write(std::ptr::without_provenance_mut(count));
        }
        let _lock = self.lock();
        self.push_chain(class, first);
    }

    /// Takes a chain of `class` from the shared pool: its first block and its length.
    fn take_chain(&self, class: usize) -> Option<(*mut u8, usize)> {
        if self.chains[class].load(Ordering::Relaxed).is_null() {
            return None;
        }
        let first = {
            let _lock = self.lock();
            let first = self.chains[class].load(Ordering::Relaxed);
            if first.is_null() {
                return None;
            }
            // SAFETY: a chain's first block holds the next chain in its second word.
            self.chains[class].store(unsafe { word(first, 1).read() }, Ordering::Relaxed);
            first
        };
        // SAFETY: the chain is this thread's now; its second block holds its length.
        let count = unsafe {
            let second = word(first, 0).read();
            if second.is_null() {
                1
            } else {
                word(second, 1).read() as usize
            }
        };
        Some((first, count))
    }

    /// Takes one block of `class` from the shared pool, for a thread without a cache: from a
    /// chain, or else carved from a shared region or a new chunk. Null when the system has no
    /// memory.
    fn take_block(&self, class: usize) -> *mut u8 {
        let size = CLASS_SIZES[class];
        {
            let _lock = self.lock();
            let first = self.chains[class].load(Ordering::Relaxed);
            // SAFETY: the lock is held; the words read and written are those of a chain's
            // first blocks.
            unsafe {
                if !first.is_null() {
                    // The chain loses its first block: its second block becomes the first,
                    // and its third holds the length.
                    let next_chain = word(first, 1).read();
                    let second = word(first, 0).read();
                    if second.is_null() {
                        self.chains[class].store(next_chain, Ordering::Relaxed);
                    } else {
                        let count = word(second, 1).read() as usize;
                        let third = word(second, 0).read();
                        if !third.is_null() {
                            word(third, 1).write(std::ptr::without_provenance_mut(count - 1));
                        }
                        word(second, 1).write(next_chain);
                        self.chains[class].store(second, Ordering::Relaxed);
                    }
                    return first;
                }
            }
        }
        // No chain: the first block of a region, whose rest goes back to the shared pool.
        let Some((bump, end)) = self.take_region(class).or_else(|| self.new_chunk()) else {
            return std::ptr::null_mut();
        };
        // SAFETY: the region is at least a block long, and this thread's until it is given.
        unsafe { self.give_region(class, bump.add(size), end) };
        bump
    }

    /// Gives one free block of `class` to the shared pool, as a chain of its own.
    ///
    /// # Safety
    ///
    /// `block` must be a block of `class` that nothing else uses.
    unsafe fn give_block(&self, class: usize, block: *mut u8) {
        word(block, 0).write(std::ptr::null_mut());
        let _lock = self.lock();
        self.push_chain(class, block);
    }

    /// Takes a region of `class` from the shared pool, if it holds one: its start and its end.
    fn take_region(&self, class: usize) -> Option<(*mut u8, *mut u8)> {
        let _lock = self.lock();
        // SAFETY: the lock is held, and a region's first two words hold the next region and
        // its end.
        unsafe {
            let regions = &mut *self.regions[class].get();
            let region = *regions;
            if region.is_null() {
                return None;
            }
            *regions = word(region, 0).read();
            Some((region, word(region, 1).read()))
        }
    }

    /// Gives the region from `bump` to `end` to the shared pool, unless it is under a block of
    /// `class` long.
    ///
    /// # Safety
    ///
    /// The region must be the unused end of a chunk of `class`, or empty.
    unsafe fn give_region(&self, class: usize, bump: *mut u8, end: *mut u8) {
        if (end as usize) - (bump as usize) < CLASS_SIZES[class] {
            return;
        }
        word(bump, 1).write(end);
        let _lock = self.lock();
        let regions = &mut *self.regions[class].get();
        word(bump, 0).write(*regions);
        *regions = bump;
    }
}

#[cold]
#[inline(never)]
fn allocate_slow(class: usize) -> *mut u8 {
    CACHE.with(|cache| {
        if cache.state.get() == CacheState::Idle {
            cache.start();
        }
        if cache.state.get() == CacheState::Ended {
            return CENTRAL.take_block(class);
        }
        let list = &cache.lists[class];
        // The registration of the exit guard may have allocated and left blocks.
        let head = list.head.get();
        if !head.is_null() {
            // SAFETY: a free block holds the next block of its list in its first word.
            list.head.set(unsafe { word(head, 0).read() });
            list.count.set(list.count.get() - 1);
            return head;
        }
        if let Some((first, count)) = CENTRAL.take_chain(class) {
            // SAFETY: the chain's blocks are free blocks of `class`, this thread's now.
            list.head.set(unsafe { word(first, 0).read() });
            list.count.set(count as u32 - 1);
            return first;
        }
        cache.carve(class)
    })
}

#[cold]
#[inline(never)]
unsafe fn free_slow(class: usize, block: *mut u8) {
    CACHE.with(|cache| {
        if cache.state.get() == CacheState::Idle {
            cache.start();
        }
        if cache.state.get() == CacheState::Ended {
            return CENTRAL.give_block(class, block);
        }
        let list = &cache.lists[class];
        let count = list.count.get();
        if count >= list.limit.get() {
            // The list keeps its newer half, which the thread touched last, and gives the
            // rest.
            debug_assert!(count >= 2, "a live list's limit is at least 64");
            let kept = count / 2;
            let mut last = list.head.get();
            for _ in 1..kept {
                last = word(last, 0).read();
            }
            let given = word(last, 0).read();
            word(last, 0).write(std::ptr::null_mut());
            list.count.set(kept);
            CENTRAL.give_chain(class, given, (count - kept) as usize);
        }
        cache.push(class, block);
    })
}

/// Pops a block for `size` bytes, between 1 and [`SMALL_LIMIT`], from the calling thread's
/// cache: the fast path of an allocation. Null when the thread's list of that class is empty.
#[inline(always)]
pub(crate) fn pop_block(size: usize) -> *mut u8 {
    let class = size_class(size);
    // SAFETY: the calling thread's cache, used by this thread alone.
    let list = unsafe { &(*thread_cache()).lists[class] };
    let head = list.head.get();
    if !head.is_null() {
        // SAFETY: a free block holds the next block of its list in its first word.
        list.head.set(unsafe { word(head, 0).read() });
        list.count.set(list.count.get() - 1);
    }
    head
}

/// The calling thread's cache, for the two fast paths. The cache has no destructor and no lazy
/// initialization, so its address is good for as long as the thread runs, and taking it is a
/// thread-local address and nothing else: the fast paths work on it in their callers' own
/// code, whatever the compiler decides about a closure given to `with`.
#[inline(always)]
fn thread_cache() -> *const ThreadCache {
    CACHE.with(|cache| cache as *const ThreadCache)
}

/// The cache of the program thread ([`adopt_program_thread`]) when the calling thread is that
/// thread, else null: one comparison of the thread pointer and no call, so a fast path built
/// on it alone is a leaf function, where a thread-local access is a call on macOS.
#[inline(always)]
fn program_cache() -> *const ThreadCache {
    if thread_pointer() == PROGRAM_THREAD.load(Ordering::Relaxed) {
        PROGRAM_CACHE.load(Ordering::Relaxed)
    } else {
        std::ptr::null()
    }
}

/// [`pop_block`] for the program thread alone: null, with nothing done, on any other thread.
/// The fast path of the runtime's entry points, which then make no call at all.
#[inline(always)]
pub(crate) fn pop_program_block(size: usize) -> *mut u8 {
    let cache = program_cache();
    if cache.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: the calling thread's own cache, used by this thread alone.
    let list = unsafe { &(*cache).lists[size_class(size)] };
    let head = list.head.get();
    if !head.is_null() {
        // SAFETY: a free block holds the next block of its list in its first word.
        list.head.set(unsafe { word(head, 0).read() });
        list.count.set(list.count.get() - 1);
    }
    head
}

/// [`push_block`] for the program thread alone: false, with nothing done, on any other
/// thread.
///
/// # Safety
///
/// As [`push_block`].
#[inline(always)]
pub(crate) unsafe fn push_program_block(pointer: *mut u8, size: usize) -> bool {
    let cache = program_cache();
    if cache.is_null() {
        return false;
    }
    let list = &(*cache).lists[size_class(size)];
    let count = list.count.get();
    if count >= list.limit.get() {
        return false;
    }
    word(pointer, 0).write(list.head.get());
    list.head.set(pointer);
    list.count.set(count + 1);
    true
}

/// Pushes the block at `pointer`, allocated for `size` bytes, on the calling thread's cache:
/// the fast path of a free. False, with nothing done, when the thread's list of that class is
/// at its limit.
///
/// # Safety
///
/// `pointer` must be a live block of the pool allocated for a size of the same class as
/// `size`.
#[inline(always)]
pub(crate) unsafe fn push_block(pointer: *mut u8, size: usize) -> bool {
    let class = size_class(size);
    let list = &(*thread_cache()).lists[class];
    let count = list.count.get();
    if count >= list.limit.get() {
        return false;
    }
    word(pointer, 0).write(list.head.get());
    list.head.set(pointer);
    list.count.set(count + 1);
    true
}

/// Allocates a block for `size` bytes, between 1 and [`SMALL_LIMIT`], from the calling
/// thread's cache. Null when the system has no memory.
#[inline]
fn allocate_small(size: usize) -> *mut u8 {
    let block = pop_block(size);
    if block.is_null() {
        return allocate_slow(size_class(size));
    }
    block
}

/// Frees the block at `pointer`, allocated for `size` bytes, to the calling thread's cache.
///
/// # Safety
///
/// `pointer` must be a live block of the pool allocated for a size of the same class as
/// `size`.
#[inline]
unsafe fn free_small(pointer: *mut u8, size: usize) {
    if !push_block(pointer, size) {
        free_slow(size_class(size), pointer)
    }
}

/// Allocates `size` bytes aligned to `alignment`: from the calling thread's pool when the
/// request is pooled ([`is_pooled`]), from the system allocator otherwise. Null when the
/// system has no memory. The memory is not initialized.
///
/// # Safety
///
/// `size` must be positive and, rounded up to `alignment`, a power of two, at most
/// `isize::MAX`.
#[inline]
pub unsafe fn allocate(size: usize, alignment: usize) -> *mut u8 {
    if is_pooled(size, alignment) {
        allocate_small(size)
    } else {
        System.alloc(Layout::from_size_align_unchecked(size, alignment))
    }
}

/// Frees the `size` bytes aligned to `alignment` at `pointer`, on any thread.
///
/// # Safety
///
/// `pointer` must be live memory that [`allocate`] or [`reallocate`] gave for `size` and
/// `alignment`.
#[inline]
pub unsafe fn free(pointer: *mut u8, size: usize, alignment: usize) {
    if is_pooled(size, alignment) {
        free_small(pointer, size)
    } else {
        System.dealloc(pointer, Layout::from_size_align_unchecked(size, alignment))
    }
}

/// Reallocates the `old_size` bytes aligned to `alignment` at `pointer` to `new_size` bytes,
/// keeping the bytes both sizes hold, and gives the new address: the old one when both sizes
/// have the same class. Null, with the old memory untouched, when the system has no memory.
///
/// # Safety
///
/// `pointer` must be live memory that [`allocate`] or this function gave for `old_size` and
/// `alignment`, and `new_size` must be a size [`allocate`] accepts with `alignment`.
pub unsafe fn reallocate(
    pointer: *mut u8,
    old_size: usize,
    new_size: usize,
    alignment: usize,
) -> *mut u8 {
    match (
        is_pooled(old_size, alignment),
        is_pooled(new_size, alignment),
    ) {
        (false, false) => {
            let old = Layout::from_size_align_unchecked(old_size, alignment);
            return System.realloc(pointer, old, new_size);
        }
        (true, true) if size_class(old_size) == size_class(new_size) => return pointer,
        _ => {}
    }
    let moved = allocate(new_size, alignment);
    if !moved.is_null() {
        std::ptr::copy_nonoverlapping(pointer, moved, old_size.min(new_size));
        free(pointer, old_size, alignment);
    }
    moved
}

/// Gives the calling thread's cache, its lists and its region, to the shared pool, where the
/// other threads find them. The thread's exit guard calls it when the thread ends; a thread
/// that will never run again, as the program's thread parked after a runtime error under a
/// watch session, calls it itself. The thread may allocate again: its cache starts anew. It
/// also ends the thread's adoption as the program thread ([`adopt_program_thread`]).
pub fn release_thread_cache() {
    leave_program_thread();
    CACHE.with(|cache| {
        cache.give_everything();
        cache.state.set(CacheState::Idle);
    })
}

/// Whether the calling thread's exit guard already ran, so that the thread works straight from
/// the shared pool: for the tests of that path.
#[doc(hidden)]
pub fn thread_cache_ended() -> bool {
    CACHE.with(|cache| cache.state.get() == CacheState::Ended)
}

/// The bytes of the chunks the pool obtained from the system since the process started. It
/// never decreases: chunks are not returned.
pub fn chunk_bytes() -> usize {
    CENTRAL.chunk_bytes.load(Ordering::Relaxed)
}

/// The pool as a global allocator: what [`allocate`], [`free`] and [`reallocate`] do, for
/// Rust's own allocations. The `prism` binary declares it, under its counter
/// ([`crate::allocation_counter::CountingAllocator`]), so that the compose and UI runtimes and
/// the compiler allocate from the pool too (D3 of `pool-allocator`).
#[derive(Debug, Default, Clone, Copy)]
pub struct PoolAllocator;

// SAFETY: blocks are valid for their layout (the pool's are aligned to `BLOCK_ALIGNMENT` and
// at least as long as the request), stay valid until freed, and nothing here unwinds.
unsafe impl GlobalAlloc for PoolAllocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        allocate(layout.size(), layout.align())
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !is_pooled(layout.size(), layout.align()) {
            return System.alloc_zeroed(layout);
        }
        let pointer = allocate_small(layout.size());
        if !pointer.is_null() {
            pointer.write_bytes(0, layout.size());
        }
        pointer
    }

    #[inline]
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        free(pointer, layout.size(), layout.align())
    }

    #[inline]
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        reallocate(pointer, layout.size(), new_size, layout.align())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// Makes [`Central::new_chunk`] fail on this thread, as when the system has no memory.
        pub(super) static SYSTEM_HAS_NO_MEMORY: Cell<bool> = const { Cell::new(false) };
    }

    /// Memory for blocks, aligned to [`BLOCK_ALIGNMENT`].
    fn buffer(bytes: usize) -> (Vec<u128>, *mut u8) {
        let mut buffer = vec![0u128; bytes / 16];
        let start = buffer.as_mut_ptr().cast::<u8>();
        (buffer, start)
    }

    /// Links `count` blocks of `class` from `start` into a list ended by null.
    unsafe fn link(start: *mut u8, class: usize, count: usize) -> *mut u8 {
        let size = CLASS_SIZES[class];
        for index in 0..count {
            let next = if index + 1 < count {
                start.add((index + 1) * size)
            } else {
                std::ptr::null_mut()
            };
            word(start.add(index * size), 0).write(next);
        }
        start
    }

    /// The blocks of the list from `first`.
    unsafe fn walk(first: *mut u8) -> Vec<*mut u8> {
        let mut blocks = Vec::new();
        let mut block = first;
        while !block.is_null() {
            blocks.push(block);
            block = word(block, 0).read();
        }
        blocks
    }

    /// Chains of every length are given and taken whole, with their length.
    #[test]
    fn chains_keep_their_length() {
        let central = Central::new();
        let class = size_class(48);
        let (_buffer, start) = buffer(48 * 16);
        // SAFETY: the blocks are in the buffer, which outlives the pool of this test.
        unsafe {
            for (offset, count) in [(0usize, 1usize), (1, 2), (3, 3), (6, 10)] {
                let first = link(start.add(offset * 48), class, count);
                central.give_chain(class, first, count);
            }
            // The stack gives the chain given last first.
            for (offset, count) in [(6usize, 10usize), (3, 3), (1, 2), (0, 1)] {
                let (first, length) = central.take_chain(class).unwrap();
                assert_eq!(first, start.add(offset * 48));
                assert_eq!(length, count);
                assert_eq!(walk(first).len(), count);
            }
            assert!(central.take_chain(class).is_none());
            assert!(central.take_chain(class + 1).is_none());
        }
    }

    /// A thread without a cache takes a chain's blocks one at a time, and the chain that is
    /// left keeps its length; then it carves from a shared region, and from a new chunk.
    #[test]
    fn single_blocks_leave_whole_chains() {
        let central = Central::new();
        let class = size_class(64);
        let (_buffer, start) = buffer(64 * 12);
        // SAFETY: the blocks are in the buffer, which outlives the pool of this test.
        unsafe {
            central.give_chain(class, link(start, class, 5), 5);
            central.give_block(class, start.add(5 * 64));
            // The single block given last, then the chain's blocks in order.
            assert_eq!(central.take_block(class), start.add(5 * 64));
            assert_eq!(central.take_block(class), start);
            assert_eq!(central.take_block(class), start.add(64));
            let (first, length) = central.take_chain(class).unwrap();
            assert_eq!((first, length), (start.add(2 * 64), 3));
            assert_eq!(walk(first).len(), 3);
            // Down to a chain of two, then of one.
            central.give_chain(class, link(start, class, 3), 3);
            assert_eq!(central.take_block(class), start);
            let (first, length) = central.take_chain(class).unwrap();
            assert_eq!((first, length), (start.add(64), 2));
            central.give_chain(class, link(start, class, 2), 2);
            assert_eq!(central.take_block(class), start);
            assert_eq!(central.take_chain(class), Some((start.add(64), 1)));
            assert!(central.take_chain(class).is_none());
            // No chain: a shared region, block by block, then a chunk of the system.
            central.give_region(class, start.add(6 * 64), start.add(8 * 64));
            assert_eq!(central.take_block(class), start.add(6 * 64));
            assert_eq!(central.take_block(class), start.add(7 * 64));
            assert_eq!(central.chunk_bytes.load(Ordering::Relaxed), 0);
            let fresh = central.take_block(class);
            assert!(!fresh.is_null());
            assert_eq!(central.chunk_bytes.load(Ordering::Relaxed), CHUNK_SIZE);
            assert_eq!(central.take_block(class), fresh.add(64));
            assert_eq!(central.chunk_bytes.load(Ordering::Relaxed), CHUNK_SIZE);
        }
    }

    /// Regions are kept per class, the one given last first, and one under a block long is
    /// not kept.
    #[test]
    fn regions_are_kept_by_class() {
        let central = Central::new();
        let (_buffer, start) = buffer(8192);
        let (small, large) = (size_class(64), size_class(1024));
        // SAFETY: the regions are in the buffer, which outlives the pool of this test.
        unsafe {
            central.give_region(small, start, start);
            central.give_region(small, start, start.add(48));
            assert!(central.take_region(small).is_none());
            central.give_region(small, start, start.add(64));
            central.give_region(small, start.add(1024), start.add(2048));
            central.give_region(large, start.add(4096), start.add(4096 + 2048));
            central.give_region(large, start.add(2048), start.add(2048 + 1023));
            assert_eq!(
                central.take_region(small),
                Some((start.add(1024), start.add(2048)))
            );
            assert_eq!(central.take_region(small), Some((start, start.add(64))));
            assert!(central.take_region(small).is_none());
            assert_eq!(
                central.take_region(large),
                Some((start.add(4096), start.add(4096 + 2048)))
            );
            assert!(central.take_region(large).is_none());
        }
    }

    /// A sequence of numbers that differs per seed.
    struct Random(u64);

    impl Random {
        fn below(&mut self, bound: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % bound as u64) as usize
        }
    }

    /// The lock is released when what holds it unwinds, so a panic never leaves the shared
    /// pool locked for the other threads.
    #[test]
    fn a_panic_releases_the_lock() {
        let central = Central::new();
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _lock = central.lock();
            panic!("while the lock is held");
        }));
        assert!(unwound.is_err());
        assert!(!central.locked.load(Ordering::Relaxed));
        let class = size_class(32);
        let (_buffer, start) = buffer(64);
        // SAFETY: the blocks are in the buffer, which outlives the pool of this test.
        unsafe { central.give_chain(class, link(start, class, 2), 2) };
        assert_eq!(central.take_chain(class), Some((start, 2)));
    }

    /// The lock under contention: threads give and take chains, single blocks and regions of
    /// one pool all at once, and every block and every region comes out exactly once, each
    /// chain with the length it says.
    #[test]
    fn the_shared_pool_loses_nothing_under_contention() {
        const THREADS: usize = if cfg!(miri) { 3 } else { 8 };
        const BLOCKS: usize = if cfg!(miri) { 24 } else { 400 };
        const STEPS: usize = if cfg!(miri) { 150 } else { 20_000 };
        const REGIONS: usize = 8;
        let central = Central::new();
        let (class, region_class) = (size_class(64), size_class(1024));
        // Single blocks are carved from this region when no chain is left, never from a chunk
        // of the system: it holds more blocks than every step of every thread could take.
        let carved_blocks = THREADS * STEPS + 1;
        let (_carving, carving_start) = buffer(64 * carved_blocks);
        // SAFETY: the region is in its buffer, which outlives the pool of this test.
        unsafe { central.give_region(class, carving_start, carving_start.add(64 * carved_blocks)) };
        let buffers: Vec<(Vec<u128>, usize)> = (0..THREADS)
            .map(|_| {
                let (buffer, start) = buffer(64 * BLOCKS + 2048 * REGIONS);
                (buffer, start as usize)
            })
            .collect();
        type Regions = Vec<(usize, usize)>;
        let (blocks, regions): (Vec<Vec<usize>>, Vec<Regions>) = std::thread::scope(|scope| {
            let threads: Vec<_> = buffers
                .iter()
                .enumerate()
                .map(|(thread, (_, start))| {
                    let (central, start) = (&central, *start);
                    scope.spawn(move || {
                        let mut random = Random(0x2545_f491_4f6c_dd1d + thread as u64);
                        let mut blocks: Vec<usize> =
                            (0..BLOCKS).map(|index| start + 64 * index).collect();
                        let region = |index: usize| start + 64 * BLOCKS + 2048 * index;
                        let mut regions: Vec<(usize, usize)> = (0..REGIONS)
                            .map(|index| (region(index), region(index) + 2048))
                            .collect();
                        // SAFETY: a block or a region is given by the one thread that
                        // holds it, and is this thread's once taken.
                        for _ in 0..STEPS {
                            unsafe {
                                match random.below(6) {
                                    0 if !blocks.is_empty() => {
                                        let count = 1 + random.below(blocks.len().min(9));
                                        let given = blocks.split_off(blocks.len() - count);
                                        for pair in given.windows(2) {
                                            word(pair[0] as *mut u8, 0).write(pair[1] as *mut u8);
                                        }
                                        word(given[count - 1] as *mut u8, 0)
                                            .write(std::ptr::null_mut());
                                        central.give_chain(class, given[0] as *mut u8, count);
                                    }
                                    1 if !blocks.is_empty() => {
                                        central.give_block(class, blocks.pop().unwrap() as *mut u8)
                                    }
                                    2 => {
                                        if let Some((first, count)) = central.take_chain(class) {
                                            let chain = walk(first);
                                            assert_eq!(chain.len(), count);
                                            blocks.extend(chain.into_iter().map(|b| b as usize));
                                        }
                                    }
                                    3 => {
                                        let block = central.take_block(class);
                                        assert!(!block.is_null());
                                        blocks.push(block as usize);
                                    }
                                    4 if !regions.is_empty() => {
                                        let (from, to) = regions.pop().unwrap();
                                        central.give_region(
                                            region_class,
                                            from as *mut u8,
                                            to as *mut u8,
                                        );
                                    }
                                    _ => {
                                        if let Some((from, to)) = central.take_region(region_class)
                                        {
                                            regions.push((from as usize, to as usize));
                                        }
                                    }
                                }
                            }
                        }
                        (blocks, regions)
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .unzip()
        });
        let mut blocks: Vec<usize> = blocks.into_iter().flatten().collect();
        while let Some((first, count)) = central.take_chain(class) {
            // SAFETY: the chain is this thread's now.
            let chain = unsafe { walk(first) };
            assert_eq!(chain.len(), count);
            blocks.extend(chain.into_iter().map(|block| block as usize));
        }
        let mut regions: Vec<(usize, usize)> = regions.into_iter().flatten().collect();
        while let Some((from, to)) = central.take_region(region_class) {
            regions.push((from as usize, to as usize));
        }
        // What is left of the carving region says how many blocks were carved from it. When
        // two threads found no chain at once, one of them found the region taken too and
        // carved a chunk of the system instead, whose rest is a region of the class as well.
        let carving_end = carving_start as usize + 64 * carved_blocks;
        let mut left = None;
        while let Some((from, to)) = central.take_region(class) {
            if to as usize == carving_end {
                left = Some(from);
            } else {
                assert!(central.chunk_bytes.load(Ordering::Relaxed) > 0);
            }
        }
        let left = left.expect("the carving region is not used up");
        let carved = (left as usize - carving_start as usize) / 64;
        let from_buffers = THREADS * BLOCKS;
        let own = |block: &usize| {
            buffers
                .iter()
                .any(|(_, start)| (*start..*start + 64 * BLOCKS).contains(block))
                || (carving_start as usize..left as usize).contains(block)
        };
        blocks.sort_unstable();
        assert!(
            blocks.windows(2).all(|pair| pair[0] != pair[1]),
            "a block came out twice"
        );
        assert_eq!(
            blocks.iter().filter(|block| own(block)).count(),
            from_buffers + carved
        );
        regions.sort_unstable();
        let mut expected: Vec<(usize, usize)> = buffers
            .iter()
            .flat_map(|(_, start)| {
                (0..REGIONS).map(move |index| {
                    let from = start + 64 * BLOCKS + 2048 * index;
                    (from, from + 2048)
                })
            })
            .collect();
        expected.sort_unstable();
        assert_eq!(regions, expected);
    }

    /// When the system has no memory, an allocation that needs a chunk gives null, a
    /// reallocation leaves its block as it was, and the pool serves the blocks it holds and,
    /// once the system has memory again, new ones.
    #[test]
    fn a_system_without_memory_gives_null() {
        // The pool is the process's: the tests that count its chunks run apart.
        let _lock = crate::allocation::test_lock();
        std::thread::spawn(|| {
            // SAFETY: positive sizes and a valid alignment; each block is freed once.
            unsafe {
                let small = allocate(100, 8);
                small.write_bytes(3, 100);
                SYSTEM_HAS_NO_MEMORY.set(true);
                // What the thread and the shared pool hold of the class is given, then null.
                let mut blocks = Vec::new();
                loop {
                    let block = allocate(440, 8);
                    if block.is_null() {
                        break;
                    }
                    block.write_bytes(blocks.len() as u8, 440);
                    blocks.push(block);
                    assert!(blocks.len() < 100_000, "the pool never ran out");
                }
                assert!(reallocate(small, 100, 440, 8).is_null());
                assert!(std::slice::from_raw_parts(small, 100)
                    .iter()
                    .all(|byte| *byte == 3));
                for (index, block) in blocks.iter().enumerate() {
                    assert!(std::slice::from_raw_parts(*block, 440)
                        .iter()
                        .all(|byte| *byte == index as u8));
                }
                // A thread without a cache gets null from an empty shared pool too.
                assert!(Central::new().take_block(size_class(440)).is_null());
                SYSTEM_HAS_NO_MEMORY.set(false);
                let fresh = allocate(440, 8);
                assert!(!fresh.is_null());
                assert!(!blocks.contains(&fresh));
                free(fresh, 440, 8);
                for block in blocks {
                    free(block, 440, 8);
                }
                free(small, 100, 8);
            }
        })
        .join()
        .unwrap();
    }
}
