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
//! Every entry point must be called on the thread that allocated the object: count words are
//! plain, not atomic.
//!
//! # Foreign code
//!
//! Code that is not compiled Prism takes the entry points from the runtime table
//! ([`prism_rt_runtime_table`], D12): `allocate`, `retain`, `release`, and `hold` and `unhold`,
//! a retain and a release of a reference that outlives a call, named by a label. It defines the
//! descriptors of its own types with `prism-object` alone; the runtime reads a descriptor's
//! fields and calls its entries, and never asks where it lives.

use crate::allocation::{prism_rt_allocate, prism_rt_free};
use prism_object::{
    Location, ObjectHeader, RuntimeTable, TypeDescriptor, DESTROYING_COUNT_WORD, NEW_COUNT_WORD,
    OBJECT_LAYOUT_VERSION, ONE_REFERENCE, RUNTIME_TABLE_VERSION, STATIC_BIT,
};
use std::cell::Cell;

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
    let record = &*descriptor;
    let alignment = record.object_alignment();
    let allocation = prism_rt_allocate(alignment + record.size, alignment);
    let reference = allocation.add(alignment);
    let header = ObjectHeader::of(reference);
    (*header).count = NEW_COUNT_WORD;
    (*header).descriptor = descriptor;
    let _ = site;
    reference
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
    (*header).count = (*header).count.wrapping_add(ONE_REFERENCE);
}

/// Gives up one reference to the object `reference` refers to. If it was the last, the object
/// is destroyed: before this returns, or, when another object is being destroyed on the
/// thread, right after it. The reference must not be used afterwards.
///
/// # Safety
///
/// `reference` must refer to a live object that the caller holds a reference to, on the thread
/// that allocated it.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_object_release(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    // One unsigned comparison that ignores the flags: they are below the count.
    let count = (*header).count.wrapping_sub(ONE_REFERENCE);
    (*header).count = count;
    if count < ONE_REFERENCE {
        destroy(reference)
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

/// Destroys the object `reference` refers to, whose count reached zero, or queues it when an
/// object is already being destroyed on this thread.
///
/// # Safety
///
/// `reference` must refer to an object to which no reference is left.
#[inline(never)]
unsafe fn destroy(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    // A static object is never destroyed, even if a count bug brought its count to zero.
    if (*header).count & STATIC_BIT != 0 {
        return;
    }
    DESTRUCTION.with(|destruction| {
        if destruction.active.get() {
            // The object is dead: its count word becomes the link to the next queued object.
            (*header).count = 0;
            let last = destruction.last.replace(reference);
            if last.is_null() {
                destruction.first.set(reference);
            } else {
                (*ObjectHeader::of(last)).count = reference as u64;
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
            let next = (*ObjectHeader::of(reference)).count as *mut u8;
            destruction.first.set(next);
            if next.is_null() {
                destruction.last.set(std::ptr::null_mut());
            }
        }
        destruction.active.set(false);
    })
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
    let alignment = descriptor.object_alignment();
    prism_rt_free(
        reference.sub(alignment),
        alignment + descriptor.size,
        alignment,
    );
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
    prism_rt_object_retain(reference)
}

/// The table's `release`: [`prism_rt_object_release`].
unsafe extern "C" fn table_release(reference: *mut u8) {
    prism_rt_object_release(reference)
}

/// The table's `hold`: a retain of a reference that outlives the call, named by the label of
/// its holder.
unsafe extern "C" fn table_hold(reference: *mut u8, label: *const u8, label_length: usize) {
    let _ = (label, label_length);
    prism_rt_object_retain(reference)
}

/// The table's `unhold`: a release of a reference [`table_hold`] took with the same label.
unsafe extern "C" fn table_unhold(reference: *mut u8, label: *const u8, label_length: usize) {
    let _ = (label, label_length);
    prism_rt_object_release(reference)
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
}
