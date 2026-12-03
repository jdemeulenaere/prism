//! Objects: allocation, counting and destruction (D5 to D7 of `object-headers`).
//!
//! An object is its contents preceded by a 16-byte header, a count word and the address of a
//! type descriptor of the contents' type; a reference is the address of the contents. The
//! layout is `prism-object`'s, which this module alone gives life to: it allocates objects
//! ([`prism_rt_object_allocate`]), takes and gives up references ([`prism_rt_object_retain`],
//! [`prism_rt_object_release`], [`prism_rt_object_release_at`]) and destroys an object when its
//! last reference goes away. Generated code calls these entry points, and adds to a count word
//! in place where it clones a share; nothing else reads or writes a header.
//!
//! # Destruction
//!
//! An object whose count reaches zero is destroyed through the descriptor in its header: the
//! descriptor's drop entry runs on the contents, when it has one, and the allocation is freed
//! with the size and alignment the descriptor gives. So the code that releases the last
//! reference needs to know nothing of the object's type, and an object made before a reload is
//! destroyed by the glue of the layout it was made with (D10).
//!
//! Destruction never nests (D7). While an object is being destroyed on a thread, an object
//! whose count reaches zero there (dropped by the first one's drop entry, or by a hook it
//! calls) is appended to the thread's queue instead, and destroyed when the first one is done,
//! in the order in which they were queued, all of them before the release that started the
//! first destruction returns. The queue is threaded through the count words of the queued
//! objects, which are dead: queueing allocates nothing and cannot fail. So at most one drop
//! entry of an object runs at a time per thread, and releasing a chain of objects of any length
//! uses a constant amount of stack.
//!
//! While an object's drop entry runs its count word is "one reference, being destroyed"
//! ([`DESTROYING_COUNT_WORD`]), so that a reference taken and given up meanwhile does not
//! destroy it a second time. A static object ([`STATIC_BIT`]) is never destroyed.
//!
//! An object whose descriptor has no drop entry runs no code when it dies: it holds nothing
//! and has no hook, so nothing can observe when it goes. It is freed at once, by the release
//! that gave up its last reference, whatever else is being destroyed: it never waits in the
//! queue, and its release never touches the thread's destruction state. That is the whole cost
//! of a small value boxed in an object: a block popped and pushed back.
//!
//! Every entry point must be called on the thread that allocated the object: count words are
//! plain, not atomic.
//!
//! # The allocation check
//!
//! Under `--check-allocations` each object is recorded when it is made (its descriptor, where
//! it was created, how many were made before it, the thread that made it) and forgotten when
//! it is destroyed. When `main` returns, [`object_report`] gives the lines the check appends to
//! its line of live allocations (D9): the objects still live by type and creation site, the
//! references foreign code holds of them, and the reference cycles among them, found by calling
//! each live object's trace entry. Outside the check nothing is recorded: one flag is loaded
//! per object made and per object destroyed.
//!
//! # Foreign code
//!
//! Code that is not compiled Prism takes the entry points from the runtime table
//! ([`prism_rt_runtime_table`], D12): `allocate`, `retain`, `release`, and `hold` and `unhold`,
//! a retain and a release of a reference that outlives a call, named by a label. It defines the
//! descriptors of its own types with `prism-object` alone; the runtime reads a descriptor's
//! fields and calls its entries, and never asks where it lives. Under the allocation check
//! the table's counting entries end the program when another thread than the object's own
//! calls them, and a held reference is recorded with its label for the report.

use crate::allocation::{prism_rt_allocate, prism_rt_free};
use prism_object::{
    array_contents_size, string_contents_size, ArrayContents, StringContents, VARIABLE_KIND_ARRAY,
    VARIABLE_KIND_STRING, VARIABLE_SIZE_FLAG,
};
use prism_object::{
    reference_count, trace_field_table, Location, ObjectHeader, RuntimeTable, TraceField,
    TraceFieldTable, TypeDescriptor, BOX_FLAG, DESTROYING_BIT, DESTROYING_COUNT_WORD, FRAME_BIT,
    HEADER_SIZE, NEW_COUNT_WORD, NEW_PART_COUNT_WORD, OBJECT_ALIGNMENT, OBJECT_LAYOUT_VERSION,
    ONE_REFERENCE, PART_BIT, PART_FLAG, RUNTIME_TABLE_VERSION, STATIC_BIT,
    TRACE_FIELD_NULLABLE_REF, TRACE_FIELD_THIS_CAPTURE, TRACE_SLOT_FUNCTION_OUTSIDE,
    TRACE_SLOT_GLUE, TRACE_SLOT_KIND_MASK, TRACE_SLOT_POINTER, TRACE_SLOT_WORD, WEAK_BIT,
};
use std::cell::{Cell, UnsafeCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::ThreadId;

/// A fast non-cryptographic hasher for object addresses (`usize`, 16-byte aligned).
/// Keeps live-object registration and D1 cycle-analysis lookups free of SipHash overhead without
/// adding a crate dependency.
#[derive(Default)]
pub(crate) struct PointerHasher(u64);

impl Hasher for PointerHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = (h ^ u64::from(b)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
        self.0 = h;
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        // Object references are 16-byte aligned; shifting off the low 4 zero bits before
        // Fibonacci mixing distributes adjacent pool blocks evenly across hash buckets.
        let mixed = ((value as u64) >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = mixed ^ (mixed >> 32);
    }
}

pub(crate) type PointerMap<V> = HashMap<usize, V, BuildHasherDefault<PointerHasher>>;
pub(crate) type PointerSet = HashSet<usize, BuildHasherDefault<PointerHasher>>;

/// The destruction state of a thread: whether an object is being destroyed on it, and the
/// objects waiting to be, first in, first out, linked through their count words.
struct Destruction {
    active: Cell<bool>,
    /// The first queued object's reference, or null.
    first: Cell<*mut u8>,
    /// The last queued object's reference, or null.
    last: Cell<*mut u8>,
}

thread_local! {
    static DESTRUCTION: Destruction = const {
        Destruction {
            active: Cell::new(false),
            first: Cell::new(std::ptr::null_mut()),
            last: Cell::new(std::ptr::null_mut()),
        }
    };
    /// While `Graph::of_live` or `DetailedEdges::for_unreachable` traces an object, holds its
    /// reference address (0 outside cycle analysis). Used by `prism_rt_word_trace` and
    /// `prism_rt_trace_function_outside` via [`visit_part_owner_if_same`] so that a part closure
    /// held by an outside object (`holder != owner`) does not double-count `owner` in D1's inside
    /// reference counts, while `holder == owner` (through `Any?` or a struct field) visits
    /// `owner` once tagged with the part closure.
    static CURRENT_TRACED_OBJECT: Cell<usize> = const { Cell::new(0) };
    /// While [`visit_part_owner_if_same`] is invoking `visit(context, owner)` for `holder == owner`,
    /// holds the part closure's address (0 otherwise) so `DetailedEdges` tags that exact edge with
    /// the bypassed part closure without ambiguity.
    static CURRENT_PART_VIA: Cell<usize> = const { Cell::new(0) };
    /// Re-entrancy guard for [`report_new_cycles`]: true while a D1 cycle-analysis pass is
    /// executing on this thread.
    static ANALYZING: Cell<bool> = const { Cell::new(false) };
}

/// Restores [`ANALYZING`] to `false` when leaving [`report_new_cycles`].
struct AnalyzingGuard;

impl AnalyzingGuard {
    fn enter() -> Self {
        ANALYZING.with(|cell| cell.set(true));
        AnalyzingGuard
    }
}

impl Drop for AnalyzingGuard {
    fn drop(&mut self) {
        ANALYZING.with(|cell| cell.set(false));
    }
}

/// Visits a part closure's `owner` from `prism_rt_word_trace` or
/// `prism_rt_trace_function_outside` when appropriate:
/// - Outside cycle analysis (`CURRENT_TRACED_OBJECT == 0`), always visits `owner`.
/// - Inside cycle analysis when tracing `owner` itself (`CURRENT_TRACED_OBJECT == owner`),
///   sets [`CURRENT_PART_VIA`] to `part_closure` for that single visit so `DetailedEdges` records
///   the bypassed part closure on the resulting edge.
/// - Inside cycle analysis when tracing an outside object (`CURRENT_TRACED_OBJECT != owner`),
///   does nothing: `Graph::of_live` and `DetailedEdges` add the `owner` edge once when processing
///   `part_closure` itself.
#[inline]
pub(crate) unsafe fn visit_part_owner_if_same(
    part_closure: usize,
    owner: *mut u8,
    visit: prism_object::VisitFunction,
    context: *mut u8,
) {
    let current = CURRENT_TRACED_OBJECT.with(Cell::get);
    if current == 0 {
        visit(context, owner);
    } else if current == owner as usize {
        CURRENT_PART_VIA.with(|cell| cell.set(part_closure));
        visit(context, owner);
        CURRENT_PART_VIA.with(|cell| cell.set(0));
    }
}

/// Restores [`CURRENT_TRACED_OBJECT`] and [`CURRENT_PART_VIA`] to 0 when leaving a trace call.
struct TraceGuard;

impl TraceGuard {
    fn enter(reference: usize) -> Self {
        CURRENT_TRACED_OBJECT.with(|cell| cell.set(reference));
        CURRENT_PART_VIA.with(|cell| cell.set(0));
        TraceGuard
    }
}

impl Drop for TraceGuard {
    fn drop(&mut self) {
        CURRENT_TRACED_OBJECT.with(|cell| cell.set(0));
        CURRENT_PART_VIA.with(|cell| cell.set(0));
    }
}

/// Forgets the calling thread's destruction state: a new run starts with no object being
/// destroyed and none queued, whatever a runtime error left behind in an earlier one.
pub(crate) fn clear_destruction() {
    crate::weak::clear_weak_table();
    DESTRUCTION.with(|destruction| {
        destruction.active.set(false);
        destruction.first.set(std::ptr::null_mut());
        destruction.last.set(std::ptr::null_mut());
    })
}

/// Allocates an object of `descriptor`, counted once, and gives its reference: the address of
/// its contents, a non-zero multiple of 16, which the caller initializes. The header is written
/// here and nowhere else. `site` is where the program creates the object, a caller location
/// record or null: under the allocation check the object is recorded with it, for the report
/// of the objects still live when `main` returns.
///
/// # Safety
///
/// `descriptor` must point at a type descriptor that stays valid for as long as the object
/// lives, and `site` at a location record that stays valid for the run, or be null.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_object_allocate(
    descriptor: *const TypeDescriptor,
    site: *const Location,
) -> *mut u8 {
    allocate(descriptor, site)
}

/// [`prism_rt_object_allocate`] with the contents filled with zero bytes: the object of a
/// class too large for its constructor to clear in place, whose properties read as zero,
/// `false` or `null` until they are initialized (D12 and D13 of `classes`).
///
/// # Safety
///
/// As [`prism_rt_object_allocate`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_object_allocate_zeroed(
    descriptor: *const TypeDescriptor,
    site: *const Location,
) -> *mut u8 {
    let reference = allocate(descriptor, site);
    std::ptr::write_bytes(reference, 0, (*descriptor).size);
    reference
}

/// [`prism_rt_object_allocate`], in its caller's own code: what an entry point that allocates
/// with a descriptor it knows (a box, `crate::word`) is built from, so that the descriptor's
/// size is a constant there.
///
/// # Safety
///
/// As [`prism_rt_object_allocate`].
#[inline(always)]
pub(crate) unsafe fn allocate(descriptor: *const TypeDescriptor, site: *const Location) -> *mut u8 {
    let reference = allocate_quickly(descriptor);
    if !reference.is_null() {
        return reference;
    }
    allocate_slowly(descriptor, site)
}

/// Allocates a part closure object of `descriptor`, counted once with [`PART_BIT`] set
/// ([`NEW_PART_COUNT_WORD`]), and gives its reference (D11 of `shared-function-values`).
///
/// # Safety
///
/// As [`prism_rt_object_allocate`].
#[inline(always)]
pub(crate) unsafe fn allocate_part(
    descriptor: *const TypeDescriptor,
    site: *const Location,
) -> *mut u8 {
    let reference = allocate(descriptor, site);
    (*ObjectHeader::of(reference)).count = NEW_PART_COUNT_WORD;
    reference
}

/// The fast path of [`allocate`] alone: an object of `descriptor` in a block of the program
/// thread's pool, which nothing records, with its header written; or null, with nothing done,
/// when that path is not open (the allocation check is on, the thread is not the program
/// thread, its list is empty, the object is large). It makes no call, so an entry point that
/// leaves every other case to a function it jumps to keeps no frame on this path.
///
/// # Safety
///
/// As [`prism_rt_object_allocate`].
#[inline(always)]
pub(crate) unsafe fn allocate_quickly(descriptor: *const TypeDescriptor) -> *mut u8 {
    let record = &*descriptor;
    if is_small(record) {
        let allocation =
            crate::allocation::allocate_plain(HEADER_SIZE + record.size, OBJECT_ALIGNMENT);
        if !allocation.is_null() {
            return write_header(allocation.add(HEADER_SIZE), descriptor);
        }
    }
    std::ptr::null_mut()
}

/// Whether an object of `record` is one the pool can serve: aligned to 16, so that its header
/// is the first 16 bytes of its allocation, and small. The sizes are compared before they are
/// added, so that no size a descriptor gives can wrap.
#[inline(always)]
fn is_small(record: &TypeDescriptor) -> bool {
    record.alignment as usize <= OBJECT_ALIGNMENT
        && record.size <= crate::pool::SMALL_LIMIT - HEADER_SIZE
}

/// [`prism_rt_object_allocate`] without its fast path: the allocation goes through
/// [`prism_rt_allocate`], and under the allocation check the object is recorded. Out of line,
/// and with the C convention of the entry points, which jump to it: they keep no frame and no
/// register for it on the path every run takes.
///
/// # Safety
///
/// As [`prism_rt_object_allocate`].
#[cold]
#[inline(never)]
pub(crate) unsafe extern "C" fn allocate_slowly(
    descriptor: *const TypeDescriptor,
    site: *const Location,
) -> *mut u8 {
    let record = &*descriptor;
    let alignment = record.object_alignment();
    // A size that cannot be added to is one no allocation can have: "out of memory".
    let size = alignment.saturating_add(record.size);
    let tracked = tracking_objects();
    let allocation =
        if tracked && !checking() && !crate::allocation_counter::is_enabled() && is_small(record) {
            let block = crate::pool::pop_program_block(HEADER_SIZE + record.size);
            if !block.is_null() {
                block
            } else {
                prism_rt_allocate(size, alignment)
            }
        } else {
            prism_rt_allocate(size, alignment)
        };
    let reference = write_header(allocation.add(alignment), descriptor);
    if tracked {
        record_object(reference, descriptor, site);
    }
    // Boxes are counted per descriptor while allocations are instrumented (D16 of
    // `uniform-words`). This path is also the one of an empty list of the pool, so the flag is
    // read here: nothing is counted when no option asked for it.
    if record.flags & BOX_FLAG != 0 && crate::allocation::is_instrumented() {
        crate::word::count_box(descriptor);
    }
    reference
}

/// Writes the header of a new object of `descriptor` before its contents at `reference`: one
/// reference and no flag. The one place a header is written.
#[inline(always)]
unsafe fn write_header(reference: *mut u8, descriptor: *const TypeDescriptor) -> *mut u8 {
    let header = ObjectHeader::of(reference);
    (*header).count = NEW_COUNT_WORD;
    (*header).descriptor = descriptor;
    reference
}

/// The message when a closure object in a frame reaches [`prism_rt_object_retain`] without
/// being promoted (task 2.1b of `shared-function-values`).
pub const FRAME_CLOSURE_RETAINED_MESSAGE: &str =
    "allocation check: a frame closure was retained without promotion";

/// Ends the program when a closure object in a frame is retained as an ordinary object: a
/// frame closure must be promoted by [`crate::prism_rt_closure_share`] instead.
#[cold]
#[inline(never)]
fn frame_closure_retained() -> ! {
    if checking() {
        crate::allocation::report_check_failure(FRAME_CLOSURE_RETAINED_MESSAGE)
    }
    crate::panic::report_fatal("internal error: a frame closure was retained without promotion")
}

/// Retains the owner of the part closure `reference` refers to: capture 0, at offset 0 of
/// the closure's contents (D11 of `shared-function-values`). An owner is always a class
/// instance (never a frame closure, never a part closure).
#[inline(always)]
pub(crate) unsafe fn retain_part_owner(reference: *mut u8) {
    let owner = *reference.cast::<*mut u8>();
    debug_assert!(
        prism_object::word::is_reference(owner as u64),
        "part closure owner must be a heap object reference"
    );
    let header = ObjectHeader::of(owner);
    (*header).count = (*header).count.wrapping_add(ONE_REFERENCE);
}

/// Cold path of [`prism_rt_object_retain`] when [`FRAME_BIT`] or [`PART_FLAG`] is set.
#[cold]
#[inline(never)]
unsafe extern "C" fn retain_special(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    let count = (*header).count;
    if count & FRAME_BIT != 0 {
        frame_closure_retained();
    }
    (*header).count = count.wrapping_add(ONE_REFERENCE);
    retain_part_owner(reference);
}

/// Takes one more reference to the object `reference` refers to: what generated code does in
/// place where it clones a share.
///
/// # Safety
///
/// `reference` must refer to a live object, on the thread that allocated it.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_object_retain(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    let count = (*header).count;
    if count & (FRAME_BIT | PART_FLAG) != 0 {
        retain_special(reference);
        return;
    }
    (*header).count = count.wrapping_add(ONE_REFERENCE);
}

/// Gives up one reference to the object `reference` refers to. If it was the last, the object
/// is destroyed: before this returns, or, when another object is being destroyed on the
/// thread and this one has a drop entry to run, right after it. The reference must not be
/// used afterwards.
///
/// # Safety
///
/// `reference` must refer to a live object that the caller holds a reference to, on the thread
/// that allocated it.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_object_release(reference: *mut u8) {
    release(reference)
}

/// [`prism_rt_object_release`], in its caller's own code: what the release of a word that
/// turned out to be a reference does (`crate::word`), after its test and with no second call.
///
/// # Safety
///
/// As [`prism_rt_object_release`].
#[inline(always)]
pub(crate) unsafe fn release(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    let count = (*header).count;
    if (count as i64) < 0 {
        release_part_closure(reference, count);
        return;
    }
    // One unsigned comparison that ignores the flags: they are below the count.
    let count = count.wrapping_sub(ONE_REFERENCE);
    (*header).count = count;
    if count < ONE_REFERENCE {
        destroy(reference)
    }
}

/// Gives up an outside reference to the part closure `reference` refers to: decrements both
/// the closure and its owner (D11 of `shared-function-values`). Reading `owner` before
/// decrementing the closure keeps it valid even when the closure reaches zero and is
/// destroyed before `owner` is released.
///
/// Declared `extern "C"` so [`release`] tail-calls it without keeping a stack frame on the
/// ordinary path.
#[inline(never)]
unsafe extern "C" fn release_part_closure(reference: *mut u8, count: u64) {
    let header = ObjectHeader::of(reference);
    if count & PART_FLAG == 0 {
        // An ordinary object whose 47-bit count overflowed into bit 63: plain wrapping decrement.
        let next = count.wrapping_sub(ONE_REFERENCE);
        (*header).count = next;
        if next < ONE_REFERENCE {
            destroy(reference);
        }
        return;
    }
    let owner = *reference.cast::<*mut u8>();
    debug_assert!(
        prism_object::word::is_reference(owner as u64),
        "part closure owner must be a heap object reference"
    );
    let count = count.wrapping_sub(ONE_REFERENCE);
    (*header).count = count;
    if (count & !PART_BIT) >= ONE_REFERENCE {
        let owner_header = ObjectHeader::of(owner);
        let owner_count = (*owner_header).count.wrapping_sub(ONE_REFERENCE);
        (*owner_header).count = owner_count;
        if owner_count < ONE_REFERENCE {
            destroy(owner);
        }
        return;
    }
    release_part_closure_destroy_slow(reference, owner);
}

/// Cold path of [`release_part_closure`] when the part closure's own count reached zero:
/// destroys the closure first (dropping its non-owner captures), then releases the outside
/// share's count on `owner`.
#[cold]
#[inline(never)]
unsafe extern "C" fn release_part_closure_destroy_slow(reference: *mut u8, owner: *mut u8) {
    destroy(reference);
    release(owner);
}

/// Gives up one reference to the part closure `reference` refers to without decrementing its
/// owner: a reference held directly by a property of the owner itself (D11 of
/// `shared-function-values`).
///
/// # Safety
///
/// `reference` must refer to a live part closure on the thread that allocated it.
#[inline(always)]
pub(crate) unsafe fn release_without_owner(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    let count = (*header).count.wrapping_sub(ONE_REFERENCE);
    (*header).count = count;
    if (count & !PART_BIT) < ONE_REFERENCE {
        destroy(reference);
    }
}

/// [`prism_rt_object_release`] of the reference the place at `place` holds: the drop glue of
/// every `Rc` type, and the drop entry of a slot that holds a reference.
///
/// # Safety
///
/// `place` must hold a reference [`prism_rt_object_release`] accepts.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_object_release_at(place: *mut u8) {
    prism_rt_object_release(*(place as *const *mut u8))
}

/// Destroys the object `reference` refers to, whose count reached zero: frees it at once when
/// it has no drop entry, and otherwise runs its drop entry and frees it, or queues it when an
/// object is already being destroyed on this thread.
///
/// # Safety
///
/// `reference` must refer to an object to which no reference is left.
///
/// It has the C convention, like its one caller, so that the release entry jumps to it and
/// keeps no frame of its own on the path where the count stays above zero.
#[inline(never)]
unsafe extern "C" fn destroy(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    let count = (*header).count;
    // One combined bitmask test (`STATIC_BIT | WEAK_BIT`): zero added instructions over
    // testing `STATIC_BIT` alone for ordinary objects without weak references (`weak-references`
    // D7). A static object is never destroyed; an object with a weak cell clears it right now,
    // before `destroy_in_turn` queues it or runs any drop entry (D6).
    if count & (STATIC_BIT | WEAK_BIT) != 0 {
        if count & STATIC_BIT != 0 {
            return;
        }
        crate::weak::clear_weak_cell(reference);
    }
    let descriptor = &*(*header).descriptor;
    if descriptor.drop.is_some() {
        return destroy_in_turn(reference);
    }
    // An object without a drop entry runs no code when it dies: it holds nothing, and nothing
    // can observe when it goes. It is freed at once, whatever is being destroyed, without the
    // thread's destruction state.
    free_object(reference, descriptor)
}

/// Frees the allocation of the object `reference` refers to, of `descriptor`, whose contents
/// are dropped: back to the thread's pool on the path every run without the allocation check
/// takes, and through [`free_slowly`] otherwise.
///
/// # Safety
///
/// `reference` must refer to an object of `descriptor` to which no reference is left, its
/// drop entry done.
#[inline(always)]
unsafe fn free_object(reference: *mut u8, descriptor: &TypeDescriptor) {
    let size = contents_size(reference, descriptor);
    if !(descriptor.alignment as usize <= OBJECT_ALIGNMENT
        && size <= crate::pool::SMALL_LIMIT - HEADER_SIZE
        && crate::allocation::free_plain(
            reference.sub(HEADER_SIZE),
            HEADER_SIZE + size,
            OBJECT_ALIGNMENT,
        ))
    {
        free_slowly(reference)
    }
}

/// The size of the contents of the object `reference` refers to, of `descriptor`: the
/// descriptor's size, or, for a variable-size object ([`VARIABLE_SIZE_FLAG`], D19 of
/// `strings-as-objects`; an array, D3 of `kotlin-collections`), the size its contents give,
/// computed by the one function its allocation used.
///
/// # Safety
///
/// `reference` must refer to a live object of `descriptor`.
#[inline(always)]
pub(crate) unsafe fn contents_size(reference: *const u8, descriptor: &TypeDescriptor) -> usize {
    if descriptor.flags & VARIABLE_SIZE_FLAG == 0 {
        return descriptor.size;
    }
    if descriptor.variable_kind == VARIABLE_KIND_ARRAY {
        let contents = *(reference as *const ArrayContents);
        return array_contents_size(contents.kind, contents.length);
    }
    debug_assert_eq!(descriptor.variable_kind, VARIABLE_KIND_STRING);
    let contents = *(reference as *const StringContents);
    string_contents_size(contents.bytes, contents.length)
}

/// An object of the variable-size `descriptor` whose contents take `size` bytes, counted once,
/// its header written and its contents not initialized: the allocation of a string. `size`
/// must be the one [`contents_size`] will give for the contents the caller writes.
///
/// # Safety
///
/// `descriptor` must be a static descriptor with [`VARIABLE_SIZE_FLAG`], aligned to at most
/// 16.
pub(crate) unsafe fn allocate_variable(descriptor: *const TypeDescriptor, size: usize) -> *mut u8 {
    if size <= crate::pool::SMALL_LIMIT - HEADER_SIZE {
        let allocation = crate::allocation::allocate_plain(HEADER_SIZE + size, OBJECT_ALIGNMENT);
        if !allocation.is_null() {
            return write_header(allocation.add(HEADER_SIZE), descriptor);
        }
    }
    let tracked = tracking_objects();
    let allocation = if tracked
        && !checking()
        && !crate::allocation_counter::is_enabled()
        && size <= crate::pool::SMALL_LIMIT - HEADER_SIZE
    {
        let block = crate::pool::pop_program_block(HEADER_SIZE + size);
        if !block.is_null() {
            block
        } else {
            prism_rt_allocate(HEADER_SIZE + size, OBJECT_ALIGNMENT)
        }
    } else {
        prism_rt_allocate(HEADER_SIZE + size, OBJECT_ALIGNMENT)
    };
    let reference = write_header(allocation.add(HEADER_SIZE), descriptor);
    if tracked {
        record_object(reference, descriptor, &RUNTIME_SITE);
    }
    reference
}

/// Destroys the object `reference` refers to, which has a drop entry, or queues it when an
/// object is already being destroyed on this thread; then destroys the objects queued
/// meanwhile, in order.
///
/// # Safety
///
/// As [`destroy`], which jumps here: it has the C convention too.
#[inline(never)]
unsafe extern "C" fn destroy_in_turn(reference: *mut u8) {
    // One thread-local access for the whole destruction: the state has no destructor, so its
    // address is good for as long as the thread runs.
    let destruction = &*DESTRUCTION.with(|destruction| destruction as *const Destruction);
    if destruction.active.get() {
        // Weak cell drops call no user code and release no other object: run synchronously
        // instead of queueing so a dying cell is unlinked from the weak table immediately and
        // can never be found by a subsequent `prism_rt_weak_make` during the same destruction
        // batch (`weak-references` D1, D6).
        let descriptor = (*ObjectHeader::of(reference)).descriptor;
        if std::ptr::eq(descriptor, crate::weak::weak_cell_descriptor()) {
            crate::weak::weak_cell_drop(reference);
            free_object(reference, &*descriptor);
            return;
        }
        // The object is dead: its count word becomes the link to the next queued object.
        (*ObjectHeader::of(reference)).count = 0;
        let last = destruction.last.replace(reference);
        if last.is_null() {
            destruction.first.set(reference);
        } else {
            (*ObjectHeader::of(last)).count = reference.expose_provenance() as u64;
        }
        return;
    }
    destruction.active.set(true);
    let mut reference = reference;
    loop {
        destroy_now(reference);
        reference = destruction.first.get();
        if reference.is_null() {
            break;
        }
        let next = std::ptr::with_exposed_provenance_mut::<u8>(
            (*ObjectHeader::of(reference)).count as usize,
        );
        destruction.first.set(next);
        if next.is_null() {
            destruction.last.set(std::ptr::null_mut());
        }
    }
    destruction.active.set(false);
}

/// Runs the drop entry of the object `reference` refers to, then frees its allocation, both as
/// the descriptor in its header says.
///
/// # Safety
///
/// `reference` must refer to an object to which no reference is left, with no object being
/// destroyed on this thread but it.
#[inline(always)]
unsafe fn destroy_now(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    let descriptor = &*(*header).descriptor;
    (*header).count = DESTROYING_COUNT_WORD;
    if let Some(drop) = descriptor.drop {
        drop(reference);
        // A count other than one here is a reference that escaped its object's destruction.
        // Nothing can take one yet (a hook borrows the contents); the stage that lets a
        // destructor see its object turns this into an error.
        debug_assert_eq!(
            (*header).count,
            DESTROYING_COUNT_WORD,
            "a reference to an object of type {} outlived its destruction",
            descriptor.name()
        );
    }
    free_object(reference, descriptor)
}

/// [`free_object`] without its fast path: the allocation is freed through [`prism_rt_free`]
/// with the size and alignment the descriptor in the object's header gives, and under the
/// allocation check the object is forgotten first.
///
/// # Safety
///
/// As [`free_object`]. It has the C convention, so that [`destroy`] jumps to it.
#[cold]
#[inline(never)]
unsafe extern "C" fn free_slowly(reference: *mut u8) {
    let descriptor = &*(*ObjectHeader::of(reference)).descriptor;
    let alignment = descriptor.object_alignment();
    let size = contents_size(reference, descriptor);
    if tracking_objects() {
        forget_object(reference);
        if !checking()
            && !crate::allocation_counter::is_enabled()
            && alignment <= OBJECT_ALIGNMENT
            && size <= crate::pool::SMALL_LIMIT - HEADER_SIZE
            && crate::pool::push_program_block(reference.sub(HEADER_SIZE), HEADER_SIZE + size)
        {
            return;
        }
    }
    prism_rt_free(reference.sub(alignment), alignment + size, alignment);
}

// The runtime table (D12 of `object-headers`).

/// What the runtime gives foreign code to make and hold objects: the table's version, the
/// object layout's, and entries that are only ever appended. Each entry is a function of this
/// module that forwards to the object entry point it stands for, so that what is checked and
/// recorded for foreign callers alone has one place to be.
static RUNTIME_TABLE: RuntimeTable = RuntimeTable {
    version: RUNTIME_TABLE_VERSION,
    object_layout: OBJECT_LAYOUT_VERSION,
    allocate: table_allocate,
    retain: table_retain,
    release: table_release,
    hold: table_hold,
    unhold: table_unhold,
    string_from_utf8: crate::string::table_string_from_utf8,
    string_from_utf16: crate::string::table_string_from_utf16,
    string_utf8: crate::string::table_string_utf8,
    string_to_utf8: crate::string::table_string_to_utf8,
    raise_foreign_panic: crate::errors::table_raise_foreign_panic,
};

/// The runtime table: a static of this crate, valid for as long as the process runs.
#[no_mangle]
pub extern "C" fn prism_rt_runtime_table() -> *const RuntimeTable {
    &RUNTIME_TABLE
}

/// The table's `allocate`: [`prism_rt_object_allocate`].
unsafe extern "C" fn table_allocate(
    descriptor: *const TypeDescriptor,
    site: *const Location,
) -> *mut u8 {
    prism_rt_object_allocate(descriptor, site)
}

/// The table's `retain`: [`prism_rt_object_retain`].
unsafe extern "C" fn table_retain(reference: *mut u8) {
    check_thread(reference);
    prism_rt_object_retain(reference)
}

/// The table's `release`: [`prism_rt_object_release`].
unsafe extern "C" fn table_release(reference: *mut u8) {
    check_thread(reference);
    prism_rt_object_release(reference)
}

/// The table's `hold`: a retain of a reference that outlives the call, named by the label of
/// its holder.
unsafe extern "C" fn table_hold(reference: *mut u8, label: *const u8, label_length: usize) {
    check_thread(reference);
    if checking() {
        record_hold(reference, label_text(label, label_length));
    }
    prism_rt_object_retain(reference)
}

/// The table's `unhold`: a release of a reference [`table_hold`] took with the same label.
unsafe extern "C" fn table_unhold(reference: *mut u8, label: *const u8, label_length: usize) {
    check_thread(reference);
    if checking() {
        forget_hold(reference, label_text(label, label_length));
    }
    prism_rt_object_release(reference)
}

/// The label a library passed: `length` bytes of UTF-8 text at `label`.
unsafe fn label_text<'a>(label: *const u8, length: usize) -> &'a str {
    if label.is_null() || length == 0 {
        return "";
    }
    std::str::from_utf8(std::slice::from_raw_parts(label, length)).unwrap_or("?")
}

// The objects of the allocation check (D9 and D12 of `object-headers`).

/// Whether the allocation check is on.
#[inline(always)]
fn checking() -> bool {
    crate::allocation::is_checking()
}

/// Whether live objects are registered (`--check-allocations` or cycle reporting in `--watch`):
/// one relaxed load on the slow path per object made and per object destroyed.
#[inline(always)]
pub fn tracking_objects() -> bool {
    crate::allocation::is_tracking_objects()
}

/// Monotonic counter incremented on tracked object allocations, destructions, and explicit
/// session activity notifications ([`record_object_activity`]). Neither inlined count decrements
/// nor `prism_rt_object_release` / `prism_rt_word_release` touch this counter, keeping release
/// paths at zero added instructions when cycle reporting is off (D5 row 1). A session driver
/// (D2 of `cycle-reports`) calls [`record_object_activity`] after any UI event, composition
/// pass, side effect, or hot reload so dropping the last outside reference to an existing cycle
/// always schedules an idle pass, while an idle app with no activity never runs a second pass.
static ACTIVITY: AtomicU64 = AtomicU64::new(0);

/// Number of D1 cycle-analysis passes executed by [`report_new_cycles`] in the current run,
/// reset when a new run starts. Lets tests verify that an idle session with no activity runs
/// zero passes (D2 and D5 of `cycle-reports`).
static CYCLE_PASSES: AtomicU64 = AtomicU64::new(0);

/// Whether an on-demand or live-object-doubling cycle check is pending for the program thread
/// to execute at its next quiescent safe point (D2 of `cycle-reports`).
static CYCLE_CHECK_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Initial live-object threshold for the doubling trigger in non-UI programs (D2 of
/// `cycle-reports`).
const INITIAL_DOUBLING_THRESHOLD: usize = 1024;

/// Monotonic activity counter for tracked runs: increments on every tracked allocation,
/// destruction, and [`record_object_activity`] call.
pub fn object_activity() -> u64 {
    let external = ACTIVITY.load(Ordering::Relaxed);
    let table_ops = with_objects(|objects| objects.made.wrapping_add(objects.freed));
    external.wrapping_add(table_ops)
}

/// Records that tracked session activity happened (e.g. a UI event, composition pass, side
/// effect, or hot reload that may have dropped an outside reference without freeing an object)
/// so the next idle cycle pass runs (D2 of `cycle-reports`).
#[inline]
pub fn record_object_activity() {
    ACTIVITY.fetch_add(1, Ordering::Relaxed);
}

/// Number of D1 cycle-analysis passes run by [`report_new_cycles`] since the run started.
pub fn cycle_pass_count() -> u64 {
    CYCLE_PASSES.load(Ordering::Relaxed)
}

/// Requests an on-demand cycle-analysis pass on the program thread at its next safe point
/// (D2 of `cycle-reports`): wakes the UI frame loop or interrupts the next function entry of a
/// non-UI program. Does nothing when object tracking is off.
pub fn request_cycle_check() {
    if !tracking_objects() {
        return;
    }
    CYCLE_CHECK_REQUESTED.store(true, Ordering::SeqCst);
    crate::reload::wake_for_cycle_check();
}

/// Takes and clears a pending on-demand cycle-check request, returning whether one was pending.
pub fn take_cycle_check_request() -> bool {
    CYCLE_CHECK_REQUESTED.swap(false, Ordering::SeqCst)
}

/// Whether an on-demand or doubling cycle check is currently pending.
pub fn has_pending_cycle_check() -> bool {
    CYCLE_CHECK_REQUESTED.load(Ordering::SeqCst)
}

/// Writes `report` to stderr and flushes stdout first, then stderr, so cycle reports stay
/// ordered with anything the program printed and appear immediately in a session.
pub fn write_cycle_report(report: &str) {
    crate::output::flush_output();
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{}", report);
    let _ = stderr.flush();
}

/// Executes a pending cycle check on the program thread if one was requested and the thread is
/// not inside destruction or another analysis pass (D2 of `cycle-reports`).
pub fn run_pending_cycle_check() {
    if !CYCLE_CHECK_REQUESTED.load(Ordering::SeqCst) {
        return;
    }
    if !tracking_objects() {
        CYCLE_CHECK_REQUESTED.store(false, Ordering::SeqCst);
        return;
    }
    if DESTRUCTION.with(|destruction| destruction.active.get()) || ANALYZING.with(Cell::get) {
        return;
    }
    if !CYCLE_CHECK_REQUESTED.swap(false, Ordering::SeqCst) {
        return;
    }
    if let Some(report) = report_new_cycles() {
        write_cycle_report(&report);
    }
}

/// Whether the calling thread is currently inside iterative object destruction
/// ([`destroy_in_turn`]), during which queued dead objects hold link pointers in their count
/// words and must never be traced.
pub(crate) fn is_destruction_active() -> bool {
    DESTRUCTION.with(|destruction| destruction.active.get())
}

/// Whether the calling thread is the active program thread of the current object run.
pub(crate) fn is_current_thread_owner() -> bool {
    let current = std::thread::current().id();
    with_objects(|objects| objects.run_active && objects.owner_thread == Some(current))
}

/// Whether no tracked program run is currently active (`finish()` completed or objects were
/// cleared), so inspecting live objects from the watch-session thread while `Program` stays
/// alive is safe.
pub fn is_object_run_quiescent() -> bool {
    with_objects(|objects| !objects.run_active)
}

/// What the check knows about a live object.
struct ObjectRecord {
    descriptor: *const TypeDescriptor,
    /// Where it was created, or null for an object foreign code made without saying where.
    site: *const Location,
    /// How many objects the run made before it.
    ordinal: u64,
    /// The thread that allocated it (recorded only under `--check-allocations`, which enforces
    /// single-thread foreign calls).
    thread: Option<ThreadId>,
}

// SAFETY: the pointers are to static data; the table is the only owner of a record.
unsafe impl Send for ObjectRecord {}

/// The live objects of a tracked run, by reference, and the references foreign code holds.
struct ObjectTable {
    /// `None` until the first object, so that the table can be a `static`.
    live: Option<PointerMap<ObjectRecord>>,
    made: u64,
    /// Number of tracked objects freed in the current run; combined with `made` and `ACTIVITY`
    /// inside [`object_activity`] so allocation/free tracking avoids extra atomic RMWs.
    freed: u64,
    /// For each object foreign code holds through the table's `hold`, each holder's label and
    /// how many references it holds.
    held: Option<PointerMap<Vec<(String, usize)>>>,
    /// Addresses of objects already reported in a live/session cycle report (D3 of
    /// `cycle-reports`), cleared when each object is freed or a new run starts.
    reported: Option<PointerSet>,
    /// Live-object count at which a non-UI tracked run triggers its next cycle-analysis pass
    /// (D2 doubling trigger), or `usize::MAX` while deferred to a UI frame loop's idle trigger.
    doubling_threshold: usize,
    /// The program thread that started the current run (`clear_objects`), used to guard
    /// `report_new_cycles` against off-thread calls while the program thread is active.
    owner_thread: Option<ThreadId>,
    /// Whether the current run is still active on `owner_thread` (`false` once `finish()` has
    /// completed and the program is quiescent).
    run_active: bool,
}

/// Spin-locked holder for [`ObjectTable`]: objects are allocated and freed on a single program
/// thread so the lock is uncontended in practice, avoiding `os_unfair_lock` dylib calls on every
/// tracked allocation and free while staying thread-safe for foreign checks and post-run inspection.
struct ObjectsStore {
    locked: AtomicBool,
    table: UnsafeCell<ObjectTable>,
}

// SAFETY: `table` is only accessed while `locked` is held.
unsafe impl Sync for ObjectsStore {}

struct ObjectsGuard<'a>(&'a AtomicBool);

impl Drop for ObjectsGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl ObjectsStore {
    #[cold]
    #[inline(never)]
    fn lock_slow(&self) {
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            while self.locked.load(Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        }
    }

    #[inline(always)]
    fn lock(&self) -> ObjectsGuard<'_> {
        if self
            .locked
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            self.lock_slow();
        }
        ObjectsGuard(&self.locked)
    }
}

static OBJECTS: ObjectsStore = ObjectsStore {
    locked: AtomicBool::new(false),
    table: UnsafeCell::new(ObjectTable {
        live: None,
        made: 0,
        freed: 0,
        held: None,
        reported: None,
        doubling_threshold: INITIAL_DOUBLING_THRESHOLD,
        owner_thread: None,
        run_active: false,
    }),
};

fn next_doubling_threshold(live_len: usize) -> usize {
    if crate::reload::is_at_reload_points() {
        usize::MAX
    } else {
        live_len.saturating_mul(2).max(INITIAL_DOUBLING_THRESHOLD)
    }
}

/// Enables or disables the live-object doubling trigger: UI frame loops disable it while
/// reloads are deferred to reload points so idle detection owns cycle checks (D2 of
/// `cycle-reports`) and allocations never take the doubling branch during frames.
pub(crate) fn set_doubling_enabled(enabled: bool) {
    with_objects(|objects| {
        objects.doubling_threshold = if enabled {
            objects
                .live
                .as_ref()
                .map_or(0, HashMap::len)
                .saturating_mul(2)
                .max(INITIAL_DOUBLING_THRESHOLD)
        } else {
            usize::MAX
        };
    })
}

#[inline(always)]
fn with_objects<T>(f: impl FnOnce(&mut ObjectTable) -> T) -> T {
    let _guard = OBJECTS.lock();
    // SAFETY: `_guard` holds exclusive access to `OBJECTS.table` for the duration of `f`.
    f(unsafe { &mut *OBJECTS.table.get() })
}

/// Forgets the objects an earlier run recorded: a new run starts with none on the calling
/// program thread.
pub(crate) fn clear_objects() {
    crate::weak::clear_weak_table();
    ACTIVITY.store(0, Ordering::Relaxed);
    CYCLE_PASSES.store(0, Ordering::Relaxed);
    CYCLE_CHECK_REQUESTED.store(false, Ordering::SeqCst);
    let current = std::thread::current().id();
    with_objects(|objects| {
        if let Some(live) = &mut objects.live {
            live.clear();
        }
        if let Some(held) = &mut objects.held {
            held.clear();
        }
        if let Some(reported) = &mut objects.reported {
            reported.clear();
        }
        objects.made = 0;
        objects.freed = 0;
        objects.doubling_threshold = next_doubling_threshold(0);
        objects.owner_thread = Some(current);
        objects.run_active = true;
    })
}

/// Clears all tracked objects, holds, reported-cycle state and pass counters, marking no run
/// active. Call before dropping a quiescent `Program` / `CompiledProgram` so no stale
/// `TypeDescriptor` pointer remains in the registry.
pub fn clear_tracked_objects() {
    crate::weak::clear_weak_table();
    ACTIVITY.store(0, Ordering::Relaxed);
    CYCLE_PASSES.store(0, Ordering::Relaxed);
    CYCLE_CHECK_REQUESTED.store(false, Ordering::SeqCst);
    with_objects(|objects| {
        if let Some(live) = &mut objects.live {
            live.clear();
        }
        if let Some(held) = &mut objects.held {
            held.clear();
        }
        if let Some(reported) = &mut objects.reported {
            reported.clear();
        }
        objects.made = 0;
        objects.freed = 0;
        objects.doubling_threshold = next_doubling_threshold(0);
        objects.owner_thread = None;
        objects.run_active = false;
    })
}

/// Marks the current run as finished (quiescent) so post-run inspection on another thread
/// (such as a test harness after joining the program thread) is permitted.
pub(crate) fn end_object_run() {
    with_objects(|objects| {
        objects.run_active = false;
    })
}

/// The message of an entry of the runtime table called for an object on another thread than
/// the one that allocated it.
pub const OBJECT_THREAD_MESSAGE: &str =
    "allocation check: an object was used on another thread than its own";

/// Under the allocation check, ends the program when the calling thread is not the one that
/// allocated the object `reference` refers to (D12): an object's count word is read and
/// written by its own thread alone. An object the check does not know (a static one) passes.
/// Only the runtime table's entries check, which is where foreign calls arrive; generated code
/// runs on its program's thread by construction.
fn check_thread(reference: *mut u8) {
    if !checking() {
        return;
    }
    let owner = with_objects(|objects| {
        objects
            .live
            .as_ref()
            .and_then(|live| live.get(&(reference as usize)))
            .and_then(|record| record.thread)
    });
    if owner.is_some_and(|owner| owner != std::thread::current().id()) {
        crate::allocation::report_check_failure(OBJECT_THREAD_MESSAGE)
    }
}

/// Records a new object. Out of line: the entry point that allocates keeps its registers for
/// the path every run takes. Not `#[cold]` so the tracked `--watch` path compiles for speed
/// rather than size (its callers `allocate_slowly` / `allocate_variable` stay cold).
#[inline(never)]
fn record_object(reference: *mut u8, descriptor: *const TypeDescriptor, site: *const Location) {
    let thread = checking().then(|| std::thread::current().id());
    let trigger_doubling = with_objects(|objects| {
        let ordinal = objects.made;
        objects.made += 1;
        let live = objects.live.get_or_insert_with(PointerMap::default);
        live.insert(
            reference as usize,
            ObjectRecord {
                descriptor,
                site,
                ordinal,
                thread,
            },
        );
        if live.len() >= objects.doubling_threshold {
            // Advance threshold now so further allocations before the next safe point do not
            // repeatedly interrupt; `report_new_cycles` refreshes it from the live count at the
            // pass. Never analyze here because the caller has not initialized the object's fields.
            objects.doubling_threshold =
                live.len().saturating_mul(2).max(INITIAL_DOUBLING_THRESHOLD);
            true
        } else {
            false
        }
    });
    if trigger_doubling && !crate::reload::is_at_reload_points() {
        CYCLE_CHECK_REQUESTED.store(true, Ordering::SeqCst);
        crate::stack::interrupt();
    }
}

/// Forgets an object that is destroyed, and what foreign code held of it. Out of line, like
/// [`record_object`].
#[inline(never)]
fn forget_object(reference: *mut u8) {
    with_objects(|objects| {
        objects.freed += 1;
        if let Some(live) = &mut objects.live {
            live.remove(&(reference as usize));
        }
        // What foreign code still held of it was out of balance: the records go with it, so
        // that a later object at the same address does not inherit them.
        if let Some(held) = &mut objects.held {
            held.remove(&(reference as usize));
        }
        if let Some(reported) = &mut objects.reported {
            reported.remove(&(reference as usize));
        }
    })
}

fn record_hold(reference: *mut u8, label: &str) {
    with_objects(|objects| {
        let holders = objects
            .held
            .get_or_insert_with(PointerMap::default)
            .entry(reference as usize)
            .or_default();
        match holders.iter_mut().find(|(held, _)| held == label) {
            Some((_, count)) => *count += 1,
            None => holders.push((label.to_string(), 1)),
        }
    })
}

/// Removes one reference `label` holds to the object; one that was never recorded is ignored.
fn forget_hold(reference: *mut u8, label: &str) {
    with_objects(|objects| {
        let Some(held) = &mut objects.held else {
            return;
        };
        let Some(holders) = held.get_mut(&(reference as usize)) else {
            return;
        };
        if let Some(position) = holders.iter().position(|(held, _)| held == label) {
            holders[position].1 -= 1;
            if holders[position].1 == 0 {
                holders.remove(position);
            }
        }
        if holders.is_empty() {
            held.remove(&(reference as usize));
        }
    })
}

/// How many lines of leaked objects, and of references foreign code holds, the report lists.
const REPORTED_GROUPS: usize = 20;
/// How many reference cycles the report lists.
const REPORTED_CYCLES: usize = 10;
/// How many objects of a cycle's path the report names.
const REPORTED_PATH: usize = 8;

/// Where an object was created, as the report sorts and prints it: objects with a site come
/// first, in order of file, line and column, then those foreign code made without one.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Site {
    At(String, u32, u32),
    /// A string a runtime entry made, which has no creation site of its own (D19 of
    /// `strings-as-objects`).
    Runtime,
    Foreign,
}

/// The creation site the runtime records for the objects it makes itself: strings.
pub(crate) static RUNTIME_SITE: Location = Location::new("<runtime>", 0, 0);

impl Site {
    /// # Safety
    ///
    /// `site` must be null or point at a location record.
    unsafe fn of(site: *const Location) -> Site {
        match site.as_ref() {
            Some(_) if std::ptr::eq(site, &RUNTIME_SITE) => Site::Runtime,
            Some(site) => Site::At(site.file().to_string(), site.line, site.column),
            None => Site::Foreign,
        }
    }

    /// `created at <file>:<line>:<column>` or `created by foreign code`.
    fn created(&self) -> String {
        match self {
            Site::At(file, line, column) => format!("created at {}:{}:{}", file, line, column),
            Site::Runtime => "made by the runtime".to_string(),
            Site::Foreign => "created by foreign code".to_string(),
        }
    }

    /// `<file>:<line>:<column>` or `foreign code`, as a cycle's path names an object.
    fn place(&self) -> String {
        match self {
            Site::At(file, line, column) => format!("{}:{}:{}", file, line, column),
            Site::Runtime => "the runtime".to_string(),
            Site::Foreign => "foreign code".to_string(),
        }
    }
}

/// A lightweight copyable snapshot of a live object for D1 reachability: zero heap `String`
/// allocations and no sorting unless an unreachable cycle is actually found (Finding 3 / D5).
#[derive(Clone, Copy)]
struct LiveObject {
    reference: usize,
    descriptor: *const TypeDescriptor,
    site: *const Location,
    ordinal: u64,
}

/// Formats `<Type> (<site>)` for one object on demand (only for objects printed in a report).
fn format_object_label(object: &LiveObject) -> String {
    // SAFETY: `object` is live, so its descriptor and site are valid for the run.
    unsafe {
        let name = (*object.descriptor).name();
        let site = Site::of(object.site);
        format!("{} ({})", name, site.place())
    }
}

/// The report of the objects still live, which the allocation check appends to the line of
/// live allocations when `main` returns (D9 and D12): how many, then a line per type and
/// creation site; the references foreign code holds, per type, site and holder; and the
/// reference cycles among the objects, found by calling each one's trace entry, each as a
/// shortest path from its first-made object back to itself. `None` when no object is live, or
/// outside the check. Nothing in it depends on an address, so it is the same on every run.
///
/// It calls trace entries, which are generated code: it runs on the program's thread, with no
/// lock of the runtime held.
pub fn object_report() -> Option<String> {
    if !checking() {
        return None;
    }
    // The objects in the order they were made, and what foreign code holds of them.
    let (live, held) = with_objects(|objects| {
        let mut live: Vec<LiveObject> = objects
            .live
            .iter()
            .flat_map(|table| table.iter())
            .map(|(&reference, record)| LiveObject {
                reference,
                descriptor: record.descriptor,
                site: record.site,
                ordinal: record.ordinal,
            })
            .collect();
        live.sort_unstable_by_key(|object| object.ordinal);
        let held: PointerMap<Vec<(String, usize)>> =
            objects.held.as_ref().cloned().unwrap_or_default();
        (live, held)
    });
    if live.is_empty() {
        return None;
    }
    let mut lines = vec![format!(
        "allocation check: objects still live at exit: {}",
        live.len()
    )];
    // Sorted by type name, then by site: a site sorts before "foreign code".
    let mut groups: BTreeMap<(String, Site), usize> = BTreeMap::new();
    let mut holders: BTreeMap<(String, Site, String), usize> = BTreeMap::new();
    let mut references = 0;
    for object in &live {
        // SAFETY: a live object's descriptor and site are valid for the run.
        let (name, site) = unsafe {
            (
                (*object.descriptor).name().to_string(),
                Site::of(object.site),
            )
        };
        if let Some(entries) = held.get(&object.reference) {
            for (label, count) in entries {
                *holders
                    .entry((name.clone(), site.clone(), label.clone()))
                    .or_default() += count;
                references += count;
            }
        }
        *groups.entry((name, site)).or_default() += 1;
    }
    let texts: Vec<(String, usize)> = groups
        .iter()
        .map(|((name, site), count)| (format!("{}, {}", name, site.created()), *count))
        .collect();
    push_groups(&texts, &mut lines);

    if references > 0 {
        lines.push(format!(
            "allocation check: references held by foreign code: {}",
            references
        ));
        let texts: Vec<(String, usize)> = holders
            .iter()
            .map(|((name, site, label), count)| {
                (
                    format!("{}, {}, held by {}", name, site.created(), label),
                    *count,
                )
            })
            .collect();
        push_groups(&texts, &mut lines);
    }

    cycle_lines(&live, &mut lines);
    Some(lines.join("\n"))
}

/// The lines of at most [`REPORTED_GROUPS`] `groups`, each `  <text>: <count>`, then how many
/// more there are.
fn push_groups(groups: &[(String, usize)], lines: &mut Vec<String>) {
    for (text, count) in groups.iter().take(REPORTED_GROUPS) {
        lines.push(format!("  {}: {}", text, count));
    }
    if groups.len() > REPORTED_GROUPS {
        lines.push(format!("  ... and {} more", groups.len() - REPORTED_GROUPS));
    }
}

/// Per-object header and reachability flags packed into one byte per live object so Pass 2 and
/// Pass 3 stay within L1/L2 cache and avoid re-reading target object headers.
const FLAG_PART: u8 = 1 << 0;
const FLAG_DESTROYING: u8 = 1 << 1;
const FLAG_EXTERNAL_ROOT: u8 = 1 << 2;
const FLAG_ALIVE: u8 = 1 << 3;

/// Sentinel `via_part` value meaning a direct edge (not a shortcut bypassing a part closure).
const NO_PART: u32 = u32::MAX;

/// Context passed directly to `(*descriptor).trace` during Pass 2 of [`Graph::of_live`]: records
/// edges and inside counts in-place with zero intermediate `Vec` or `TraceFieldTable` walking.
struct FastTraceCtx<'a> {
    indexes: &'a PointerMap<u32>,
    flags: &'a [u8],
    targets: &'a mut Vec<u32>,
    inside: &'a mut [u32],
    current_ref: usize,
}

/// Visitor for Pass 2 of [`Graph::of_live`]: pushes each live target directly into `targets` and
/// increments its inside count. For an outside reference to a part closure (`holder != owner`),
/// also adds the implicit reference to `owner` (D11 of `shared-function-values`).
unsafe extern "C" fn collect_fast_reference(context: *mut u8, reference: *mut u8) {
    let ctx = &mut *(context as *mut FastTraceCtx<'_>);
    let held = reference as usize;
    if let Some(&target) = ctx.indexes.get(&held) {
        ctx.targets.push(target);
        ctx.inside[target as usize] = ctx.inside[target as usize].saturating_add(1);
        // A part closure's owner is always a class instance (never `FLAG_PART`), so this branch
        // is taken only when `held` itself is a part closure — never when `visit_part_owner_if_same`
        // visits `owner` directly, and with zero thread-local access on the common path.
        if ctx.flags[target as usize] & FLAG_PART != 0 {
            let owner = *(held as *const usize);
            if owner != ctx.current_ref {
                if let Some(&owner_index) = ctx.indexes.get(&owner) {
                    ctx.targets.push(owner_index);
                    ctx.inside[owner_index as usize] =
                        ctx.inside[owner_index as usize].saturating_add(1);
                }
            }
        }
    }
}

/// Context passed to [`collect_field_reference`] while tracing an unreachable object on the slow
/// path to capture `(target_reference, field_metadata, via_part_address)`.
struct FieldCollect<'a> {
    found: &'a mut Vec<(usize, *const TraceField, usize)>,
    field: *const TraceField,
}

/// Visitor used on the slow path (`DetailedEdges` / fallback table walk): records each visited
/// reference alongside its [`TraceField`] and any part closure tagged by
/// [`visit_part_owner_if_same`].
unsafe extern "C" fn collect_field_reference(context: *mut u8, reference: *mut u8) {
    let collect = &mut *(context as *mut FieldCollect<'_>);
    let via_part = CURRENT_PART_VIA.with(Cell::get);
    collect
        .found
        .push((reference as usize, collect.field, via_part));
}

/// Walks a [`TraceFieldTable`] (and its superclass chain or fallback trace slot) for the live
/// object at `object_ref`, pushing `(target_reference, field_metadata, via_part_address)` into
/// `found` in exact trace order.
unsafe fn walk_trace_table(
    object_ref: usize,
    table: *const TraceFieldTable,
    found: &mut Vec<(usize, *const TraceField, usize)>,
) {
    let record = &*table;
    if !record.super_table.is_null() {
        walk_trace_table(object_ref, record.super_table, found);
    } else if !record.super_trace_slot.is_null() {
        let entry = *record.super_trace_slot;
        if entry != 0 {
            let trace: prism_object::TraceEntry = std::mem::transmute(entry);
            let mut ctx = FieldCollect {
                found,
                field: std::ptr::null(),
            };
            trace(
                object_ref as *const u8,
                collect_field_reference,
                &mut ctx as *mut FieldCollect<'_> as *mut u8,
            );
        }
    }
    let base = (object_ref as *const u8).add(record.base_offset as usize);
    for field in record.fields() {
        let field_ptr: *const TraceField = field;
        let address = base.add(field.offset as usize);
        match field.flags & TRACE_SLOT_KIND_MASK {
            TRACE_SLOT_POINTER => {
                let ptr = *(address as *const *mut u8);
                if !ptr.is_null() {
                    found.push((ptr as usize, field_ptr, 0));
                }
            }
            TRACE_SLOT_WORD => {
                let word = *(address as *const u64);
                let mut ctx = FieldCollect {
                    found,
                    field: field_ptr,
                };
                crate::word::prism_rt_word_trace(
                    word,
                    collect_field_reference,
                    &mut ctx as *mut FieldCollect<'_> as *mut u8,
                );
            }
            TRACE_SLOT_FUNCTION_OUTSIDE => {
                let ptr = *(address as *const *mut u8);
                let mut ctx = FieldCollect {
                    found,
                    field: field_ptr,
                };
                crate::function_value::prism_rt_trace_function_outside(
                    ptr,
                    collect_field_reference,
                    &mut ctx as *mut FieldCollect<'_> as *mut u8,
                );
            }
            TRACE_SLOT_GLUE => {
                if let Some(sub_trace) = field.sub_trace {
                    let mut ctx = FieldCollect {
                        found,
                        field: field_ptr,
                    };
                    sub_trace(
                        address,
                        collect_field_reference,
                        &mut ctx as *mut FieldCollect<'_> as *mut u8,
                    );
                }
            }
            _ => {}
        }
    }
}

/// D1's fast side-table reachability graph over a snapshot of live objects. Writes no count
/// word and allocates no field metadata or strings on a clean pass (`alive_count == len`).
struct Graph {
    indexes: PointerMap<u32>,
    flags: Vec<u8>,
    starts: Vec<u32>,
    targets: Vec<u32>,
    alive_count: usize,
}

/// One unreachable reference cycle SCC found by D1: its earliest-allocated (`ordinal`) member
/// index and all SCC member indexes.
struct CycleComponent {
    first: u32,
    members: Vec<u32>,
}

/// One traced edge out of an unreachable object, carrying its property metadata and (when the
/// edge represents an outside holder's implicit retention of a part closure's owner) the index
/// of the bypassed part closure (`via_part != NO_PART`).
#[derive(Clone, Copy)]
struct DetailedEdge {
    target: u32,
    field: *const TraceField,
    via_part: u32,
}

/// One step of an expanded shortest cycle path: either an object's property/capture edge
/// (`is_part_this == false`), or the synthetic `.this` step of a bypassed part closure
/// (`is_part_this == true`, treated like `TRACE_FIELD_THIS_CAPTURE` for D3 help selection).
#[derive(Clone, Copy)]
struct ExpandedStep {
    node: u32,
    field: *const TraceField,
    is_part_this: bool,
}

impl ExpandedStep {
    fn is_this_capture(&self) -> bool {
        if self.is_part_this {
            return true;
        }
        if self.field.is_null() {
            return false;
        }
        // SAFETY: `field` points at immutable static descriptor metadata.
        unsafe { (*self.field).flags & TRACE_FIELD_THIS_CAPTURE != 0 }
    }

    fn is_nullable_ref(&self) -> bool {
        if self.is_part_this || self.field.is_null() {
            return false;
        }
        // SAFETY: `field` points at immutable static descriptor metadata.
        unsafe { (*self.field).flags & TRACE_FIELD_NULLABLE_REF != 0 }
    }
}

/// Detailed property-attributed edges built only for `!alive` objects when D1 finds unreachable
/// cycles.
struct DetailedEdges {
    edges: HashMap<u32, Vec<DetailedEdge>>,
}

impl DetailedEdges {
    fn for_unreachable(graph: &Graph, live: &[LiveObject]) -> Self {
        let dead_estimate = live.len().saturating_sub(graph.alive_count);
        let mut edges: HashMap<u32, Vec<DetailedEdge>> = HashMap::with_capacity(dead_estimate);
        let mut raw: Vec<(usize, *const TraceField, usize)> = Vec::new();
        for (idx, object) in live.iter().enumerate() {
            if graph.is_alive(idx) || graph.flags[idx] & FLAG_DESTROYING != 0 {
                continue;
            }
            raw.clear();
            // SAFETY: object is live and not destroying; descriptor is valid for the run.
            unsafe {
                let table = trace_field_table(object.descriptor);
                if !table.is_null() {
                    let _guard = TraceGuard::enter(object.reference);
                    walk_trace_table(object.reference, table, &mut raw);
                } else if let Some(trace) = (*object.descriptor).trace {
                    let mut ctx = FieldCollect {
                        found: &mut raw,
                        field: std::ptr::null(),
                    };
                    let _guard = TraceGuard::enter(object.reference);
                    trace(
                        object.reference as *const u8,
                        collect_field_reference,
                        &mut ctx as *mut FieldCollect<'_> as *mut u8,
                    );
                }
                let mut list = Vec::with_capacity(raw.len());
                for &(held, field, via_addr) in &raw {
                    if let Some(&target) = graph.indexes.get(&held) {
                        let via_part = if via_addr != 0 {
                            graph.indexes.get(&via_addr).copied().unwrap_or(NO_PART)
                        } else {
                            NO_PART
                        };
                        list.push(DetailedEdge {
                            target,
                            field,
                            via_part,
                        });
                        if via_addr == 0 && graph.flags[target as usize] & FLAG_PART != 0 {
                            let owner = *(held as *const usize);
                            if owner != object.reference {
                                if let Some(&owner_index) = graph.indexes.get(&owner) {
                                    list.push(DetailedEdge {
                                        target: owner_index,
                                        field,
                                        via_part: target,
                                    });
                                }
                            }
                        }
                    }
                }
                edges.insert(idx as u32, list);
            }
        }
        DetailedEdges { edges }
    }

    /// Shortest expanded path from `first` back to itself within its SCC: direct edges cost 1
    /// step and part-closure shortcut edges (`via_part != NO_PART`) cost 2 steps (expanding into
    /// `holder .field -> () -> T .this -> owner`).
    fn shortest_cycle(&self, first: u32, component: &[u32]) -> Vec<ExpandedStep> {
        let target_comp = component[first as usize];
        let mut parent: HashMap<u32, (u32, *const TraceField, u32)> = HashMap::new();
        let mut cur: Vec<(u32, u32, *const TraceField, u32)> = Vec::new();
        let mut plus1: Vec<(u32, u32, *const TraceField, u32)> = Vec::new();
        let mut plus2: Vec<(u32, u32, *const TraceField, u32)> = Vec::new();

        if let Some(edges) = self.edges.get(&first) {
            for edge in edges {
                if edge.target == first || component[edge.target as usize] == target_comp {
                    if edge.via_part == NO_PART {
                        plus1.push((edge.target, first, edge.field, NO_PART));
                    } else {
                        plus2.push((edge.target, first, edge.field, edge.via_part));
                    }
                }
            }
        }

        let reconstruct = |from: u32,
                           field: *const TraceField,
                           via: u32,
                           parent: &HashMap<u32, (u32, *const TraceField, u32)>|
         -> Vec<ExpandedStep> {
            let mut raw = vec![(from, field, via)];
            let mut at = from;
            while at != first {
                let &(prev, prev_field, prev_via) = &parent[&at];
                raw.push((prev, prev_field, prev_via));
                at = prev;
            }
            raw.reverse();
            let mut steps = Vec::with_capacity(raw.len() * 2);
            for (node, f, v) in raw {
                steps.push(ExpandedStep {
                    node,
                    field: f,
                    is_part_this: false,
                });
                if v != NO_PART {
                    steps.push(ExpandedStep {
                        node: v,
                        field: std::ptr::null(),
                        is_part_this: true,
                    });
                }
            }
            steps
        };

        while !plus1.is_empty() || !plus2.is_empty() {
            std::mem::swap(&mut cur, &mut plus1);
            std::mem::swap(&mut plus1, &mut plus2);
            plus2.clear();
            for &(node, from, field, via) in &cur {
                if node == first {
                    return reconstruct(from, field, via, &parent);
                }
            }
            for &(node, from, field, via) in &cur {
                if parent.contains_key(&node) {
                    continue;
                }
                parent.insert(node, (from, field, via));
                if let Some(edges) = self.edges.get(&node) {
                    for edge in edges {
                        if edge.target == first || component[edge.target as usize] == target_comp {
                            if edge.via_part == NO_PART {
                                plus1.push((edge.target, node, edge.field, NO_PART));
                            } else {
                                plus2.push((edge.target, node, edge.field, edge.via_part));
                            }
                        }
                    }
                }
            }
            cur.clear();
        }
        vec![ExpandedStep {
            node: first,
            field: std::ptr::null(),
            is_part_this: false,
        }]
    }

    /// Returns `cycle.members` augmented with every distinct bypassed part closure (`via_part`)
    /// participating in an edge between two members of `cycle`'s SCC.
    fn expanded_members(&self, cycle: &CycleComponent, component: &[u32]) -> Vec<u32> {
        let mut members = cycle.members.clone();
        let mut set: HashSet<u32> = cycle.members.iter().copied().collect();
        let target_comp = component[cycle.first as usize];
        for &u in &cycle.members {
            if let Some(edges) = self.edges.get(&u) {
                for edge in edges {
                    if edge.via_part != NO_PART
                        && component[edge.target as usize] == target_comp
                        && set.insert(edge.via_part)
                    {
                        members.push(edge.via_part);
                    }
                }
            }
        }
        members
    }
}

impl Graph {
    #[inline(always)]
    fn is_alive(&self, idx: usize) -> bool {
        self.flags[idx] & FLAG_ALIVE != 0
    }

    fn of_live(live: &[LiveObject]) -> Graph {
        let count = live.len();
        let mut indexes: PointerMap<u32> =
            PointerMap::with_capacity_and_hasher(count, Default::default());
        let mut expected_rc = Vec::with_capacity(count);
        let mut flags = Vec::with_capacity(count);

        // Pass 1: read each live object's count word once, sequentially, caching `PART_FLAG`,
        // `DESTROYING_BIT`, and external-root flags so Pass 2 avoids re-reading target headers.
        for (idx, object) in live.iter().enumerate() {
            indexes.insert(object.reference, idx as u32);
            // SAFETY: every object in `live` is live and `DESTRUCTION.active` was checked false.
            let count_word = unsafe { (*ObjectHeader::of(object.reference as *mut u8)).count };
            let mut f = 0u8;
            if count_word & PART_FLAG != 0 {
                f |= FLAG_PART;
            }
            let rc = reference_count(count_word);
            if count_word & DESTROYING_BIT != 0 {
                // Do not trace an object mid-destruction: its fields may be half-dropped, and
                // leaving its remaining children untraced keeps their inside count below their
                // real count so they stay safely alive as outside roots too.
                f |= FLAG_DESTROYING | FLAG_EXTERNAL_ROOT;
            } else if count_word & (STATIC_BIT | FRAME_BIT) != 0 || rc >= u32::MAX as u64 {
                f |= FLAG_EXTERNAL_ROOT;
            }
            flags.push(f);
            expected_rc.push(rc.min(u32::MAX as u64) as u32);
        }

        // Pass 2: call each live object's compiled trace entry directly into `targets` and
        // `inside` without walking `TraceFieldTable` or allocating per-edge metadata.
        let mut starts = Vec::with_capacity(count + 1);
        let mut targets = Vec::with_capacity(count.saturating_mul(2));
        let mut inside = vec![0u32; count];
        let mut fallback_fields: Vec<(usize, *const TraceField, usize)> = Vec::new();
        for (idx, object) in live.iter().enumerate() {
            starts.push(targets.len() as u32);
            if flags[idx] & FLAG_DESTROYING != 0 {
                continue;
            }
            // SAFETY: object is live and not destroying; descriptor is valid for the run.
            unsafe {
                let desc = &*object.descriptor;
                if let Some(trace) = desc.trace {
                    let mut ctx = FastTraceCtx {
                        indexes: &indexes,
                        flags: &flags,
                        targets: &mut targets,
                        inside: &mut inside,
                        current_ref: object.reference,
                    };
                    let _guard = TraceGuard::enter(object.reference);
                    trace(
                        object.reference as *const u8,
                        collect_fast_reference,
                        &mut ctx as *mut FastTraceCtx<'_> as *mut u8,
                    );
                } else {
                    let table = trace_field_table(object.descriptor);
                    if !table.is_null() {
                        fallback_fields.clear();
                        let _guard = TraceGuard::enter(object.reference);
                        walk_trace_table(object.reference, table, &mut fallback_fields);
                        drop(_guard);
                        for &(held, _, via_part) in &fallback_fields {
                            if let Some(&target) = indexes.get(&held) {
                                targets.push(target);
                                inside[target as usize] = inside[target as usize].saturating_add(1);
                                if via_part == 0 && flags[target as usize] & FLAG_PART != 0 {
                                    let owner = *(held as *const usize);
                                    if owner != object.reference {
                                        if let Some(&owner_index) = indexes.get(&owner) {
                                            targets.push(owner_index);
                                            inside[owner_index as usize] =
                                                inside[owner_index as usize].saturating_add(1);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        starts.push(targets.len() as u32);

        // Pass 3: D1 side-table reachability — any live object whose reference count exceeds its
        // inside count (or is static / frame / destroying) is an outside root; mark everything
        // reachable from outside roots alive. Writes no count word.
        let mut alive_count = 0usize;
        let mut queue: Vec<u32> = Vec::new();
        for idx in 0..count {
            if flags[idx] & FLAG_EXTERNAL_ROOT != 0 || expected_rc[idx] > inside[idx] {
                flags[idx] |= FLAG_ALIVE;
                alive_count += 1;
                queue.push(idx as u32);
            }
        }
        while let Some(node) = queue.pop() {
            let start = starts[node as usize] as usize;
            let end = starts[node as usize + 1] as usize;
            for &held in &targets[start..end] {
                if flags[held as usize] & FLAG_ALIVE == 0 {
                    flags[held as usize] |= FLAG_ALIVE;
                    alive_count += 1;
                    queue.push(held);
                }
            }
        }

        Graph {
            indexes,
            flags,
            starts,
            targets,
            alive_count,
        }
    }

    fn len(&self) -> usize {
        self.starts.len() - 1
    }

    fn held_by(&self, object: u32) -> &[u32] {
        let (start, end) = (
            self.starts[object as usize],
            self.starts[object as usize + 1],
        );
        &self.targets[start as usize..end as usize]
    }

    /// Each unreachable reference cycle SCC, ordered by its earliest-allocated (`ordinal`) object:
    /// each strongly connected component of two or more `!alive` objects, or one `!alive` object
    /// that holds itself, with the component each `!alive` object is in. Tarjan's algorithm with
    /// an explicit stack, so that a chain of a million objects does not overflow the stack.
    fn cycles(&self, live: &[LiveObject]) -> (Vec<CycleComponent>, Vec<u32>) {
        const UNSEEN: u32 = u32::MAX;
        let count = self.len();
        let mut index = vec![UNSEEN; count];
        let mut low = vec![0u32; count];
        let mut component = vec![UNSEEN; count];
        let mut on_stack = vec![false; count];
        let mut stack: Vec<u32> = Vec::new();
        let mut visiting: Vec<(u32, u32)> = Vec::new();
        let mut next_index = 0u32;
        let mut components = 0u32;
        let mut cycles = Vec::new();
        for root in 0..count as u32 {
            if self.is_alive(root as usize) || index[root as usize] != UNSEEN {
                continue;
            }
            visiting.push((root, self.starts[root as usize]));
            while let Some(&mut (object, ref mut position)) = visiting.last_mut() {
                if *position == self.starts[object as usize] && index[object as usize] == UNSEEN {
                    index[object as usize] = next_index;
                    low[object as usize] = next_index;
                    next_index += 1;
                    stack.push(object);
                    on_stack[object as usize] = true;
                }
                if *position < self.starts[object as usize + 1] {
                    let held = self.targets[*position as usize];
                    *position += 1;
                    if self.is_alive(held as usize) {
                        continue;
                    }
                    if index[held as usize] == UNSEEN {
                        visiting.push((held, self.starts[held as usize]));
                    } else if on_stack[held as usize] {
                        low[object as usize] = low[object as usize].min(index[held as usize]);
                    }
                    continue;
                }
                visiting.pop();
                if let Some(&(holder, _)) = visiting.last() {
                    low[holder as usize] = low[holder as usize].min(low[object as usize]);
                }
                if low[object as usize] != index[object as usize] {
                    continue;
                }
                // `object` is the root of a component: everything above it on the stack.
                let mut members = Vec::new();
                let mut first = object;
                let mut first_ordinal = live[object as usize].ordinal;
                loop {
                    let member = stack.pop().expect("the component's root is on the stack");
                    on_stack[member as usize] = false;
                    component[member as usize] = components;
                    let ordinal = live[member as usize].ordinal;
                    if ordinal < first_ordinal {
                        first = member;
                        first_ordinal = ordinal;
                    }
                    members.push(member);
                    if member == object {
                        break;
                    }
                }
                if members.len() > 1 || self.held_by(object).contains(&object) {
                    cycles.push(CycleComponent { first, members });
                }
                components += 1;
            }
        }
        cycles.sort_unstable_by_key(|cycle| live[cycle.first as usize].ordinal);
        (cycles, component)
    }

    /// Total allocation bytes of `members` and every unreachable (`!alive`) traced object
    /// reachable from them (D3: "B bytes with what they hold"). Note: `NO_CYCLE_FLAG` leaf fields
    /// (such as `String` or `IntArray`) are not visited by class trace entries.
    fn retained_bytes(
        &self,
        members: &[u32],
        live: &[LiveObject],
        seen: &mut HashSet<u32>,
    ) -> usize {
        seen.clear();
        let mut stack: Vec<u32> = Vec::with_capacity(members.len());
        let mut total = 0usize;
        for &member in members {
            if seen.insert(member) {
                stack.push(member);
            }
        }
        while let Some(node) = stack.pop() {
            let object = &live[node as usize];
            // SAFETY: every object in `live` is live with a valid descriptor.
            let bytes = unsafe {
                let desc = &*object.descriptor;
                desc.object_alignment() + contents_size(object.reference as *const u8, desc)
            };
            total += bytes;
            for &held in self.held_by(node) {
                if !self.is_alive(held as usize) && seen.insert(held) {
                    stack.push(held);
                }
            }
        }
        total
    }
}

/// Formats one expanded shortest cycle path as `<Type> (<site>) [.<prop>] -> ...`, cut after
/// [`REPORTED_PATH`] objects with ` -> ...`.
fn format_cycle_path(live: &[LiveObject], first: u32, path: &[ExpandedStep]) -> String {
    let mut names: Vec<String> = path
        .iter()
        .take(REPORTED_PATH)
        .map(|step| {
            let base = format_object_label(&live[step.node as usize]);
            if step.is_part_this {
                return format!("{} .this", base);
            }
            // SAFETY: `field` is null or points at immutable static descriptor metadata.
            let prop = if step.field.is_null() {
                ""
            } else {
                unsafe { (*step.field).name() }
            };
            if prop.is_empty() {
                base
            } else {
                format!("{} .{}", base, prop)
            }
        })
        .collect();
    names.push(if path.len() > REPORTED_PATH {
        "...".to_string()
    } else {
        format_object_label(&live[first as usize])
    });
    names.join(" -> ")
}

/// Formats D3's `= help:` line for `path`, choosing the last nullable class/interface property
/// or lambda `this`-capture visible within [`REPORTED_PATH`] first, falling back to later steps
/// past `...` if none of the visible steps qualifies.
fn format_help_line(live: &[LiveObject], path: &[ExpandedStep]) -> String {
    fn pick(slice: &[ExpandedStep]) -> Option<&ExpandedStep> {
        slice
            .iter()
            .rev()
            .find(|step| step.is_this_capture() || step.is_nullable_ref())
    }
    let visible = path.len().min(REPORTED_PATH);
    let chosen = pick(&path[..visible]).or_else(|| pick(&path[visible..]));
    match chosen {
        Some(step) if step.is_this_capture() => {
            "  = help: mark one reference of the cycle '@Weak', for example '@Weak { ... }', or clear it when the owner is done".to_string()
        }
        Some(step) => {
            // SAFETY: `field` and `descriptor` point at immutable static metadata.
            let (prop, ty) = unsafe {
                (
                    (*step.field).name(),
                    (*live[step.node as usize].descriptor).name(),
                )
            };
            format!(
                "  = help: mark one reference of the cycle '@Weak', for example '{}' of '{}', or clear it when the owner is done",
                prop, ty
            )
        }
        None => {
            "  = help: mark one reference of the cycle '@Weak', or clear it when the owner is done".to_string()
        }
    }
}

/// Appends the lines of the reference cycles among `live`, if any: how many, then at most
/// [`REPORTED_CYCLES`] of them in order of their first-made objects, each a shortest path from
/// that object back to itself, cut after [`REPORTED_PATH`] objects.
fn cycle_lines(live: &[LiveObject], lines: &mut Vec<String>) {
    // While destruction is active on this thread, queued objects hold link pointers in their
    // count words and the destroying object has half-dropped fields: skip analysis safely.
    if DESTRUCTION.with(|destruction| destruction.active.get()) {
        return;
    }
    let graph = Graph::of_live(live);
    if graph.alive_count == live.len() {
        return;
    }
    let (cycles, component) = graph.cycles(live);
    if cycles.is_empty() {
        return;
    }
    let detailed = DetailedEdges::for_unreachable(&graph, live);
    lines.push(format!(
        "allocation check: reference cycles: {}",
        cycles.len()
    ));
    for cycle in cycles.iter().take(REPORTED_CYCLES) {
        let path = detailed.shortest_cycle(cycle.first, &component);
        lines.push(format!("  {}", format_cycle_path(live, cycle.first, &path)));
    }
    if cycles.len() > REPORTED_CYCLES {
        lines.push(format!("  ... and {} more", cycles.len() - REPORTED_CYCLES));
    }
}

/// Runs D1's side-table reachability pass over all tracked live objects and returns D3's
/// formatted report for any newly unreachable reference cycles, remembering every reported
/// object address until it is freed so each cycle is reported only once per session.
///
/// Frees nothing, writes no count word, allocates no per-object `String`s or sorts on a clean
/// pass, and returns `None` when object tracking is off, destruction is active on this thread,
/// or no new cycle is found.
///
/// # Preconditions
///
/// - **Program-thread / quiescence:** Must be called either on the program thread that owns the
///   current run (between frames / at an idle safe point, outside destruction) or after the
///   program thread has finished (`finish()` called) and no thread is mutating object headers or
///   fields. Panics if called from another thread while a run is active.
/// - **Live descriptors:** The owning `Program` / `CompiledProgram` (and its JIT modules holding
///   `TypeDescriptor`s and `TraceFieldTable`s) must still be alive for the duration of the call.
pub fn report_new_cycles() -> Option<String> {
    if !tracking_objects()
        || DESTRUCTION.with(|destruction| destruction.active.get())
        || ANALYZING.with(Cell::get)
    {
        return None;
    }
    let _analyzing = AnalyzingGuard::enter();
    let current = std::thread::current().id();
    let (live, can_analyze) = with_objects(|objects| {
        let can_analyze = !objects.run_active || objects.owner_thread == Some(current);
        if !can_analyze {
            return (Vec::new(), false);
        }
        let Some(table) = &objects.live else {
            objects.doubling_threshold = next_doubling_threshold(0);
            return (Vec::new(), true);
        };
        objects.doubling_threshold = next_doubling_threshold(table.len());
        let mut snapshot = Vec::with_capacity(table.len());
        for (&reference, record) in table.iter() {
            snapshot.push(LiveObject {
                reference,
                descriptor: record.descriptor,
                site: record.site,
                ordinal: record.ordinal,
            });
        }
        (snapshot, true)
    });
    assert!(
        can_analyze,
        "report_new_cycles must run on the program thread or after the program has finished"
    );
    CYCLE_PASSES.fetch_add(1, Ordering::Relaxed);
    if live.is_empty() {
        return None;
    }
    let graph = Graph::of_live(&live);
    if graph.alive_count == live.len() {
        return None;
    }
    let (cycles, component) = graph.cycles(&live);
    if cycles.is_empty() {
        return None;
    }
    let detailed = DetailedEdges::for_unreachable(&graph, &live);
    let already_reported = with_objects(|objects| objects.reported.clone().unwrap_or_default());
    let mut blocks = Vec::new();
    let mut newly_reported = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();
    for cycle in &cycles {
        let members = detailed.expanded_members(cycle, &component);
        let has_new = members
            .iter()
            .any(|&member| !already_reported.contains(&live[member as usize].reference));
        if !has_new {
            continue;
        }
        let bytes = graph.retained_bytes(&members, &live, &mut seen);
        let path = detailed.shortest_cycle(cycle.first, &component);
        let count = members.len();
        let header = if count == 1 {
            format!(
                "cycle: 1 object that keeps itself alive ({} bytes with what it holds)",
                bytes
            )
        } else {
            format!(
                "cycle: {} objects that only each other keep alive ({} bytes with what it holds)",
                count, bytes
            )
        };
        let path_line = format!("  {}", format_cycle_path(&live, cycle.first, &path));
        let help_line = format_help_line(&live, &path);
        blocks.push(format!("{}\n{}\n{}", header, path_line, help_line));
        for &member in &members {
            newly_reported.push(live[member as usize].reference);
        }
    }
    if blocks.is_empty() {
        return None;
    }
    with_objects(|objects| {
        let reported = objects.reported.get_or_insert_with(PointerSet::default);
        for address in newly_reported {
            reported.insert(address);
        }
    });
    Some(blocks.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static DROPPED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn count_drop(_: *mut u8) {
        DROPPED.fetch_add(1, Ordering::SeqCst);
    }

    static COUNTED: TypeDescriptor = TypeDescriptor {
        drop: Some(count_drop),
        ..TypeDescriptor::new("Counted", 8, 8, [1; 32])
    };

    /// A runtime error in a hook ends a run in the middle of a destruction, with objects
    /// queued. The next run on that thread destroys objects again: `start` forgets the state.
    #[test]
    fn a_new_run_forgets_an_interrupted_destruction() {
        let _lock = crate::test_lock();
        crate::start(Vec::new(), true);
        DROPPED.store(0, Ordering::SeqCst);
        // SAFETY: each object is released once, on this thread.
        unsafe {
            // A destruction that never finished: an object is queued behind it for ever.
            DESTRUCTION.with(|destruction| destruction.active.set(true));
            let queued = prism_rt_object_allocate(&COUNTED, std::ptr::null());
            prism_rt_object_release(queued);
            assert_eq!(DROPPED.load(Ordering::SeqCst), 0, "queued, not destroyed");
            assert_eq!((*ObjectHeader::of(queued)).count, 0, "the last link");
            DESTRUCTION.with(|destruction| {
                assert_eq!(destruction.first.get(), queued);
                assert_eq!(destruction.last.get(), queued);
            });

            crate::start(Vec::new(), true);
            DESTRUCTION.with(|destruction| {
                assert!(!destruction.active.get());
                assert!(destruction.first.get().is_null());
                assert!(destruction.last.get().is_null());
            });
            let object = prism_rt_object_allocate(&COUNTED, std::ptr::null());
            prism_rt_object_release(object);
            assert_eq!(DROPPED.load(Ordering::SeqCst), 1, "destroyed at once");
        }
        assert_eq!(crate::allocation_statistics().live_allocations, 0);
        crate::start(Vec::new(), false);
    }

    /// The queue is first in, first out, and empty again when the outermost release returns.
    #[test]
    fn the_queue_is_emptied_in_order() {
        static ORDER: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
        /// The contents: a number, then three references or nulls released in order.
        unsafe extern "C" fn drop_holder(value: *mut u8) {
            let words = value as *const u64;
            ORDER.lock().unwrap().push(*words);
            for index in 1..4 {
                let held = *words.add(index) as *mut u8;
                if !held.is_null() {
                    prism_rt_object_release(held);
                }
            }
        }
        static HOLDER: TypeDescriptor = TypeDescriptor {
            drop: Some(drop_holder),
            ..TypeDescriptor::new("Holder", 32, 8, [2; 32])
        };
        unsafe fn holder(number: u64, held: [*mut u8; 3]) -> *mut u8 {
            let object = prism_rt_object_allocate(&HOLDER, std::ptr::null());
            let words = object as *mut u64;
            *words = number;
            for (index, held) in held.into_iter().enumerate() {
                *words.add(index + 1) = held as u64;
            }
            object
        }
        let _lock = crate::test_lock();
        crate::start(Vec::new(), true);
        ORDER.lock().unwrap().clear();
        let null = std::ptr::null_mut();
        // SAFETY: each object holds the only reference to those it names.
        unsafe {
            // 1 holds 2, 3 and 4; 2 holds 5 and 6; 3 holds 7; 5 holds 8.
            let eight = holder(8, [null; 3]);
            let seven = holder(7, [null; 3]);
            let six = holder(6, [null; 3]);
            let five = holder(5, [eight, null, null]);
            let four = holder(4, [null; 3]);
            let three = holder(3, [seven, null, null]);
            let two = holder(2, [five, six, null]);
            let one = holder(1, [two, three, four]);
            prism_rt_object_release(one);
        }
        // Level by level, each level in the order its last references were dropped.
        assert_eq!(*ORDER.lock().unwrap(), vec![1, 2, 3, 4, 5, 6, 7, 8]);
        DESTRUCTION.with(|destruction| {
            assert!(!destruction.active.get());
            assert!(destruction.first.get().is_null());
            assert!(destruction.last.get().is_null());
        });
        assert_eq!(crate::allocation_statistics().live_allocations, 0);
        crate::start(Vec::new(), false);
    }

    /// Task 2.2 (D1): while destruction is active on the calling thread (`DESTRUCTION.active`),
    /// queued dead objects have link pointers in their count words. The cycle analysis must bail
    /// out safely without reading overwritten count words or reporting false cycles.
    #[test]
    fn cycle_analysis_skips_while_destruction_is_active() {
        static SITE: Location = Location::new("destroy.prism", 1, 1);
        unsafe extern "C" fn trace_self(
            value: *const u8,
            visit: prism_object::VisitFunction,
            context: *mut u8,
        ) {
            let next = *(value as *const *mut u8);
            if !next.is_null() {
                visit(context, next);
            }
        }
        static NODE: TypeDescriptor = TypeDescriptor {
            drop: Some(count_drop),
            trace: Some(trace_self),
            ..TypeDescriptor::new("Node", 8, 8, [9; 32])
        };

        let _lock = crate::test_lock();
        crate::start(Vec::new(), true);
        DROPPED.store(0, Ordering::SeqCst);
        unsafe {
            // Build an unreachable self-cycle.
            let cycle = prism_rt_object_allocate(&NODE, &SITE);
            *(cycle as *mut *mut u8) = cycle;
            // Simulate active destruction with two queued objects whose count words are link
            // pointers (`q1.count = q2`, `q2.count = 0`).
            DESTRUCTION.with(|destruction| destruction.active.set(true));
            let q1 = prism_rt_object_allocate(&NODE, &SITE);
            *(q1 as *mut *mut u8) = std::ptr::null_mut();
            let q2 = prism_rt_object_allocate(&NODE, &SITE);
            *(q2 as *mut *mut u8) = std::ptr::null_mut();
            prism_rt_object_release(q1);
            prism_rt_object_release(q2);
            let q1_link = (*ObjectHeader::of(q1)).count;
            let q2_link = (*ObjectHeader::of(q2)).count;
            assert_eq!(q1_link, q2.expose_provenance() as u64);
            assert_eq!(q2_link, 0);

            // Running `object_report()` during active destruction skips cycle analysis safely
            // and leaves queued count words intact.
            let report = object_report().expect("live objects exist");
            assert!(
                !report.contains("reference cycles"),
                "cycle analysis must skip while DESTRUCTION.active is set: {report}"
            );
            assert_eq!((*ObjectHeader::of(q1)).count, q1_link);
            assert_eq!((*ObjectHeader::of(q2)).count, q2_link);

            // Reset destruction state cleanly.
            clear_destruction();
        }
        crate::start(Vec::new(), false);
    }
}
