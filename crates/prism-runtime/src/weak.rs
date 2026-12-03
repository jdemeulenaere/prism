//! Weak cells and weak-reference runtime entries (`weak-references`, D1 and D4).
//!
//! A **weak cell** is a 24-byte runtime object: the 16-byte [`ObjectHeader`] followed by a single
//! 8-byte `target: *mut u8` pointer (or null once the target has died). Its static descriptor
//! ([`WEAK_CELL_DESCRIPTOR`]) carries [`NO_CYCLE_FLAG`] so weak references never form cycle edges
//! in `--check-allocations` or `--watch` cycle reports.
//!
//! # Lifecycle & destruction-queue safety (D1, D6)
//!
//! - The first weak reference to a live heap object allocates one weak cell, stores `target` in
//!   its contents, sets [`WEAK_BIT`] on `target`'s count word, and inserts `target -> cell` into
//!   the thread-local [`WEAK_CELLS`] table. Later weak references to the same target find and
//!   retain that same cell.
//! - When `target`'s strong count reaches zero, [`crate::object::destroy`] tests
//!   `STATIC_BIT | WEAK_BIT` **before** `destroy_in_turn` overwrites `target`'s count word with a
//!   destruction-queue link pointer and **before** any drop entry runs, calling [`clear_weak_cell`].
//!   [`clear_weak_cell`] removes `target -> cell` from [`WEAK_CELLS`], writes null into
//!   `cell.target`, and clears [`WEAK_BIT`] on `target`. No drop hook and no other object
//!   destroyed in the same release batch can therefore ever observe or retain a dying or queued
//!   object.
//! - When the last reference to a weak cell is released, [`weak_cell_drop`] runs synchronously
//!   (never deferred to the destruction queue, since it runs no user code and releases no other
//!   object): if `cell.target` is non-null and not static, it removes `target -> cell` from
//!   [`WEAK_CELLS`] and clears [`WEAK_BIT`] on `target`, so a subsequent weak reference to the
//!   still-live `target` cleanly allocates a fresh cell.

use crate::object::{self, PointerMap, RUNTIME_SITE};
use crate::word::runtime_fingerprint;
use prism_object::word::is_reference;
use prism_object::{
    ObjectHeader, TypeDescriptor, BOX_FLAG, DESTROYING_BIT, NO_CYCLE_FLAG, ONE_REFERENCE,
    STATIC_BIT, WEAK_BIT,
};
use std::cell::RefCell;
use std::mem::{align_of, size_of};

/// The static descriptor of every 24-byte weak cell (16-byte header + 8-byte `target: *mut u8`).
/// Carries [`NO_CYCLE_FLAG`] (no trace entry: a weak cell never holds a strong edge to its target).
static WEAK_CELL_DESCRIPTOR: TypeDescriptor = TypeDescriptor {
    flags: NO_CYCLE_FLAG,
    drop: Some(weak_cell_drop),
    ..TypeDescriptor::new(
        "prism::WeakCell",
        size_of::<*mut u8>(),
        align_of::<*mut u8>() as u32,
        runtime_fingerprint("prism::WeakCell"),
    )
};

/// The runtime's descriptor of every weak cell.
pub const fn weak_cell_descriptor() -> &'static TypeDescriptor {
    &WEAK_CELL_DESCRIPTOR
}

/// The symbol under which generated code imports [`weak_cell_descriptor`] for inline
/// interface-typed weak reads.
pub const WEAK_CELL_DESCRIPTOR_SYMBOL: &str = "prism_rt_weak_cell_descriptor";

thread_local! {
    /// Per-thread table mapping each live heap object's reference address to its weak cell.
    /// Objects belong to one thread; every borrow is confined to the map operation itself and
    /// never spans an allocation or user callback.
    static WEAK_CELLS: RefCell<PointerMap<*mut u8>> = RefCell::new(PointerMap::default());
}

/// Empties the calling thread's weak table between program runs (`clear_objects`,
/// `clear_tracked_objects`, `clear_destruction`).
pub(crate) fn clear_weak_table() {
    WEAK_CELLS.with(|table| table.borrow_mut().clear());
}

/// Number of live target entries currently in the calling thread's weak table (for Rust unit
/// tests verifying cleanup).
pub fn weak_table_len() -> usize {
    WEAK_CELLS.with(|table| table.borrow().len())
}

/// Drop entry of [`WEAK_CELL_DESCRIPTOR`]: if the weak cell still points at a live non-static
/// target, unlinks it from [`WEAK_CELLS`] and clears [`WEAK_BIT`] on that target.
///
/// Runs synchronously even while another object is being destroyed (`destroy_in_turn`), because
/// it calls no user code and releases no other object; keeping weak cells out of the destruction
/// queue guarantees a queued dead cell can never be resurrected by `prism_rt_weak_make`.
///
/// # Safety
///
/// `cell` must point at the contents of a weak cell whose reference count has reached zero.
pub(crate) unsafe extern "C" fn weak_cell_drop(cell: *mut u8) {
    let target = *cell.cast::<*mut u8>();
    if target.is_null() {
        return;
    }
    let header = ObjectHeader::of(target);
    if (*header).count & STATIC_BIT != 0 {
        return;
    }
    WEAK_CELLS.with(|table| {
        table.borrow_mut().remove(&(target as usize));
    });
    (*header).count &= !WEAK_BIT;
}

/// Clears the weak cell of `reference` when `reference`'s strong count has just reached zero:
/// removes `reference` from [`WEAK_CELLS`], zeroes `cell.target`, and clears [`WEAK_BIT`].
///
/// Called from [`crate::object::destroy`] **before** `destroy_in_turn` queues `reference` or
/// runs its drop entry (D6).
///
/// # Safety
///
/// `reference` must refer to a non-static object whose strong count has just reached zero and
/// whose header has [`WEAK_BIT`] set.
#[cold]
#[inline(never)]
pub(crate) unsafe fn clear_weak_cell(reference: *mut u8) {
    let cell = WEAK_CELLS.with(|table| table.borrow_mut().remove(&(reference as usize)));
    if let Some(cell) = cell {
        *cell.cast::<*mut u8>() = std::ptr::null_mut();
    }
    (*ObjectHeader::of(reference)).count &= !WEAK_BIT;
}

/// Returns a counted reference to the weak cell for the object `target` refers to, or null when
/// `target` is null or already being destroyed ([`DESTROYING_BIT`]).
///
/// - When `target` already has [`WEAK_BIT`] set and an entry in [`WEAK_CELLS`], retains and
///   returns that existing cell without allocating.
/// - Otherwise allocates a 24-byte weak cell, writes `target`, sets [`WEAK_BIT`] (for non-static
///   objects), and inserts `target -> cell` into [`WEAK_CELLS`].
///
/// # Safety
///
/// `target` must be null or a reference to a live object on the thread that allocated it.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_weak_make(target: *mut u8) -> *mut u8 {
    if target.is_null() {
        return std::ptr::null_mut();
    }
    let header = ObjectHeader::of(target);
    let count = (*header).count;
    if count & DESTROYING_BIT != 0 {
        return std::ptr::null_mut();
    }
    if count & WEAK_BIT != 0 {
        let existing = WEAK_CELLS.with(|table| table.borrow().get(&(target as usize)).copied());
        if let Some(cell) = existing {
            let cell_header = ObjectHeader::of(cell);
            (*cell_header).count = (*cell_header).count.wrapping_add(ONE_REFERENCE);
            return cell;
        }
    }
    let cell = object::allocate(weak_cell_descriptor(), &RUNTIME_SITE);
    *cell.cast::<*mut u8>() = target;
    if count & STATIC_BIT == 0 {
        (*header).count |= WEAK_BIT;
        WEAK_CELLS.with(|table| {
            table.borrow_mut().insert(target as usize, cell);
        });
    }
    cell
}

/// Reads the target of `cell` (or null when `cell` is null or cleared), retaining it before
/// returning so the caller owns one strong reference to it.
///
/// Generated code inlines this for `@Weak` class properties and locals; this entry serves tests
/// and runtime callers.
///
/// # Safety
///
/// `cell` must be null or a reference to a live weak cell on the thread that allocated it.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_weak_read(cell: *mut u8) -> *mut u8 {
    if cell.is_null() {
        return std::ptr::null_mut();
    }
    let target = *cell.cast::<*mut u8>();
    if target.is_null() {
        return std::ptr::null_mut();
    }
    object::prism_rt_object_retain(target);
    target
}

/// Word-form weak-reference creation for `WeakReference<T>` (D4) and interface-typed `@Weak`
/// storage: takes a lent uniform `word` and returns an owned storage word.
///
/// - `null` (`0`) and narrow immediates (`Int`, `Byte`, `Short`, `Char`, `Boolean`, `Float`,
///   `enum class`) are kept directly (no allocation, never cleared until `clear()`).
/// - Static objects ([`STATIC_BIT`]) and 64-bit number boxes ([`BOX_FLAG`]: `Long`, `Double`)
///   are retained and kept directly so all six number types and static objects remain alive until
///   `clear()` or drop with zero leaks.
/// - Objects currently being destroyed ([`DESTROYING_BIT`]) yield `0`.
/// - All other counted heap objects (classes, arrays, strings, closures including part closures)
///   return a counted reference to their weak cell via [`prism_rt_weak_make`].
///
/// # Safety
///
/// `word` must be a valid uniform word (`0`, narrow immediate, or reference to a live object on
/// the thread that allocated it).
#[no_mangle]
pub unsafe extern "C" fn prism_rt_weak_make_word(word: u64) -> u64 {
    if word == 0 || !is_reference(word) {
        return word;
    }
    let reference = word as *mut u8;
    let header = ObjectHeader::of(reference);
    let count = (*header).count;
    if count & STATIC_BIT != 0 {
        object::prism_rt_object_retain(reference);
        return word;
    }
    if count & DESTROYING_BIT != 0 {
        return 0;
    }
    let descriptor = &*(*header).descriptor;
    if descriptor.flags & BOX_FLAG != 0 {
        object::prism_rt_object_retain(reference);
        return word;
    }
    prism_rt_weak_make(reference) as u64
}

/// Word-form weak-reference read for `WeakReference<T>.get()` (D4) and interface-typed `@Weak`
/// storage: takes a lent `storage` word produced by [`prism_rt_weak_make_word`] and returns an
/// owned uniform word (`0` if cleared or target died, else the retained target or immediate).
///
/// # Safety
///
/// `storage` must be a valid storage word produced by [`prism_rt_weak_make_word`] (or `0`) on the
/// thread that created it.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_weak_read_word(storage: u64) -> u64 {
    if storage == 0 || !is_reference(storage) {
        return storage;
    }
    let reference = storage as *mut u8;
    let descriptor = (*ObjectHeader::of(reference)).descriptor;
    if std::ptr::eq(descriptor, weak_cell_descriptor()) {
        let target = *reference.cast::<*mut u8>();
        if target.is_null() {
            return 0;
        }
        object::prism_rt_object_retain(target);
        return target as u64;
    }
    // Non-cell kept word (static object or BOX_FLAG number box): retain and return.
    object::prism_rt_object_retain(reference);
    storage
}

/// Compares two `@Weak` storage words by value (reading each weak target, delegating to
/// [`crate::word::different_words_equal`] if distinct, releasing both temporary owned reads, and
/// raising any pending error last). Used by generated data-class `equals` glue for classes with a
/// `@Weak` primary-constructor property.
///
/// # Safety
///
/// Both `left` and `right` must be valid weak storage words (`0`, narrow immediate, kept word, or
/// live weak cell pointer) on the thread that created them.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_weak_equals(left: u64, right: u64) -> u8 {
    let left_val = prism_rt_weak_read_word(left);
    let right_val = prism_rt_weak_read_word(right);
    let equal = if left_val == right_val {
        true
    } else {
        crate::pending::nested(|| crate::word::different_words_equal(left_val, right_val))
    };
    crate::word::prism_rt_word_release(left_val);
    crate::word::prism_rt_word_release(right_val);
    crate::pending::raise_pending();
    u8::from(equal)
}
