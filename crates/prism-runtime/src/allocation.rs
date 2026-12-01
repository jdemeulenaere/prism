//! The runtime's allocation functions and allocation checking (D8, D12 and D13 of
//! `runtime-strings-and-drops`; `pool-allocator`).
//!
//! Every allocation of a running program goes through [`prism_rt_allocate`] and
//! [`prism_rt_free`], which take the size and alignment of the memory both when allocating and
//! when freeing, over the pool allocator ([`crate::pool`]): small requests come from the
//! calling thread's free lists by size class, which need no header since the free is told the
//! size, and the others from the system allocator. An allocation that fails, or a size no
//! allocation can have, is the runtime error "out of memory".
//!
//! Under `prism run --check-allocations` ([`crate::start`] with checking on), the runtime keeps
//! a map from the address of every live allocation to its size and alignment. A free the map
//! does not match ends the program with [`ALLOCATION_CHECK_EXIT_STATUS`]; when `main` returns,
//! [`crate::finish`] releases the memory of initialized top-level values, which are never
//! dropped otherwise, and reports the allocations still live. Without the option, the two
//! functions test two relaxed atomic flags and track nothing.
//!
//! The check also makes a use of freed memory show (D6 of `pool-allocator`): every allocation
//! is filled with [`FRESH_BYTE`] before the program gets it, every free fills the memory with
//! [`FREED_BYTE`], and the freed memory waits in a quarantine ([`Quarantine`]) instead of being
//! given again at once, so that a stale read finds the fill and a stale write is found when the
//! memory leaves the quarantine or `main` returns ([`FREED_MEMORY_WRITTEN_MESSAGE`]).

use crate::allocation_counter::{count_allocation, count_free};
use crate::output::flush;
use crate::panic::{panic_without_location, PanicKind};
use crate::pool;
use std::alloc::Layout;
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// The exit status of a program whose allocation check failed: it leaked memory or freed memory
/// that is not allocated. Distinct from `0` (`main` returned), `1` (the program did not compile)
/// and `101` (a runtime error), so a harness tells a compiler bug from a program error without
/// reading stderr.
pub const ALLOCATION_CHECK_EXIT_STATUS: i32 = 102;

/// The message of a free that matches no live allocation.
pub const INVALID_FREE_MESSAGE: &str = "allocation check: freed memory that is not allocated";

/// The message of a write found in freed memory.
pub const FREED_MEMORY_WRITTEN_MESSAGE: &str = "allocation check: freed memory was written";

/// The byte the check fills an allocation with before the program gets it, so that a read of
/// memory the program never wrote does not find the zeros of a fresh page: as a pointer,
/// `0xAAAA_AAAA_AAAA_AAAA` is no address.
pub const FRESH_BYTE: u8 = 0xAA;

/// The byte the check fills freed memory with: as a pointer, `0xDDDD_DDDD_DDDD_DDDD` is no
/// address, and as a size or a count it is no plausible one.
pub const FREED_BYTE: u8 = 0xDD;

/// How many freed allocations the quarantine holds at most.
pub const QUARANTINE_ALLOCATIONS: usize = 1024;

/// How many bytes of freed allocations the quarantine holds at most. A larger allocation is
/// filled and freed at once.
pub const QUARANTINE_BYTES: usize = 1024 * 1024;

/// Whether allocations are tracked.
static CHECKING: AtomicBool = AtomicBool::new(false);

/// Whether live objects are registered (`--check-allocations` or cycle reporting in `--watch`).
static TRACKING_OBJECTS: AtomicBool = AtomicBool::new(false);

/// Whether an allocation or a free has more to do than reach the pool: allocations are tracked,
/// live objects are registered, or allocations are counted (`--check-allocations`, `--watch`
/// cycle reporting, `--frame-stats`). Read by every allocation and free.
static INSTRUMENTED: AtomicBool = AtomicBool::new(false);

/// Whether the allocation check is on (`--check-allocations`).
#[inline(always)]
pub(crate) fn is_checking() -> bool {
    CHECKING.load(Ordering::Relaxed)
}

/// Whether live objects are recorded by [`crate::object`]: true under `--check-allocations` and
/// in sessions with cycle reporting active.
#[inline(always)]
pub(crate) fn is_tracking_objects() -> bool {
    TRACKING_OBJECTS.load(Ordering::Relaxed)
}

/// Whether allocations are instrumented: tracked by the allocation check or counted for frame
/// statistics. What [`crate::object`] reads to know whether it counts the boxes it makes (D16
/// of `uniform-words`).
#[inline(always)]
pub(crate) fn is_instrumented() -> bool {
    INSTRUMENTED.load(Ordering::Relaxed)
}

/// Records that allocations are counted from now on (`allocation_counter::enable`).
pub(crate) fn counting_enabled() {
    INSTRUMENTED.store(true, Ordering::Relaxed);
}

/// Whether a request is one the pool serves with nothing to track or count: the fast paths of
/// [`prism_rt_allocate`] and [`prism_rt_free`].
#[inline(always)]
fn is_plain_pooled(size: usize, alignment: usize) -> bool {
    size.wrapping_sub(1) < pool::SMALL_LIMIT
        && alignment <= pool::BLOCK_ALIGNMENT
        && alignment.is_power_of_two()
        && !INSTRUMENTED.load(Ordering::Relaxed)
}

/// The function that drops a top-level value in place, its drop glue.
pub type DropFunction = extern "C" fn(*mut u8);

/// The state a top-level value's state byte holds once the allocation check dropped it (D13 of
/// `drop-and-clone-hooks`), after the generated accessor's uninitialized (0), initializing (1)
/// and initialized (2): its accessor then returns null, and the read raises "read after the
/// allocation check dropped it".
pub const TOP_LEVEL_VALUE_DROPPED: u8 = 3;

/// What the allocation check tracks.
struct Tracking {
    allocations: AllocationMap,
    /// The storage of each initialized top-level value that owns memory or reaches a drop hook,
    /// its drop glue and its state byte, in order of initialization.
    top_level_values: Vec<(usize, DropFunction, usize)>,
    quarantine: Quarantine,
}

static TRACKING: Mutex<Tracking> = Mutex::new(Tracking {
    allocations: AllocationMap {
        live: None,
        allocations_made: 0,
        live_bytes: 0,
    },
    top_level_values: Vec::new(),
    quarantine: Quarantine::new(),
});

/// A freed allocation the quarantine holds: its address, size and alignment.
type Freed = (usize, usize, usize);

/// The freed allocations of a checked run that are not given again yet, oldest first: at most
/// [`QUARANTINE_ALLOCATIONS`] of them and [`QUARANTINE_BYTES`] bytes. It is a ring in the
/// tracking state itself, so that holding an allocation back allocates nothing.
struct Quarantine {
    entries: [Freed; QUARANTINE_ALLOCATIONS],
    /// The index of the oldest entry.
    first: usize,
    length: usize,
    bytes: usize,
}

impl Quarantine {
    const fn new() -> Self {
        Quarantine {
            entries: [(0, 0, 0); QUARANTINE_ALLOCATIONS],
            first: 0,
            length: 0,
            bytes: 0,
        }
    }

    /// Adds a freed allocation, which must be at most [`QUARANTINE_BYTES`] long, if there is
    /// room for it; otherwise removes the oldest allocation and gives it, for the caller to
    /// free before it tries again.
    fn push_or_pop(&mut self, freed: Freed) -> Option<Freed> {
        if self.length == QUARANTINE_ALLOCATIONS || self.bytes + freed.1 > QUARANTINE_BYTES {
            return self.pop();
        }
        let last = (self.first + self.length) % QUARANTINE_ALLOCATIONS;
        self.entries[last] = freed;
        self.length += 1;
        self.bytes += freed.1;
        None
    }

    /// Removes the oldest allocation, if any.
    fn pop(&mut self) -> Option<Freed> {
        if self.length == 0 {
            return None;
        }
        let freed = self.entries[self.first];
        self.first = (self.first + 1) % QUARANTINE_ALLOCATIONS;
        self.length -= 1;
        self.bytes -= freed.1;
        Some(freed)
    }
}

/// Whether the `size` bytes at `address`, freed under the check, still hold the fill.
///
/// # Safety
///
/// The memory must be a freed allocation the quarantine still holds.
unsafe fn holds_freed_fill(address: usize, size: usize) -> bool {
    std::slice::from_raw_parts(address as *const u8, size)
        .iter()
        .all(|byte| *byte == FREED_BYTE)
}

/// Gives every allocation of the quarantine back to the allocator, and says whether all of
/// them still held the fill.
fn empty_quarantine() -> bool {
    let mut intact = true;
    while let Some((address, size, alignment)) = with_tracking(|tracking| tracking.quarantine.pop())
    {
        // SAFETY: the quarantine held the allocation, which the program freed.
        unsafe {
            intact &= holds_freed_fill(address, size);
            pool::free(address as *mut u8, size, alignment);
        }
    }
    intact
}

/// Frees an allocation of a checked run, which the map held: fills it and puts it in the
/// quarantine, whose oldest allocations are freed for good to make room, after a check that
/// they still hold the fill.
///
/// # Safety
///
/// The memory must be an allocation of the pool allocator for `size` and `alignment` that the
/// program just freed.
unsafe fn quarantine(pointer: *mut u8, size: usize, alignment: usize) {
    pointer.write_bytes(FREED_BYTE, size);
    if size > QUARANTINE_BYTES {
        return pool::free(pointer, size, alignment);
    }
    // Each step is one critical section, so that frees on several threads never overfill the
    // ring.
    let freed = (pointer as usize, size, alignment);
    while let Some((oldest, oldest_size, oldest_alignment)) =
        with_tracking(|tracking| tracking.quarantine.push_or_pop(freed))
    {
        if !holds_freed_fill(oldest, oldest_size) {
            report_check_failure(FREED_MEMORY_WRITTEN_MESSAGE)
        }
        pool::free(oldest as *mut u8, oldest_size, oldest_alignment);
    }
}

fn with_tracking<T>(f: impl FnOnce(&mut Tracking) -> T) -> T {
    // A poisoned lock only means an earlier panic of the host; the map is still usable.
    let mut tracking = TRACKING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut tracking)
}

/// The totals of the allocation check, maintained while it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AllocationStatistics {
    /// Allocations made since the run started.
    pub allocations_made: u64,
    /// Allocations not freed yet.
    pub live_allocations: usize,
    /// The bytes of the live allocations.
    pub live_bytes: usize,
}

/// A free that matches no live allocation: an address that is not allocated (a double free, a
/// free of static text), or one allocated with another size or alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidFree;

/// The live allocations of a checked run, by address.
#[derive(Debug, Default)]
pub struct AllocationMap {
    /// Address to size and alignment; `None` until the first allocation, so the map can be a
    /// `static`.
    live: Option<HashMap<usize, (usize, usize)>>,
    allocations_made: u64,
    live_bytes: usize,
}

impl AllocationMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records the allocation of `size` bytes aligned to `alignment` at `address`.
    pub fn record_allocation(&mut self, address: usize, size: usize, alignment: usize) {
        self.live
            .get_or_insert_with(HashMap::new)
            .insert(address, (size, alignment));
        self.allocations_made += 1;
        self.live_bytes += size;
    }

    /// Records the free of `size` bytes aligned to `alignment` at `address`, which must be a
    /// live allocation of exactly that size and alignment.
    pub fn record_free(
        &mut self,
        address: usize,
        size: usize,
        alignment: usize,
    ) -> Result<(), InvalidFree> {
        let live = self.live.get_or_insert_with(HashMap::new);
        match live.get(&address) {
            Some(&recorded) if recorded == (size, alignment) => {
                live.remove(&address);
                self.live_bytes -= size;
                Ok(())
            }
            _ => Err(InvalidFree),
        }
    }

    /// The totals of the map.
    pub fn statistics(&self) -> AllocationStatistics {
        AllocationStatistics {
            allocations_made: self.allocations_made,
            live_allocations: self.live.as_ref().map_or(0, HashMap::len),
            live_bytes: self.live_bytes,
        }
    }

    /// The report of the allocations still live, if any: what the check writes when `main`
    /// returns.
    pub fn leak_report(&self) -> Option<String> {
        let statistics = self.statistics();
        (statistics.live_allocations > 0).then(|| {
            format!(
                "allocation check: allocations still live at exit: {} ({} bytes)",
                statistics.live_allocations, statistics.live_bytes
            )
        })
    }

    fn clear(&mut self) {
        *self = AllocationMap {
            live: self.live.take().map(|mut live| {
                live.clear();
                live
            }),
            allocations_made: 0,
            live_bytes: 0,
        };
    }
}

/// The layout of an allocation of `size` bytes aligned to `alignment`, or `None` when no
/// allocation can have it: an alignment that is not a power of two, or a size that, rounded up
/// to the alignment, exceeds `isize::MAX`. Such a request is out of memory.
pub fn allocation_layout(size: usize, alignment: usize) -> Option<Layout> {
    Layout::from_size_align(size, alignment).ok()
}

/// Starts a run with the allocation check and live-object registry on or off, forgetting what an
/// earlier run tracked: the allocations an earlier run freed and the quarantine still holds are
/// given back to the allocator.
pub(crate) fn start_tracking_with(check_allocations: bool, track_objects: bool) {
    with_tracking(|tracking| {
        tracking.allocations.clear();
        tracking.top_level_values.clear();
    });
    crate::object::clear_objects();
    empty_quarantine();
    // Neither flag is ever on without `INSTRUMENTED`, so what takes a plain pooled path knows by
    // that one flag that nothing is recorded ([`allocate_plain`], [`free_plain`]).
    let track = check_allocations || track_objects;
    if track {
        INSTRUMENTED.store(true, Ordering::Relaxed);
        CHECKING.store(check_allocations, Ordering::Relaxed);
        TRACKING_OBJECTS.store(true, Ordering::Relaxed);
    } else {
        CHECKING.store(false, Ordering::Relaxed);
        TRACKING_OBJECTS.store(false, Ordering::Relaxed);
        INSTRUMENTED.store(crate::allocation_counter::is_enabled(), Ordering::Relaxed);
    }
}

/// Starts a run with the allocation check on or off.
#[allow(dead_code)]
pub(crate) fn start_tracking(check_allocations: bool) {
    start_tracking_with(check_allocations, check_allocations);
}

/// A report of something else still live when `main` returns, which the check writes before
/// its leak report: `prism-compose`'s count of undisposed compositions (D13 of
/// `compose-runtime`). It runs on the program's thread.
pub type FinishReport = fn() -> Option<String>;

static FINISH_REPORT: Mutex<Option<FinishReport>> = Mutex::new(None);

/// Installs `report`, which [`crate::finish`] calls under the allocation check after dropping
/// the top-level values and before the leak report. A line it returns is written before the
/// leak line, and either one makes the run fail the check. `None` removes it.
pub fn set_finish_report(report: Option<FinishReport>) {
    *FINISH_REPORT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = report;
}

/// Ends a checked run whose `main` returned: drops the registered top-level values in reverse
/// order of initialization, then gives the finish report's line, the report of the
/// allocations still live and the report of a write to freed memory, if any, one per line.
/// Without the check, gives nothing.
///
/// A drop runs the value's hooks (D13 of `drop-and-clone-hooks`), which may read other top-level
/// values: each value is marked dropped in its state byte before its drop, so that reading it
/// later is a runtime error rather than a read of freed memory, and a value a hook initializes
/// registers and is dropped in turn, the latest first, until none is left.
pub(crate) fn finish_tracking() -> Option<String> {
    if !CHECKING.load(Ordering::Relaxed) {
        return None;
    }
    // The drops free through `prism_rt_free`, which takes the lock: release it before each.
    while let Some((storage, drop, state)) =
        with_tracking(|tracking| tracking.top_level_values.pop())
    {
        // SAFETY: `state` is the state byte the value's accessor registered, which lives as
        // long as the program's value table.
        unsafe { *(state as *mut u8) = TOP_LEVEL_VALUE_DROPPED };
        drop(storage as *mut u8);
    }
    let report = *FINISH_REPORT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut first = report.and_then(|report| report());
    // Every access a run takes ends with its scope: one still held is an internal error the
    // check reports (D8 of `mutable-fields-through-references`).
    let held = crate::access::held_accesses();
    if held > 0 {
        let line = format!(
            "allocation check: internal error: field accesses still held at exit: {}",
            held
        );
        first = Some(match first {
            Some(first) => format!("{}\n{}", first, line),
            None => line,
        });
    }
    let leaks = with_tracking(|tracking| tracking.allocations.leak_report());
    // The objects among them, by type and creation site, what foreign code holds of them and
    // the cycles they form (D9 of `object-headers`): it calls the trace entries of live
    // objects, with no lock held.
    let objects = crate::object::object_report();
    // The run is over: what it freed last is checked for writes and given back.
    let written = (!empty_quarantine()).then(|| FREED_MEMORY_WRITTEN_MESSAGE.to_string());
    let lines: Vec<String> = [first, leaks, objects, written]
        .into_iter()
        .flatten()
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The totals of the current run's allocation check; all zero when it is off.
pub fn allocation_statistics() -> AllocationStatistics {
    with_tracking(|tracking| tracking.allocations.statistics())
}

/// Flushes the program's output, writes `message` to stderr and exits with
/// [`ALLOCATION_CHECK_EXIT_STATUS`].
pub(crate) fn report_check_failure(message: &str) -> ! {
    flush();
    {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(stderr, "{}", message);
        let _ = stderr.flush();
    }
    crate::panic::stop(ALLOCATION_CHECK_EXIT_STATUS)
}

/// Allocates `size` bytes aligned to `alignment`, a power of two, raising "out of memory" when
/// the system cannot. A request of zero bytes allocates nothing and gives a dangling pointer
/// aligned to `alignment`, which [`prism_rt_free`] accepts with the same size.
#[no_mangle]
pub extern "C" fn prism_rt_allocate(size: usize, alignment: usize) -> *mut u8 {
    let block = allocate_plain(size, alignment);
    if !block.is_null() {
        return block;
    }
    allocate(size, alignment)
}

/// The fast path of [`prism_rt_allocate`] alone: a block of the program thread's pool
/// ([`pool::adopt_program_thread`]) for a request the pool serves with nothing to track or
/// count, or null, with nothing done, for any other request, on any other thread, or when
/// the thread's list is empty. So a block it gives was allocated with the allocation check
/// off. It makes no call, not even the thread-local access of the pool's own fast path, so
/// an entry point built on it is a leaf function on this path; every other thread allocates
/// through the entry's out-of-line path, which reaches its own cache.
#[inline(always)]
pub(crate) fn allocate_plain(size: usize, alignment: usize) -> *mut u8 {
    if is_plain_pooled(size, alignment) {
        pool::pop_program_block(size)
    } else {
        std::ptr::null_mut()
    }
}

/// The fast path of [`prism_rt_free`] alone: whether the block went back to the program
/// thread's pool with nothing to track or count. False, with nothing done, for any other
/// request, on any other thread, or when the thread's list is full: the caller then frees
/// through [`prism_rt_free`]. Like [`allocate_plain`], it makes no call.
///
/// # Safety
///
/// As [`prism_rt_free`].
#[inline(always)]
pub(crate) unsafe fn free_plain(pointer: *mut u8, size: usize, alignment: usize) -> bool {
    is_plain_pooled(size, alignment) && pool::push_program_block(pointer, size)
}

/// [`prism_rt_allocate`] without its fast path: every request the program thread's list does not
/// serve at once, and every request of another thread. It has the C convention of the entry
/// point, which jumps to it and so keeps no frame on its fast path.
#[cold]
#[inline(never)]
extern "C" fn allocate(size: usize, alignment: usize) -> *mut u8 {
    if allocation_layout(size, alignment).is_none() {
        panic_without_location(PanicKind::OutOfMemory, "")
    }
    if size == 0 {
        return std::ptr::without_provenance_mut(alignment);
    }
    // SAFETY: the layout is valid and has a non-zero size.
    let pointer = unsafe { pool::allocate(size, alignment) };
    if pointer.is_null() {
        panic_without_location(PanicKind::OutOfMemory, "")
    }
    count_allocation();
    if CHECKING.load(Ordering::Relaxed) {
        // SAFETY: the allocation is `size` bytes long.
        unsafe { pointer.write_bytes(FRESH_BYTE, size) };
        with_tracking(|tracking| {
            tracking
                .allocations
                .record_allocation(pointer as usize, size, alignment)
        });
    }
    pointer
}

/// Reallocates the `old_size` bytes aligned to `alignment` at `pointer`, which
/// [`prism_rt_allocate`] or this function gave, to `new_size` bytes, keeping the first
/// `old_size` bytes, and returns the new address, which may be the old one (D14 of
/// `collections`). Under the allocation check, the memory always moves, so that a pointer into
/// the old memory finds the fill of freed memory; the map entry moves to the new address, and a
/// pointer the map does not hold with that size ends the program with
/// [`ALLOCATION_CHECK_EXIT_STATUS`] as an invalid free. A failure is "out of memory". Both sizes
/// must be positive.
///
/// # Safety
///
/// Outside the allocation check, `pointer` must be a live allocation of `old_size` bytes aligned
/// to `alignment`.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_reallocate(
    pointer: *mut u8,
    old_size: usize,
    new_size: usize,
    alignment: usize,
) -> *mut u8 {
    if allocation_layout(old_size, alignment).is_none()
        || allocation_layout(new_size, alignment).is_none()
    {
        panic_without_location(PanicKind::OutOfMemory, "")
    }
    // A reallocation counts as an allocation and a free.
    count_allocation();
    count_free();
    if !CHECKING.load(Ordering::Relaxed) {
        let moved = pool::reallocate(pointer, old_size, new_size, alignment);
        if moved.is_null() {
            panic_without_location(PanicKind::OutOfMemory, "")
        }
        return moved;
    }
    let verdict = with_tracking(|tracking| {
        tracking
            .allocations
            .record_free(pointer as usize, old_size, alignment)
    });
    if verdict.is_err() {
        report_check_failure(INVALID_FREE_MESSAGE)
    }
    let moved = pool::allocate(new_size, alignment);
    if moved.is_null() {
        panic_without_location(PanicKind::OutOfMemory, "")
    }
    let kept = old_size.min(new_size);
    std::ptr::copy_nonoverlapping(pointer, moved, kept);
    moved.add(kept).write_bytes(FRESH_BYTE, new_size - kept);
    with_tracking(|tracking| {
        tracking
            .allocations
            .record_allocation(moved as usize, new_size, alignment)
    });
    quarantine(pointer, old_size, alignment);
    moved
}

/// Frees the `size` bytes aligned to `alignment` at `pointer`, which [`prism_rt_allocate`] gave
/// for that size and alignment, on any thread. Under the allocation check, a free that matches
/// no live allocation ends the program with [`ALLOCATION_CHECK_EXIT_STATUS`] instead, and the
/// memory is filled with [`FREED_BYTE`] and waits in the quarantine.
///
/// # Safety
///
/// Outside the allocation check, `pointer` must be a live allocation of `size` bytes aligned to
/// `alignment`.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_free(pointer: *mut u8, size: usize, alignment: usize) {
    if free_plain(pointer, size, alignment) {
        return;
    }
    free(pointer, size, alignment)
}

/// [`prism_rt_free`] without its fast path, reached by a jump like the allocation's.
#[cold]
#[inline(never)]
unsafe extern "C" fn free(pointer: *mut u8, size: usize, alignment: usize) {
    // A zero-sized allocation is a dangling pointer that was never allocated or tracked.
    if size == 0 {
        return;
    }
    if CHECKING.load(Ordering::Relaxed) {
        let verdict = with_tracking(|tracking| {
            tracking
                .allocations
                .record_free(pointer as usize, size, alignment)
        });
        if verdict.is_err() {
            report_check_failure(INVALID_FREE_MESSAGE)
        }
        count_free();
        return quarantine(pointer, size, alignment);
    }
    if allocation_layout(size, alignment).is_none() {
        report_check_failure(INVALID_FREE_MESSAGE)
    }
    count_free();
    pool::free(pointer, size, alignment);
}

/// Records that the top-level value whose storage is at `storage` was initialized and owns
/// memory, which `drop` frees. Called once per value by its accessor, after its initializer
/// returns. Under the allocation check, [`crate::finish`] runs the drops in reverse order of
/// registration before reporting what is still live; otherwise nothing is recorded, since
/// top-level values are never dropped.
#[no_mangle]
pub extern "C" fn prism_rt_register_top_level_value(
    storage: *mut u8,
    drop: DropFunction,
    state: *mut u8,
) {
    if CHECKING.load(Ordering::Relaxed) {
        with_tracking(|tracking| {
            tracking
                .top_level_values
                .push((storage as usize, drop, state as usize))
        });
    }
}

/// Serializes the tests of this process that start runs or read the allocation check, which is
/// process-wide, and the tests that run code allocating or freeing through
/// [`prism_rt_allocate`] and [`prism_rt_free`], which a concurrent check would count as its own
/// leaks or invalid frees.
#[doc(hidden)]
pub fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panic::panic_message;

    #[test]
    fn an_allocation_and_its_free_leave_nothing_live() {
        let mut map = AllocationMap::new();
        map.record_allocation(0x1000, 5, 1);
        map.record_allocation(0x2000, 16, 8);
        assert_eq!(
            map.statistics(),
            AllocationStatistics {
                allocations_made: 2,
                live_allocations: 2,
                live_bytes: 21
            }
        );
        assert_eq!(map.record_free(0x1000, 5, 1), Ok(()));
        assert_eq!(map.record_free(0x2000, 16, 8), Ok(()));
        assert_eq!(map.statistics().live_allocations, 0);
        assert_eq!(map.statistics().allocations_made, 2);
        assert_eq!(map.leak_report(), None);
    }

    #[test]
    fn invalid_frees_are_reported() {
        let mut map = AllocationMap::new();
        map.record_allocation(0x1000, 5, 1);
        // Another size, another alignment, an address never allocated.
        assert_eq!(map.record_free(0x1000, 6, 1), Err(InvalidFree));
        assert_eq!(map.record_free(0x1000, 5, 8), Err(InvalidFree));
        assert_eq!(map.record_free(0x3000, 5, 1), Err(InvalidFree));
        // The same allocation twice.
        assert_eq!(map.record_free(0x1000, 5, 1), Ok(()));
        assert_eq!(map.record_free(0x1000, 5, 1), Err(InvalidFree));
    }

    #[test]
    fn a_leak_is_reported() {
        // The scenario "A leak is reported" of the `execution` spec.
        let mut map = AllocationMap::new();
        map.record_allocation(0x1000, 5, 1);
        assert_eq!(
            map.leak_report().as_deref(),
            Some("allocation check: allocations still live at exit: 1 (5 bytes)")
        );
    }

    #[test]
    fn out_of_memory() {
        assert_eq!(panic_message(PanicKind::OutOfMemory, ""), "out of memory");
        assert!(allocation_layout(usize::MAX, 1).is_none());
        assert!(allocation_layout(isize::MAX as usize, 8).is_none());
        assert!(allocation_layout(16, 3).is_none());
        assert!(allocation_layout(16, 8).is_some());
    }

    extern "C" fn free_five_bytes(storage: *mut u8) {
        // SAFETY: the storage holds the address of a 5-byte allocation.
        unsafe { prism_rt_free(*(storage as *mut *mut u8), 5, 1) };
    }

    #[test]
    fn checked_runs_track_allocations_and_release_top_level_values() {
        let _lock = test_lock();
        start_tracking(true);
        let pointer = prism_rt_allocate(5, 1);
        assert_eq!(allocation_statistics().live_allocations, 1);
        // A top-level value owning the only allocation is released before the check.
        let mut storage = pointer;
        let mut state = 2u8;
        prism_rt_register_top_level_value(
            std::ptr::addr_of_mut!(storage).cast(),
            free_five_bytes,
            std::ptr::addr_of_mut!(state),
        );
        assert_eq!(finish_tracking(), None);
        assert_eq!(state, TOP_LEVEL_VALUE_DROPPED);
        assert_eq!(
            allocation_statistics(),
            AllocationStatistics {
                allocations_made: 1,
                live_allocations: 0,
                live_bytes: 0
            }
        );

        start_tracking(true);
        let leaked = prism_rt_allocate(5, 1);
        assert_eq!(
            finish_tracking().as_deref(),
            Some("allocation check: allocations still live at exit: 1 (5 bytes)")
        );
        // SAFETY: allocated above with this size and alignment.
        unsafe { prism_rt_free(leaked, 5, 1) };
        start_tracking(false);
    }

    fn a_live_thing() -> Option<String> {
        Some("allocation check: things still live at exit: 1".to_string())
    }

    /// The finish report's line comes before the leak line, and fails the check alone.
    #[test]
    fn the_finish_report_comes_before_the_leak_report() {
        let _lock = test_lock();
        set_finish_report(Some(a_live_thing));
        start_tracking(true);
        assert_eq!(
            finish_tracking().as_deref(),
            Some("allocation check: things still live at exit: 1")
        );
        start_tracking(true);
        let leaked = prism_rt_allocate(5, 1);
        assert_eq!(
            finish_tracking().as_deref(),
            Some(
                "allocation check: things still live at exit: 1\n\
                 allocation check: allocations still live at exit: 1 (5 bytes)"
            )
        );
        // SAFETY: allocated above with this size and alignment.
        unsafe { prism_rt_free(leaked, 5, 1) };
        // Without the check, the report is not called.
        start_tracking(false);
        assert_eq!(finish_tracking(), None);
        set_finish_report(None);
        start_tracking(true);
        assert_eq!(finish_tracking(), None);
        start_tracking(false);
    }

    #[test]
    fn a_reallocation_moves_the_tracked_allocation() {
        let _lock = test_lock();
        start_tracking(true);
        let pointer = prism_rt_allocate(16, 8);
        // SAFETY: allocated above, 16 bytes aligned to 8.
        unsafe {
            pointer.cast::<u64>().write(7);
            let grown = prism_rt_reallocate(pointer, 16, 64, 8);
            assert_eq!(grown.cast::<u64>().read(), 7);
            assert_eq!(
                allocation_statistics(),
                AllocationStatistics {
                    allocations_made: 2,
                    live_allocations: 1,
                    live_bytes: 64
                }
            );
            prism_rt_free(grown, 64, 8);
        }
        assert_eq!(finish_tracking(), None);
        start_tracking(false);
    }

    fn all(pointer: *mut u8, size: usize, byte: u8) -> bool {
        // SAFETY: the tests give memory that is `size` bytes long and still mapped.
        unsafe { std::slice::from_raw_parts(pointer, size) }
            .iter()
            .all(|found| *found == byte)
    }

    /// execution: "Fresh and freed memory read as their fills".
    #[test]
    fn fresh_and_freed_memory_read_as_their_fills() {
        let _lock = test_lock();
        start_tracking(true);
        // A pooled size and one the system allocator serves.
        for size in [40usize, 4000] {
            let pointer = prism_rt_allocate(size, 8);
            assert!(all(pointer, size, FRESH_BYTE));
            // SAFETY: allocated above with this size and alignment; the quarantine keeps the
            // freed memory mapped.
            unsafe {
                pointer.write_bytes(1, size);
                prism_rt_free(pointer, size, 8);
            }
            assert!(all(pointer, size, FREED_BYTE));
        }
        assert_eq!(finish_tracking(), None);
        // Without the check nothing is filled: the block comes back with what it held, but
        // for the first word, which linked it in its free list.
        start_tracking(false);
        let pointer = prism_rt_allocate(40, 8);
        // SAFETY: allocated above with this size and alignment.
        unsafe {
            pointer.write_bytes(1, 40);
            prism_rt_free(pointer, 40, 8);
        }
        let again = prism_rt_allocate(40, 8);
        assert_eq!(again, pointer);
        // SAFETY: the block is 40 bytes long, and freed with its size and alignment.
        unsafe {
            assert!(all(again.add(8), 32, 1));
            prism_rt_free(again, 40, 8);
        }
    }

    /// execution: "A reallocation under the check moves".
    #[test]
    fn a_reallocation_under_the_check_moves() {
        let _lock = test_lock();
        start_tracking(true);
        let pointer = prism_rt_allocate(17, 8);
        // SAFETY: allocated above, 17 bytes aligned to 8; 17 and 24 bytes have one class.
        unsafe {
            pointer.write_bytes(1, 17);
            let moved = prism_rt_reallocate(pointer, 17, 24, 8);
            assert_ne!(moved, pointer);
            assert!(all(moved, 17, 1));
            assert!(all(moved.add(17), 7, FRESH_BYTE));
            assert!(all(pointer, 17, FREED_BYTE));
            prism_rt_free(moved, 24, 8);
        }
        assert_eq!(finish_tracking(), None);
        // Without the check, the same reallocation keeps the address.
        start_tracking(false);
        let pointer = prism_rt_allocate(17, 8);
        // SAFETY: allocated above, 17 bytes aligned to 8.
        unsafe {
            let same = prism_rt_reallocate(pointer, 17, 24, 8);
            assert_eq!(same, pointer);
            prism_rt_free(same, 24, 8);
        }
    }

    /// execution: "A freed block is not given again at once".
    #[test]
    fn a_freed_block_is_not_given_again_at_once() {
        let _lock = test_lock();
        for (checked, same) in [(true, false), (false, true)] {
            start_tracking(checked);
            let first = prism_rt_allocate(32, 8);
            // SAFETY: allocated above with this size and alignment.
            unsafe { prism_rt_free(first, 32, 8) };
            let second = prism_rt_allocate(32, 8);
            assert_eq!(second == first, same, "checked: {}", checked);
            // SAFETY: allocated above with this size and alignment.
            unsafe { prism_rt_free(second, 32, 8) };
            assert_eq!(finish_tracking(), None);
        }
        start_tracking(false);
    }

    /// execution: "The quarantine is bounded".
    #[test]
    fn the_quarantine_is_bounded() {
        let _lock = test_lock();
        start_tracking(true);
        // The pool's chunk count is the process's: the tests of this binary that allocate
        // without the lock (the pool's own, the strings') take chunks at the same time, which
        // can only add to what a round sees. The bound holds for the quietest of a few rounds;
        // without it one round alone would take 320 KiB.
        const ROUNDS: u64 = 4;
        let obtained = (0..ROUNDS)
            .map(|_| {
                let chunks = pool::chunk_bytes();
                for _ in 0..5000 {
                    let pointer = prism_rt_allocate(64, 8);
                    // SAFETY: allocated above with this size and alignment.
                    unsafe { prism_rt_free(pointer, 64, 8) };
                }
                pool::chunk_bytes() - chunks
            })
            .min()
            .unwrap();
        assert!(obtained <= 128 * 1024, "{} bytes of chunks", obtained);
        assert_eq!(allocation_statistics().allocations_made, 5000 * ROUNDS);
        assert_eq!(allocation_statistics().live_allocations, 0);
        assert_eq!(finish_tracking(), None);
        // An allocation larger than the quarantine is freed at once, and one that fills it
        // pushes the older ones out.
        start_tracking(true);
        for size in [QUARANTINE_BYTES + 1, QUARANTINE_BYTES, QUARANTINE_BYTES / 2] {
            let pointer = prism_rt_allocate(size, 8);
            // SAFETY: allocated above with this size and alignment.
            unsafe { prism_rt_free(pointer, size, 8) };
        }
        with_tracking(|tracking| {
            assert_eq!(tracking.quarantine.length, 1);
            assert_eq!(tracking.quarantine.bytes, QUARANTINE_BYTES / 2);
        });
        assert_eq!(finish_tracking(), None);
        with_tracking(|tracking| assert_eq!(tracking.quarantine.length, 0));
        start_tracking(false);
    }

    /// A write to freed memory is the last line of the report (execution: "A write to freed
    /// memory is reported when main returns"), and a run that starts forgets the quarantine of
    /// the one before.
    #[test]
    fn a_write_to_freed_memory_is_the_last_report_line() {
        let _lock = test_lock();
        start_tracking(true);
        let leaked = prism_rt_allocate(5, 1);
        let pointer = prism_rt_allocate(32, 8);
        // SAFETY: allocated above; the quarantine keeps the freed memory mapped.
        unsafe {
            prism_rt_free(pointer, 32, 8);
            pointer.add(31).write(0);
        }
        assert_eq!(
            finish_tracking().as_deref(),
            Some(
                "allocation check: allocations still live at exit: 1 (5 bytes)\n\
                 allocation check: freed memory was written"
            )
        );
        // SAFETY: allocated above with this size and alignment.
        unsafe { prism_rt_free(leaked, 5, 1) };
        // A stopped run leaves its quarantine, written or not: the next run starts without it.
        start_tracking(true);
        let pointer = prism_rt_allocate(32, 8);
        // SAFETY: as above.
        unsafe {
            prism_rt_free(pointer, 32, 8);
            pointer.add(31).write(0);
        }
        start_tracking(true);
        assert_eq!(finish_tracking(), None);
        start_tracking(false);
    }

    #[test]
    fn the_quarantine_is_a_ring() {
        let mut quarantine = Quarantine::new();
        assert_eq!(quarantine.pop(), None);
        for round in 0..3 {
            for index in 0..QUARANTINE_ALLOCATIONS {
                assert_eq!(quarantine.push_or_pop((round * 10_000 + index, 8, 8)), None);
            }
            // Full: one more makes the oldest leave, whatever its size, and then fits.
            assert_eq!(
                quarantine.push_or_pop((1, 8, 8)),
                Some((round * 10_000, 8, 8))
            );
            assert_eq!(quarantine.push_or_pop((1, 8, 8)), None);
            for index in 1..QUARANTINE_ALLOCATIONS {
                assert_eq!(quarantine.pop(), Some((round * 10_000 + index, 8, 8)));
            }
            assert_eq!(quarantine.pop(), Some((1, 8, 8)));
            assert_eq!((quarantine.length, quarantine.bytes), (0, 0));
        }
        // The byte budget makes the oldest leave too.
        assert_eq!(quarantine.push_or_pop((1, QUARANTINE_BYTES - 8, 8)), None);
        assert_eq!(quarantine.push_or_pop((2, 8, 8)), None);
        assert_eq!(
            quarantine.push_or_pop((3, 1, 1)),
            Some((1, QUARANTINE_BYTES - 8, 8))
        );
        assert_eq!(quarantine.push_or_pop((3, 1, 1)), None);
        assert_eq!((quarantine.length, quarantine.bytes), (2, 9));
    }

    /// Frees on several threads under the check fill the quarantine together and never
    /// overfill it: everything is freed once, and nothing is reported.
    #[test]
    fn threads_share_the_quarantine() {
        let _lock = test_lock();
        start_tracking(true);
        let threads: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    for round in 0..5000usize {
                        let size = 16 + round % 200;
                        let pointer = prism_rt_allocate(size, 8);
                        // SAFETY: allocated above with this size and alignment.
                        unsafe {
                            pointer.write_bytes(3, size);
                            prism_rt_free(pointer, size, 8);
                        }
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        with_tracking(|tracking| {
            assert_eq!(tracking.quarantine.length, QUARANTINE_ALLOCATIONS);
            assert!(tracking.quarantine.bytes <= QUARANTINE_BYTES);
        });
        assert_eq!(allocation_statistics().allocations_made, 20_000);
        assert_eq!(finish_tracking(), None);
        start_tracking(false);
    }

    #[test]
    fn unchecked_runs_track_nothing() {
        let _lock = test_lock();
        start_tracking(false);
        let pointer = prism_rt_allocate(32, 8);
        assert!(!pointer.is_null());
        assert_eq!(pointer as usize % 8, 0);
        assert_eq!(allocation_statistics(), AllocationStatistics::default());
        assert_eq!(finish_tracking(), None);
        // SAFETY: allocated above with this size and alignment.
        unsafe { prism_rt_free(pointer, 32, 8) };
        let empty = prism_rt_allocate(0, 8);
        assert_eq!(empty as usize, 8);
        // SAFETY: a zero-sized allocation is freed with its size.
        unsafe { prism_rt_free(empty, 0, 8) };
    }
}
