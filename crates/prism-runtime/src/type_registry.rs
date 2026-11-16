//! The type-id registry (D14 of `uniform-words`): which id the narrow immediates of a type
//! carry, and which descriptor describes the type of an id.
//!
//! A narrow immediate holds the id of its type in its low half ([`prism_object::word`]). Ids 1
//! to 15 are the runtime's own kinds ([`crate::word`]). A type the runtime does not know (a
//! value class over a 32-bit value) gets an id from [`FIRST_ASSIGNED_ID`] up, by its type
//! fingerprint, the first time a unit that defines a descriptor of it is linked:
//!
//! - [`type_id`] gives the id of a fingerprint, assigning the next free one on first sight.
//!   The same fingerprint always gives the same id, in every unit, fresh or loaded from the
//!   cache, and across hot reloads; an id is never reassigned and never reused. So an id is a
//!   fact of one process: it is in no artifact, no cache key and no ABI hash, and two
//!   processes may number one type differently with nothing to observe it.
//! - [`descriptor`] gives the descriptor published for an id, which is how the runtime answers
//!   `==`, `hashCode()` and `toString()` for an immediate whose kind it does not know. It
//!   takes no lock: rows are atomic pointers in chunks that are allocated once and never move.
//! - [`publish`] sets an id's row when a load becomes current, and [`retract`] clears it when
//!   the modules of that load are freed, if the row still holds that load's descriptor.
//!
//! Across a reload an unchanged type keeps its fingerprint, so its id, and its row then points
//! at the new load's descriptor; a type whose definition changed has another fingerprint and
//! gets another id, while the old id keeps the row it had, so values tagged before the reload
//! read as before it.
//!
//! Ids are assigned under a mutex, on whatever thread links (the watcher's, during a reload's
//! preparation). Rows are written on the program's thread, when a load is applied, or after it
//! ended, and read on it.

use prism_object::word::{FIRST_ASSIGNED_ID, ID_LIMIT};
use prism_object::TypeDescriptor;
use std::collections::HashMap;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Mutex;

/// How many ids the registry assigns at most: far more types than a program has, and few
/// enough that the chunk table is small. A program that asks for more is out of memory.
pub const ASSIGNED_ID_LIMIT: u32 = 1 << 24;

const _: () = assert!(ASSIGNED_ID_LIMIT <= ID_LIMIT);

/// The rows of one chunk.
const CHUNK_ROWS: usize = 1 << 12;

/// The chunks of the whole id space.
const CHUNKS: usize = ASSIGNED_ID_LIMIT as usize / CHUNK_ROWS;

/// The rows of `CHUNK_ROWS` consecutive ids: the descriptor published for each, or null.
struct Chunk {
    rows: [AtomicPtr<TypeDescriptor>; CHUNK_ROWS],
}

/// The chunk of each range of ids, null until an id of the range is assigned. A chunk is
/// leaked: it lives as long as the process, so a row's address never changes.
static TABLE: [AtomicPtr<Chunk>; CHUNKS] = [const { AtomicPtr::new(std::ptr::null_mut()) }; CHUNKS];

/// The ids assigned so far, by fingerprint.
struct Assigned {
    /// `None` until the first id, so that the registry can be a `static`.
    ids: Option<HashMap<[u8; 32], u32>>,
    next: u32,
}

static ASSIGNED: Mutex<Assigned> = Mutex::new(Assigned {
    ids: None,
    next: FIRST_ASSIGNED_ID,
});

/// The id of the type whose fingerprint is `fingerprint`, [`FIRST_ASSIGNED_ID`] or more:
/// assigned now if this is the first time the process sees the fingerprint, and the same
/// forever after.
///
/// A program that needs more than [`ASSIGNED_ID_LIMIT`] ids ends with "out of memory".
pub fn type_id(fingerprint: &[u8; 32]) -> u32 {
    // A poisoned lock only means an earlier panic of the host; the map is still consistent,
    // since an id is inserted in one step.
    let mut assigned = ASSIGNED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(id) = assigned.ids.as_ref().and_then(|ids| ids.get(fingerprint)) {
        return *id;
    }
    let id = assigned.next;
    if id >= ASSIGNED_ID_LIMIT {
        drop(assigned);
        crate::panic::panic_without_location(crate::panic::PanicKind::OutOfMemory, "")
    }
    // The row exists before anyone can know the id.
    chunk_for(id);
    assigned.next = id + 1;
    assigned
        .ids
        .get_or_insert_with(HashMap::new)
        .insert(*fingerprint, id);
    id
}

/// The chunk that holds the row of `id`, allocated if this is the first id of its range. Called
/// with the registry's lock held, so a chunk is allocated once.
fn chunk_for(id: u32) -> &'static Chunk {
    let entry = &TABLE[id as usize / CHUNK_ROWS];
    let chunk = entry.load(Ordering::Acquire);
    if !chunk.is_null() {
        // SAFETY: a chunk is leaked when it is stored and never freed.
        return unsafe { &*chunk };
    }
    // A chunk of null rows is all zero bytes: allocated zeroed, never built on the stack.
    let layout = std::alloc::Layout::new::<Chunk>();
    // SAFETY: the layout has a non-zero size, and zero bytes are a valid `Chunk`.
    let chunk = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<Chunk>();
    if chunk.is_null() {
        std::alloc::handle_alloc_error(layout)
    }
    entry.store(chunk, Ordering::Release);
    // SAFETY: just allocated, and never freed.
    unsafe { &*chunk }
}

/// The row of `id`, or `None` for an id the registry never assigned a chunk for.
#[inline]
fn row(id: u32) -> Option<&'static AtomicPtr<TypeDescriptor>> {
    let entry = TABLE.get(id as usize / CHUNK_ROWS)?;
    let chunk = entry.load(Ordering::Acquire);
    if chunk.is_null() {
        return None;
    }
    // SAFETY: a chunk is leaked when it is stored and never freed.
    Some(unsafe { &(*chunk).rows[id as usize % CHUNK_ROWS] })
}

/// The descriptor published for `id`: the runtime's own for the kinds it knows among ids 1 to
/// 15, the descriptor of the load made current last for an assigned id, and `None` for an id
/// nothing is published for (never assigned, not published yet, or retracted). It takes no
/// lock.
///
/// The descriptor of an assigned id stays valid for as long as the load that published it is
/// mapped; the caller reads it on the program's thread, which is the one that publishes.
#[inline]
pub fn descriptor(id: u32) -> Option<*const TypeDescriptor> {
    if id < FIRST_ASSIGNED_ID {
        return crate::word::built_in_descriptor(id).map(|descriptor| descriptor as *const _);
    }
    let published = row(id)?.load(Ordering::Acquire);
    if published.is_null() {
        None
    } else {
        Some(published as *const TypeDescriptor)
    }
}

/// Publishes `descriptor` as the descriptor of `id`: what a load does with each descriptor it
/// was given an id for when it becomes current. An id the registry did not assign, or one of
/// the runtime's own, is ignored.
pub fn publish(id: u32, descriptor: *const TypeDescriptor) {
    if id < FIRST_ASSIGNED_ID {
        return;
    }
    if let Some(row) = row(id) {
        row.store(descriptor as *mut TypeDescriptor, Ordering::Release);
    }
}

/// Clears the row of `id` if it still holds `descriptor`: what a program does with what it
/// published when its modules are freed, so that no row points into freed memory. A row that
/// a later load repointed is left alone.
pub fn retract(id: u32, descriptor: *const TypeDescriptor) {
    if id < FIRST_ASSIGNED_ID {
        return;
    }
    if let Some(row) = row(id) {
        let _ = row.compare_exchange(
            descriptor as *mut TypeDescriptor,
            std::ptr::null_mut(),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

/// The ids of classes and interfaces claimed so far (D7 of `interfaces-and-inheritance`), by
/// id, each with the qualified name of its type. Unlike the ids above they are constants of the
/// code, derived from names: claiming one checks that no other type of the process has it.
static CLAIMED: Mutex<Option<HashMap<u64, String>>> = Mutex::new(None);

/// Claims the class or interface id `id` for the type named `name`: `Ok` when the id is free
/// or already `name`'s, else `Err` with the name of the type that has it. An id of 0 is never
/// a type's: it is the empty entry of a directory.
pub fn claim(id: u64, name: &str) -> Result<(), String> {
    if id == 0 {
        return Err("<the empty entry>".to_string());
    }
    let mut claimed = CLAIMED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let claimed = claimed.get_or_insert_with(HashMap::new);
    match claimed.get(&id) {
        Some(owner) if owner != name => Err(owner.clone()),
        Some(_) => Ok(()),
        None => {
            claimed.insert(id, name.to_string());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fingerprint(name: &str) -> [u8; 32] {
        let mut bytes = [0u8; 32];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        bytes
    }

    #[test]
    fn an_id_is_assigned_once_per_fingerprint() {
        let first = type_id(&fingerprint("registry-unit:first"));
        let second = type_id(&fingerprint("registry-unit:second"));
        assert!(first >= FIRST_ASSIGNED_ID && second >= FIRST_ASSIGNED_ID);
        assert_ne!(first, second);
        assert_eq!(type_id(&fingerprint("registry-unit:first")), first);
        assert_eq!(type_id(&fingerprint("registry-unit:second")), second);
    }

    #[test]
    fn a_row_is_published_repointed_and_retracted() {
        static OLD: TypeDescriptor = TypeDescriptor::new("demo::Dp", 4, 4, [1; 32]);
        static NEW: TypeDescriptor = TypeDescriptor::new("demo::Dp", 4, 4, [1; 32]);
        let id = type_id(&fingerprint("registry-unit:row"));
        assert_eq!(descriptor(id), None);
        publish(id, &OLD);
        assert_eq!(descriptor(id), Some(&OLD as *const _));
        // A newer load repoints the row; retracting the older one then changes nothing.
        publish(id, &NEW);
        retract(id, &OLD);
        assert_eq!(descriptor(id), Some(&NEW as *const _));
        retract(id, &NEW);
        assert_eq!(descriptor(id), None);
        // The id survives its row.
        assert_eq!(type_id(&fingerprint("registry-unit:row")), id);
    }

    #[test]
    fn ids_nothing_assigned_have_no_descriptor() {
        // An id far above what any test assigns, in a chunk nothing allocated, and one past
        // the id space.
        assert_eq!(descriptor(ASSIGNED_ID_LIMIT - 1), None);
        assert_eq!(descriptor(ASSIGNED_ID_LIMIT), None);
        assert_eq!(descriptor(u32::MAX), None);
        assert_eq!(descriptor(0), None);
        // Publishing or retracting them does nothing.
        static RECORD: TypeDescriptor = TypeDescriptor::new("demo::None", 4, 4, [2; 32]);
        publish(ASSIGNED_ID_LIMIT - 1, &RECORD);
        publish(3, &RECORD);
        retract(u32::MAX, &RECORD);
        assert_eq!(descriptor(ASSIGNED_ID_LIMIT - 1), None);
    }
}
