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
    TRACE_SLOT_GLUE, TRACE_SLOT_KIND_MASK, TRACE_SLOT_POINTER, TRACE_SLOT_WORD,
};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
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
    /// While `Graph::of` traces an object, holds its reference address (0 outside `Graph::of`).
    /// Used by `prism_rt_word_trace` and `prism_rt_trace_function_outside` so that a part closure
    /// held by an outside object (`holder != owner`) does not double-count `owner` in D1's inside
    /// reference counts, while `holder == owner` (through `Any?` or a struct field) still visits
    /// `owner` once.
    static CURRENT_TRACED_OBJECT: Cell<usize> = const { Cell::new(0) };
}

/// Whether `prism_rt_word_trace` / `prism_rt_trace_function_outside` should visit a part
/// closure's `owner` directly: always true outside `Graph::of`, and true inside `Graph::of` only
/// when `owner` is the object currently being traced (for `holder != owner`, `Graph::of` adds
/// `owner` once for every part-closure edge).
#[inline]
pub(crate) fn should_visit_part_owner(owner: usize) -> bool {
    let current = CURRENT_TRACED_OBJECT.with(Cell::get);
    current == 0 || current == owner
}

/// Restores [`CURRENT_TRACED_OBJECT`] to 0 when leaving a trace call.
struct TraceGuard;

impl TraceGuard {
    fn enter(reference: usize) -> Self {
        CURRENT_TRACED_OBJECT.with(|cell| cell.set(reference));
        TraceGuard
    }
}

impl Drop for TraceGuard {
    fn drop(&mut self) {
        CURRENT_TRACED_OBJECT.with(|cell| cell.set(0));
    }
}

/// Forgets the calling thread's destruction state: a new run starts with no object being
/// destroyed and none queued, whatever a runtime error left behind in an earlier one.
pub(crate) fn clear_destruction() {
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
    let allocation = if !checking() && !crate::allocation_counter::is_enabled() && is_small(record)
    {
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
    if tracking_objects() {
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
    // A static object is never destroyed, even if a count bug brought its count to zero.
    if (*header).count & STATIC_BIT != 0 {
        return;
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
    let allocation = if !checking()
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
    if tracking_objects() {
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
    if tracking_objects() {
        forget_object(reference);
    }
    let alignment = descriptor.object_alignment();
    let size = contents_size(reference, descriptor);
    if !checking()
        && !crate::allocation_counter::is_enabled()
        && alignment <= OBJECT_ALIGNMENT
        && size <= crate::pool::SMALL_LIMIT - HEADER_SIZE
        && crate::pool::push_program_block(reference.sub(HEADER_SIZE), HEADER_SIZE + size)
    {
        return;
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
fn tracking_objects() -> bool {
    crate::allocation::is_tracking_objects()
}

/// Incremented on every tracked object allocation or destruction so a session knows whether
/// anything changed since the last cycle pass (D2 of `cycle-reports`).
static ACTIVITY: AtomicU64 = AtomicU64::new(0);

/// How many tracked object allocations and destructions have happened in this run.
pub fn object_activity() -> u64 {
    ACTIVITY.load(Ordering::Relaxed)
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
    activity: u64,
    /// For each object foreign code holds through the table's `hold`, each holder's label and
    /// how many references it holds.
    held: Option<PointerMap<Vec<(String, usize)>>>,
    /// Addresses of objects already reported in a live/session cycle report (D3 of
    /// `cycle-reports`), cleared when each object is freed or a new run starts.
    reported: Option<PointerSet>,
}

static OBJECTS: Mutex<ObjectTable> = Mutex::new(ObjectTable {
    live: None,
    made: 0,
    activity: 0,
    held: None,
    reported: None,
});

fn with_objects<T>(f: impl FnOnce(&mut ObjectTable) -> T) -> T {
    // A poisoned lock only means an earlier panic of the host; the table is still usable.
    let mut objects = OBJECTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut objects)
}

/// Forgets the objects an earlier run recorded: a new run starts with none.
pub(crate) fn clear_objects() {
    ACTIVITY.store(0, Ordering::Relaxed);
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
        objects.activity = 0;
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
/// the path every run takes.
#[cold]
#[inline(never)]
fn record_object(reference: *mut u8, descriptor: *const TypeDescriptor, site: *const Location) {
    let thread = checking().then(|| std::thread::current().id());
    with_objects(|objects| {
        let ordinal = objects.made;
        objects.made += 1;
        objects.activity += 1;
        ACTIVITY.store(objects.activity, Ordering::Relaxed);
        objects.live.get_or_insert_with(PointerMap::default).insert(
            reference as usize,
            ObjectRecord {
                descriptor,
                site,
                ordinal,
                thread,
            },
        );
    })
}

/// Forgets an object that is destroyed, and what foreign code held of it. Out of line, like
/// [`record_object`].
#[cold]
#[inline(never)]
fn forget_object(reference: *mut u8) {
    with_objects(|objects| {
        objects.activity += 1;
        ACTIVITY.store(objects.activity, Ordering::Relaxed);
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

/// A live object as the report sees it.
struct Leaked {
    reference: usize,
    descriptor: *const TypeDescriptor,
    name: String,
    site: Site,
}

/// The visitor the report gives trace entries: it collects the references a value holds.
unsafe extern "C" fn collect_reference(context: *mut u8, reference: *mut u8) {
    (*(context as *mut Vec<usize>)).push(reference as usize);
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
    let (leaked, held) = with_objects(|objects| {
        let mut records: Vec<(&usize, &ObjectRecord)> =
            objects.live.iter().flat_map(|live| live.iter()).collect();
        records.sort_by_key(|(_, record)| record.ordinal);
        let leaked: Vec<Leaked> = records
            .into_iter()
            .map(|(reference, record)| {
                // SAFETY: a live object's descriptor and site are valid for the run.
                let (name, site) = unsafe {
                    (
                        (*record.descriptor).name().to_string(),
                        Site::of(record.site),
                    )
                };
                Leaked {
                    reference: *reference,
                    descriptor: record.descriptor,
                    name,
                    site,
                }
            })
            .collect();
        let held: PointerMap<Vec<(String, usize)>> =
            objects.held.as_ref().cloned().unwrap_or_default();
        (leaked, held)
    });
    if leaked.is_empty() {
        return None;
    }
    let mut lines = vec![format!(
        "allocation check: objects still live at exit: {}",
        leaked.len()
    )];
    // Sorted by type name, then by site: a site sorts before "foreign code".
    let mut groups: BTreeMap<(String, Site), usize> = BTreeMap::new();
    for object in &leaked {
        *groups
            .entry((object.name.clone(), object.site.clone()))
            .or_default() += 1;
    }
    let texts: Vec<(String, usize)> = groups
        .iter()
        .map(|((name, site), count)| (format!("{}, {}", name, site.created()), *count))
        .collect();
    push_groups(&texts, &mut lines);

    // The references foreign code holds, by type, site and holder.
    let mut holders: BTreeMap<(String, Site, String), usize> = BTreeMap::new();
    let mut references = 0;
    for object in &leaked {
        for (label, count) in held.get(&object.reference).into_iter().flatten() {
            *holders
                .entry((object.name.clone(), object.site.clone(), label.clone()))
                .or_default() += count;
            references += count;
        }
    }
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

    cycle_lines(&leaked, &mut lines);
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

/// Context passed to [`collect_field_reference`] while tracing a single named [`TraceField`].
struct FieldCollect<'a> {
    found: &'a mut Vec<(usize, *const TraceField)>,
    field: *const TraceField,
}

/// Visitor used while walking a [`TraceFieldTable`]: records each visited reference alongside
/// the [`TraceField`] whose slot produced it.
unsafe extern "C" fn collect_field_reference(context: *mut u8, reference: *mut u8) {
    let collect = &mut *(context as *mut FieldCollect<'_>);
    collect.found.push((reference as usize, collect.field));
}

/// Walks a [`TraceFieldTable`] (and its superclass chain or fallback trace slot) for the live
/// object at `object_ref`, pushing `(target_reference, field_metadata)` into `found` in exact
/// trace order.
unsafe fn walk_trace_table(
    object_ref: usize,
    table: *const TraceFieldTable,
    found: &mut Vec<(usize, *const TraceField)>,
) {
    let record = &*table;
    if !record.super_table.is_null() {
        walk_trace_table(object_ref, record.super_table, found);
    } else if !record.super_trace_slot.is_null() {
        let entry = *record.super_trace_slot;
        if entry != 0 {
            let trace: prism_object::TraceEntry = std::mem::transmute(entry);
            let mut raw = Vec::new();
            trace(
                object_ref as *const u8,
                collect_reference,
                &mut raw as *mut Vec<usize> as *mut u8,
            );
            for reference in raw {
                found.push((reference, std::ptr::null()));
            }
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
                    found.push((ptr as usize, field_ptr));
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

/// The references among live objects and D1's side-table reachability state: for each object, by
/// its index in the order they were made, the indexes of the live objects it holds (and optional
/// `TraceField` metadata per edge), in trace order, and whether the object is reachable from an
/// outside root (`alive`). Writes no count word.
struct Graph {
    starts: Vec<u32>,
    targets: Vec<u32>,
    edge_fields: Vec<*const TraceField>,
    alive: Vec<bool>,
}

/// One unreachable reference cycle SCC found by D1: its first-made member index and all member
/// indexes in the SCC.
struct CycleComponent {
    first: u32,
    members: Vec<u32>,
}

impl Graph {
    fn of(leaked: &[Leaked]) -> Graph {
        let count = leaked.len();
        let mut indexes: PointerMap<u32> =
            PointerMap::with_capacity_and_hasher(count, Default::default());
        for (index, object) in leaked.iter().enumerate() {
            indexes.insert(object.reference, index as u32);
        }
        let mut starts = Vec::with_capacity(count + 1);
        let mut targets = Vec::new();
        let mut edge_fields: Vec<*const TraceField> = Vec::new();
        let mut inside = vec![0u64; count];
        let mut external_root = vec![false; count];
        let mut found: Vec<usize> = Vec::new();
        let mut found_fields: Vec<(usize, *const TraceField)> = Vec::new();
        for (idx, object) in leaked.iter().enumerate() {
            starts.push(targets.len() as u32);
            // SAFETY: the object is live (and `DESTRUCTION.active` was checked false by the
            // caller), so its header and descriptor are valid; we only read the count word.
            unsafe {
                let count_word = (*ObjectHeader::of(object.reference as *mut u8)).count;
                if count_word & (STATIC_BIT | FRAME_BIT | DESTROYING_BIT) != 0 {
                    external_root[idx] = true;
                    // Do not trace an object mid-destruction: its fields may be half-dropped, and
                    // leaving its remaining children untraced keeps their inside count below their
                    // real count so they stay safely alive as outside roots too.
                    if count_word & DESTROYING_BIT != 0 {
                        continue;
                    }
                }
                found_fields.clear();
                let table = trace_field_table(object.descriptor);
                if !table.is_null() {
                    let _guard = TraceGuard::enter(object.reference);
                    walk_trace_table(object.reference, table, &mut found_fields);
                    drop(_guard);
                } else if let Some(trace) = (*object.descriptor).trace {
                    found.clear();
                    let _guard = TraceGuard::enter(object.reference);
                    trace(
                        object.reference as *const u8,
                        collect_reference,
                        &mut found as *mut Vec<usize> as *mut u8,
                    );
                    drop(_guard);
                    for &held in &found {
                        found_fields.push((held, std::ptr::null()));
                    }
                }
                // A reference to an object the check does not know (a static one, or one
                // made before the run) is no edge. An outside reference to a part closure
                // also retains the part closure's owner (D11 of `shared-function-values`), so
                // add an edge and inside-count to `owner` when the holder is not `owner`
                // itself; outside paths inside `owner` (such as an `Any?` or struct field
                // holding `owner`'s own part closure) visit `owner` directly from their trace
                // entry via `should_visit_part_owner`.
                for &(held, field) in &found_fields {
                    if let Some(&target) = indexes.get(&held) {
                        targets.push(target);
                        edge_fields.push(field);
                        inside[target as usize] += 1;
                        let header = ObjectHeader::of(held as *mut u8);
                        if (*header).count & PART_FLAG != 0 {
                            let owner = *(held as *const usize);
                            if owner != object.reference {
                                if let Some(&owner_index) = indexes.get(&owner) {
                                    targets.push(owner_index);
                                    edge_fields.push(field);
                                    inside[owner_index as usize] += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        starts.push(targets.len() as u32);

        // D1 side-table reachability: any live object whose reference count exceeds its inside
        // count (or is static / frame / destroying) is held from outside; mark everything
        // reachable from outside roots alive. Writes no count word.
        let mut alive = vec![false; count];
        let mut queue: Vec<u32> = Vec::new();
        for (idx, object) in leaked.iter().enumerate() {
            // SAFETY: header is valid for every live object in `leaked`.
            let count_word = unsafe { (*ObjectHeader::of(object.reference as *mut u8)).count };
            let rc = reference_count(count_word);
            if external_root[idx] || rc > inside[idx] {
                alive[idx] = true;
                queue.push(idx as u32);
            }
        }
        while let Some(node) = queue.pop() {
            let start = starts[node as usize] as usize;
            let end = starts[node as usize + 1] as usize;
            for &held in &targets[start..end] {
                if !alive[held as usize] {
                    alive[held as usize] = true;
                    queue.push(held);
                }
            }
        }

        Graph {
            starts,
            targets,
            edge_fields,
            alive,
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

    fn held_by_with_fields(&self, object: u32) -> (&[u32], &[*const TraceField]) {
        let (start, end) = (
            self.starts[object as usize] as usize,
            self.starts[object as usize + 1] as usize,
        );
        (&self.targets[start..end], &self.edge_fields[start..end])
    }

    /// Each unreachable reference cycle SCC, ordered by its first-made object: each strongly
    /// connected component of two or more `!alive` objects, or one `!alive` object that holds
    /// itself, with the component each `!alive` object is in. Tarjan's algorithm with an
    /// explicit stack, so that a chain of a million objects does not overflow the stack.
    fn cycles(&self) -> (Vec<CycleComponent>, Vec<u32>) {
        const UNSEEN: u32 = u32::MAX;
        let count = self.len();
        let mut index = vec![UNSEEN; count];
        let mut low = vec![0u32; count];
        let mut component = vec![UNSEEN; count];
        let mut on_stack = vec![false; count];
        let mut stack: Vec<u32> = Vec::new();
        // The objects being visited, each with the position of its next reference.
        let mut visiting: Vec<(u32, u32)> = Vec::new();
        let mut next_index = 0u32;
        let mut components = 0u32;
        let mut cycles = Vec::new();
        for root in 0..count as u32 {
            if self.alive[root as usize] || index[root as usize] != UNSEEN {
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
                    if self.alive[held as usize] {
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
                loop {
                    let member = stack.pop().expect("the component's root is on the stack");
                    on_stack[member as usize] = false;
                    component[member as usize] = components;
                    first = first.min(member);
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
        cycles.sort_unstable_by_key(|cycle| cycle.first);
        (cycles, component)
    }

    /// A shortest path from `first` back to itself through objects of its component, following
    /// references in trace order: each step is `(node, edge_field_to_next)`, `first` first.
    fn shortest_cycle(&self, first: u32, component: &[u32]) -> Vec<(u32, *const TraceField)> {
        let mut parent: HashMap<u32, (u32, *const TraceField)> = HashMap::new();
        let mut queue = std::collections::VecDeque::from([first]);
        while let Some(object) = queue.pop_front() {
            let (targets, fields) = self.held_by_with_fields(object);
            for (&held, &field) in targets.iter().zip(fields.iter()) {
                if held == first {
                    let mut path = vec![(object, field)];
                    let mut at = object;
                    while at != first {
                        let (prev, edge_field) = parent[&at];
                        path.push((prev, edge_field));
                        at = prev;
                    }
                    path.reverse();
                    return path;
                }
                if component[held as usize] == component[first as usize]
                    && !parent.contains_key(&held)
                {
                    parent.insert(held, (object, field));
                    queue.push_back(held);
                }
            }
        }
        vec![(first, std::ptr::null())]
    }

    /// Total allocation bytes of `members` and every unreachable (`!alive`) object reachable
    /// from them (D3: "B bytes with what they hold"). Uses `seen`/`stamp` to avoid O(N)
    /// allocation per cycle.
    fn retained_bytes(
        &self,
        members: &[u32],
        leaked: &[Leaked],
        seen: &mut [u32],
        stamp: u32,
    ) -> usize {
        let mut stack: Vec<u32> = Vec::with_capacity(members.len());
        let mut total = 0usize;
        for &member in members {
            if seen[member as usize] != stamp {
                seen[member as usize] = stamp;
                stack.push(member);
            }
        }
        while let Some(node) = stack.pop() {
            let object = &leaked[node as usize];
            // SAFETY: every object in `leaked` is live with a valid descriptor.
            let bytes = unsafe {
                let desc = &*object.descriptor;
                desc.object_alignment() + contents_size(object.reference as *const u8, desc)
            };
            total += bytes;
            for &held in self.held_by(node) {
                if !self.alive[held as usize] && seen[held as usize] != stamp {
                    seen[held as usize] = stamp;
                    stack.push(held);
                }
            }
        }
        total
    }
}

/// Formats one shortest cycle path as `<Type> (<site>) [.<prop>] -> ...`, cut after
/// [`REPORTED_PATH`] objects with ` -> ...`.
fn format_cycle_path(leaked: &[Leaked], first: u32, path: &[(u32, *const TraceField)]) -> String {
    let mut names: Vec<String> = path
        .iter()
        .take(REPORTED_PATH)
        .map(|&(node, field)| {
            let object = &leaked[node as usize];
            let base = format!("{} ({})", object.name, object.site.place());
            // SAFETY: `field` is null or points at immutable static descriptor metadata.
            let prop = if field.is_null() {
                ""
            } else {
                unsafe { (*field).name() }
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
        let object = &leaked[first as usize];
        format!("{} ({})", object.name, object.site.place())
    });
    names.join(" -> ")
}

/// Formats D3's `= help:` line for `path`, choosing the last nullable class/interface property
/// or lambda `this`-capture in path order.
fn format_help_line(leaked: &[Leaked], path: &[(u32, *const TraceField)]) -> String {
    let mut chosen: Option<(u32, *const TraceField)> = None;
    for &(node, field) in path {
        if field.is_null() {
            continue;
        }
        // SAFETY: `field` points at immutable static descriptor metadata.
        let flags = unsafe { (*field).flags };
        if flags & (TRACE_FIELD_NULLABLE_REF | TRACE_FIELD_THIS_CAPTURE) != 0 {
            chosen = Some((node, field));
        }
    }
    match chosen {
        Some((_, field)) if unsafe { (*field).flags & TRACE_FIELD_THIS_CAPTURE != 0 } => {
            "  = help: mark one reference of the cycle '@Weak', for example '@Weak { ... }', or clear it when the owner is done".to_string()
        }
        Some((node, field)) => {
            // SAFETY: `field` points at immutable static descriptor metadata.
            let prop = unsafe { (*field).name() };
            let ty = &leaked[node as usize].name;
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

/// Appends the lines of the reference cycles among `leaked`, if any: how many, then at most
/// [`REPORTED_CYCLES`] of them in order of their first-made objects, each a shortest path from
/// that object back to itself, cut after [`REPORTED_PATH`] objects.
fn cycle_lines(leaked: &[Leaked], lines: &mut Vec<String>) {
    // While destruction is active on this thread, queued objects hold link pointers in their
    // count words and the destroying object has half-dropped fields: skip analysis safely.
    if DESTRUCTION.with(|destruction| destruction.active.get()) {
        return;
    }
    let graph = Graph::of(leaked);
    let (cycles, component) = graph.cycles();
    if cycles.is_empty() {
        return;
    }
    lines.push(format!(
        "allocation check: reference cycles: {}",
        cycles.len()
    ));
    for cycle in cycles.iter().take(REPORTED_CYCLES) {
        let path = graph.shortest_cycle(cycle.first, &component);
        lines.push(format!(
            "  {}",
            format_cycle_path(leaked, cycle.first, &path)
        ));
    }
    if cycles.len() > REPORTED_CYCLES {
        lines.push(format!("  ... and {} more", cycles.len() - REPORTED_CYCLES));
    }
}

/// Runs D1's side-table reachability pass over all tracked live objects and returns D3's
/// formatted report for any newly unreachable reference cycles, remembering every reported
/// object address until it is freed so each cycle is reported only once per session.
///
/// Frees nothing, writes no count word, and returns `None` when object tracking is off,
/// destruction is active on this thread, or no new cycle is found.
pub fn report_new_cycles() -> Option<String> {
    if !tracking_objects() || DESTRUCTION.with(|destruction| destruction.active.get()) {
        return None;
    }
    let (live, already_reported) = with_objects(|objects| {
        let mut records: Vec<(&usize, &ObjectRecord)> =
            objects.live.iter().flat_map(|live| live.iter()).collect();
        records.sort_by_key(|(_, record)| record.ordinal);
        let live: Vec<Leaked> = records
            .into_iter()
            .map(|(reference, record)| {
                // SAFETY: a live object's descriptor and site are valid for the run.
                let (name, site) = unsafe {
                    (
                        (*record.descriptor).name().to_string(),
                        Site::of(record.site),
                    )
                };
                Leaked {
                    reference: *reference,
                    descriptor: record.descriptor,
                    name,
                    site,
                }
            })
            .collect();
        let reported = objects.reported.clone().unwrap_or_default();
        (live, reported)
    });
    if live.is_empty() {
        return None;
    }
    let graph = Graph::of(&live);
    let (cycles, component) = graph.cycles();
    if cycles.is_empty() {
        return None;
    }
    let mut blocks = Vec::new();
    let mut newly_reported = Vec::new();
    let mut seen = vec![0u32; live.len()];
    let mut stamp = 0u32;
    for cycle in &cycles {
        let has_new = cycle
            .members
            .iter()
            .any(|&member| !already_reported.contains(&live[member as usize].reference));
        if !has_new {
            continue;
        }
        stamp += 1;
        let bytes = graph.retained_bytes(&cycle.members, &live, &mut seen, stamp);
        let path = graph.shortest_cycle(cycle.first, &component);
        let count = cycle.members.len();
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
        for &member in &cycle.members {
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
