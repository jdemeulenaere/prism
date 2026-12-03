//! The runtime's objects (`object-headers`): counting, destruction through the descriptor in an
//! object's header, static objects and the destruction queue, tested from Rust with
//! descriptors written by hand, as generated code and foreign libraries define them.
//!
//! The allocation check and the recorded events are process-wide, so every test takes
//! [`prism_runtime::test_lock`]; the binary is a process of its own.

use prism_runtime::{
    allocation_statistics, prism_rt_object_allocate, prism_rt_object_allocate_zeroed,
    prism_rt_object_release, prism_rt_object_release_at, prism_rt_object_retain, ObjectHeader,
    TypeDescriptor, DESTROYING_COUNT_WORD, NEW_COUNT_WORD, ONE_REFERENCE, STATIC_COUNT_WORD,
};
use std::sync::Mutex;

/// What the recording drop entries saw, in order: the address of the contents they were given
/// and the count word of its object at that time.
static DROPS: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());

fn drops() -> Vec<(usize, u64)> {
    DROPS.lock().unwrap().clone()
}

/// A drop entry that records the contents' address and their object's count word.
unsafe extern "C" fn recording_drop(value: *mut u8) {
    let count = (*ObjectHeader::of(value)).count;
    DROPS.lock().unwrap().push((value as usize, count));
}

/// A descriptor of `size` bytes aligned to 8 with a recording drop entry.
const fn recorded(name: &'static str, size: usize, fingerprint: u8) -> TypeDescriptor {
    TypeDescriptor {
        drop: Some(recording_drop),
        ..TypeDescriptor::new(name, size, 8, [fingerprint; 32])
    }
}

/// Starts a checked run on this thread, with nothing recorded.
fn start_checked() {
    prism_runtime::start(Vec::new(), true);
    DROPS.lock().unwrap().clear();
}

/// How many objects the tests of long chains make: a million, which no recursion survives on
/// their small stacks, and fewer under Miri, which checks the same paths object by object.
const MANY_OBJECTS: usize = if cfg!(miri) { 2_000 } else { 1_000_000 };

/// The count word of the object `reference` refers to.
unsafe fn count_word(reference: *mut u8) -> u64 {
    (*ObjectHeader::of(reference)).count
}

/// `code-generation`, "Counting leaves the flags alone".
#[test]
fn counting_leaves_the_flags_alone() {
    static RECORD: TypeDescriptor = recorded("Flagged", 8, 1);
    let _lock = prism_runtime::test_lock();
    start_checked();
    // Bit 1 and the collector's four.
    let flags = 0b1111_0010;
    // SAFETY: the object is live throughout, on this thread.
    unsafe {
        let object = prism_rt_object_allocate(&RECORD, std::ptr::null());
        assert_eq!(count_word(object), NEW_COUNT_WORD);
        (*ObjectHeader::of(object)).count |= flags;
        prism_rt_object_retain(object);
        prism_rt_object_retain(object);
        assert_eq!(count_word(object), 3 * ONE_REFERENCE + flags);
        prism_rt_object_release(object);
        prism_rt_object_release(object);
        assert_eq!(count_word(object), 65536 + flags);
        assert!(drops().is_empty(), "the object is still live");
        assert_eq!(allocation_statistics().live_allocations, 1);
        prism_rt_object_release(object);
    }
    assert_eq!(drops().len(), 1);
    assert_eq!(allocation_statistics().live_allocations, 0);
}

/// `code-generation`, "The count word while an object is destroyed".
#[test]
fn the_count_word_while_an_object_is_destroyed() {
    static RECORD: TypeDescriptor = recorded("Watched", 8, 2);
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: the object is live until its only reference is released.
    let object = unsafe {
        let object = prism_rt_object_allocate(&RECORD, std::ptr::null());
        prism_rt_object_release(object);
        object
    };
    assert_eq!(drops(), vec![(object as usize, 65544)]);
    assert_eq!(DESTROYING_COUNT_WORD, 65544);
    assert_eq!(allocation_statistics().live_allocations, 0);
}

/// An object in memory the test owns: a header and one word of contents, aligned as the
/// runtime aligns objects.
#[repr(C, align(16))]
struct OwnedObject {
    header: ObjectHeader,
    contents: u64,
}

impl OwnedObject {
    fn new(count: u64, descriptor: &'static TypeDescriptor) -> OwnedObject {
        OwnedObject {
            header: ObjectHeader { count, descriptor },
            contents: 7,
        }
    }

    /// The object's reference: the address of its contents, taken from a pointer to the whole
    /// object, since the runtime reaches the header from it.
    fn reference(&mut self) -> *mut u8 {
        (self as *mut OwnedObject as *mut u8).wrapping_add(prism_runtime::HEADER_SIZE)
    }
}

/// `code-generation`, "A static object survives its releases".
#[test]
fn a_static_object_survives_its_releases() {
    static RECORD: TypeDescriptor = recorded("Literal", 8, 3);
    let _lock = prism_runtime::test_lock();
    start_checked();
    let mut object = OwnedObject::new(0x4000_0000_0000_0001, &RECORD);
    assert_eq!(object.header.count, STATIC_COUNT_WORD);
    let reference = object.reference();
    // SAFETY: the object is static: counted, never destroyed.
    unsafe {
        prism_rt_object_release(reference);
        prism_rt_object_release(reference);
        prism_rt_object_release(reference);
        assert_eq!(count_word(reference), 0x3FFF_FFFF_FFFD_0001);
    }
    assert!(drops().is_empty());
    // A free of memory the runtime did not allocate would have ended the process.
    assert_eq!(allocation_statistics().allocations_made, 0);
    assert_eq!(object.contents, 7);
}

/// `code-generation`, "A static object whose count reaches zero is left alone".
#[test]
fn a_static_object_whose_count_reaches_zero_is_left_alone() {
    static RECORD: TypeDescriptor = recorded("Literal", 8, 4);
    let _lock = prism_runtime::test_lock();
    start_checked();
    // A count of one and bit 0.
    let mut object = OwnedObject::new(65537, &RECORD);
    let reference = object.reference();
    // SAFETY: the object is static: the release must neither destroy nor free it.
    unsafe {
        prism_rt_object_release(reference);
        assert_eq!(count_word(reference), 1);
    }
    assert!(drops().is_empty());
    assert_eq!(allocation_statistics().allocations_made, 0);
    assert_eq!(object.contents, 7);
}

/// `code-generation`, "Holding an object without knowing its layout".
#[test]
fn holding_an_object_without_knowing_its_layout() {
    static RECORD: TypeDescriptor = recorded("Held", 16, 5);
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: two references are taken and two given up.
    unsafe {
        let object = prism_rt_object_allocate(&RECORD, std::ptr::null());
        assert_eq!(object as usize % 16, 0, "a reference is a multiple of 16");
        prism_rt_object_retain(object);
        prism_rt_object_release(object);
        assert!(drops().is_empty(), "one reference is left");
        prism_rt_object_release(object);
        assert_eq!(drops(), vec![(object as usize, DESTROYING_COUNT_WORD)]);
    }
    // No allocation is live, and an invalid free would have ended the process.
    let statistics = allocation_statistics();
    assert_eq!(statistics.allocations_made, 1);
    assert_eq!(statistics.live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// `code-generation`, "Releasing without the static type".
#[test]
fn releasing_without_the_static_type() {
    static RECORD: TypeDescriptor = recorded("Opaque", 24, 6);
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: the place holds the only reference, which the release gives up.
    unsafe {
        let mut place = prism_rt_object_allocate(&RECORD, std::ptr::null());
        let object = place;
        // The allocation is the header and the contents: 40 bytes.
        let statistics = allocation_statistics();
        assert_eq!(
            (statistics.live_allocations, statistics.live_bytes),
            (1, 40)
        );
        prism_rt_object_release_at(&mut place as *mut *mut u8 as *mut u8);
        assert_eq!(drops(), vec![(object as usize, DESTROYING_COUNT_WORD)]);
    }
    let statistics = allocation_statistics();
    assert_eq!((statistics.live_allocations, statistics.live_bytes), (0, 0));
    assert_eq!(prism_runtime::finish(), 0);
}

/// A type aligned to more than 16 pads before the header: the reference is aligned to the
/// type, the header is right before it, and the free gives back the whole allocation.
#[test]
fn an_object_aligned_to_more_than_sixteen() {
    static RECORD: TypeDescriptor = TypeDescriptor {
        drop: Some(recording_drop),
        ..TypeDescriptor::new("Wide", 64, 64, [7; 32])
    };
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: the only reference is released once.
    unsafe {
        let object = prism_rt_object_allocate(&RECORD, std::ptr::null());
        assert_eq!(object as usize % 64, 0);
        assert_eq!(count_word(object), NEW_COUNT_WORD);
        assert!(std::ptr::eq(
            (*ObjectHeader::of(object)).descriptor,
            &RECORD
        ));
        assert_eq!(allocation_statistics().live_bytes, 128);
        object.write_bytes(0x5A, 64);
        prism_rt_object_release(object);
    }
    assert_eq!(drops().len(), 1);
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// The contents of a chain's node: the reference to the next node, or null.
unsafe extern "C" fn drop_link(value: *mut u8) {
    let next = *(value as *const *mut u8);
    if !next.is_null() {
        prism_rt_object_release(next);
    }
}

/// A chain of 1,000,000 objects, each holding the next, released from its head on a thread
/// with a small stack: destruction never nests, so its depth does not depend on the length
/// (`execution`, "Dropping a long chain of shares", on real source in the fixtures).
#[test]
fn a_long_chain_is_released_with_a_small_stack() {
    static LINK: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_link),
        ..TypeDescriptor::new("Link", 8, 8, [8; 32])
    };
    let _lock = prism_runtime::test_lock();
    let thread = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            prism_runtime::start(Vec::new(), true);
            let mut head: *mut u8 = std::ptr::null_mut();
            // SAFETY: each node holds the only reference to the next.
            unsafe {
                for _ in 0..MANY_OBJECTS {
                    let node = prism_rt_object_allocate(&LINK, std::ptr::null());
                    *(node as *mut *mut u8) = head;
                    head = node;
                }
                assert_eq!(allocation_statistics().live_allocations, MANY_OBJECTS);
                prism_rt_object_release(head);
            }
            assert_eq!(allocation_statistics().live_allocations, 0);
            prism_runtime::finish()
        })
        .unwrap();
    assert_eq!(thread.join().unwrap(), 0);
}

/// What the named objects' drop entries print, in order.
static ORDER: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The contents of a named object: its name, then two references or nulls.
#[repr(C)]
struct Named {
    name: u64,
    first: *mut u8,
    second: *mut u8,
}

/// Records the name, then drops the two fields in order, as drop glue does after a hook.
unsafe extern "C" fn drop_named(value: *mut u8) {
    let named = &*(value as *const Named);
    ORDER.lock().unwrap().push(named.name as u8);
    for field in [named.first, named.second] {
        if !field.is_null() {
            prism_rt_object_release(field);
        }
    }
}

/// Four objects, `a` holding `b` and `c` and `b` holding `d`, are destroyed in the order
/// `a b c d`: the holder first, then what it held in the order of its fields, level by level
/// (`execution`, "Shared values are destroyed after their holder, in order").
#[test]
fn objects_are_destroyed_after_their_holder_in_order() {
    static NAMED: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_named),
        ..TypeDescriptor::new("Named", 24, 8, [9; 32])
    };
    let _lock = prism_runtime::test_lock();
    start_checked();
    ORDER.lock().unwrap().clear();
    unsafe fn named(name: u8, first: *mut u8, second: *mut u8) -> *mut u8 {
        let object = prism_rt_object_allocate(&NAMED, std::ptr::null());
        (object as *mut Named).write(Named {
            name: u64::from(name),
            first,
            second,
        });
        object
    }
    // SAFETY: each object holds the only reference to those it names.
    unsafe {
        let null = std::ptr::null_mut();
        let d = named(b'd', null, null);
        let b = named(b'b', d, null);
        let c = named(b'c', null, null);
        let a = named(b'a', b, c);
        prism_rt_object_release(a);
    }
    assert_eq!(
        String::from_utf8(ORDER.lock().unwrap().clone()).unwrap(),
        "abcd"
    );
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// A reference taken and given up while its object's drop entry runs does not destroy the
/// object a second time: its count is one meanwhile.
#[test]
fn a_reference_taken_during_destruction_does_not_destroy_twice() {
    unsafe extern "C" fn drop_and_touch(value: *mut u8) {
        recording_drop(value);
        prism_rt_object_retain(value);
        prism_rt_object_release(value);
    }
    static RECORD: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_and_touch),
        ..TypeDescriptor::new("Touched", 8, 8, [10; 32])
    };
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: the only reference is released once.
    unsafe {
        let object = prism_rt_object_allocate(&RECORD, std::ptr::null());
        prism_rt_object_release(object);
    }
    assert_eq!(drops().len(), 1);
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// `execution`, "An object without a drop entry is freed at once": it runs no code when it
/// dies, so it is freed at once, even inside another object's destruction; one with a drop
/// entry waits its turn.
#[test]
fn an_object_without_a_drop_entry_is_freed_at_once() {
    /// What was live right after each of the holder's two releases.
    static LIVE: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    /// The contents: a reference to an object without a drop entry, then one with.
    unsafe extern "C" fn drop_holder(value: *mut u8) {
        let held = value as *const *mut u8;
        prism_rt_object_release(*held);
        LIVE.lock()
            .unwrap()
            .push(allocation_statistics().live_allocations);
        prism_rt_object_release(*held.add(1));
        LIVE.lock()
            .unwrap()
            .push(allocation_statistics().live_allocations);
    }
    static HOLDER: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_holder),
        ..TypeDescriptor::new("Holder", 16, 8, [11; 32])
    };
    static PLAIN: TypeDescriptor = TypeDescriptor::new("Plain", 8, 8, [12; 32]);
    static RECORD: TypeDescriptor = recorded("Recorded", 8, 13);
    let _lock = prism_runtime::test_lock();
    // With the check and without it: the two take different paths to the allocator.
    for checked in [true, false] {
        prism_runtime::start(Vec::new(), checked);
        DROPS.lock().unwrap().clear();
        LIVE.lock().unwrap().clear();
        // SAFETY: the holder holds the only reference to the two others.
        unsafe {
            let plain = prism_rt_object_allocate(&PLAIN, std::ptr::null());
            let recorded = prism_rt_object_allocate(&RECORD, std::ptr::null());
            let holder = prism_rt_object_allocate(&HOLDER, std::ptr::null());
            *(holder as *mut *mut u8) = plain;
            *(holder as *mut *mut u8).add(1) = recorded;
            // Shared twice, then released: only the last release frees it.
            prism_rt_object_retain(plain);
            prism_rt_object_release(plain);
            assert_eq!(count_word(plain), NEW_COUNT_WORD);
            prism_rt_object_release(holder);
        }
        assert_eq!(drops().len(), 1, "the recorded object's entry ran once");
        if checked {
            // The plain object was freed inside the holder's entry; the recorded one, queued,
            // was still live when the entry returned.
            assert_eq!(*LIVE.lock().unwrap(), [2, 2]);
            assert_eq!(allocation_statistics().live_allocations, 0);
            assert_eq!(prism_runtime::finish(), 0);
        }
    }
    prism_runtime::start(Vec::new(), false);
}

/// The count field is 47 bits wide. A count that passes it lands in the reserved sign bit,
/// touches no flag and destroys nothing, and comes back with the releases that balance it:
/// counting is plain wrapping arithmetic on the word (D2 of `object-headers`). No program can
/// get there: 2 to the power 47 references need 2 to the power 50 bytes to be held in.
#[test]
fn a_count_that_passes_its_field_destroys_nothing() {
    static RECORD: TypeDescriptor = recorded("Counted", 8, 14);
    let _lock = prism_runtime::test_lock();
    start_checked();
    let full = ((1u64 << 47) - 1) << 16;
    let mut object = OwnedObject::new(full | prism_runtime::WEAK_BIT, &RECORD);
    let reference = object.reference();
    // SAFETY: the object is the test's own memory, and is never destroyed: its count stays
    // far above zero.
    unsafe {
        prism_rt_object_retain(reference);
        assert_eq!(count_word(reference), (1 << 63) | prism_runtime::WEAK_BIT);
        prism_rt_object_retain(reference);
        prism_rt_object_release(reference);
        prism_rt_object_release(reference);
        assert_eq!(count_word(reference), full | prism_runtime::WEAK_BIT);
        assert_eq!(
            prism_runtime::reference_count(count_word(reference)),
            (1 << 47) - 1
        );
    }
    assert!(drops().is_empty());
    assert_eq!(allocation_statistics().allocations_made, 0);
}

/// What a holder took with `hold` and never gave back with `unhold` goes with the object when
/// its other holders release it down to zero: the records are the object's, never those of a
/// later object, and an `unhold` of a label that holds nothing is a plain release.
#[test]
fn held_references_go_with_their_object() {
    static RECORD: TypeDescriptor = recorded("main::Model", 8, 36);
    static SITE: prism_runtime::Location = prism_runtime::Location::new("main.prism", 8, 13);
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: the table is a static of the runtime.
    let table = unsafe { &*prism_runtime::prism_rt_runtime_table() };
    // A library built for a later table, or for another layout, refuses this one.
    assert!(table.is_compatible(table.version, table.object_layout));
    assert!(!table.is_compatible(table.version + 1, table.object_layout));
    assert!(!table.is_compatible(table.version, table.object_layout + 1));
    let (store, store_length) = label("todo::Store");
    let (sync, sync_length) = label("todo::Sync");
    // SAFETY: each reference taken is given up once, on this thread.
    unsafe {
        // Held twice and released with plain releases: out of balance, but counted right.
        let object = (table.allocate)(&RECORD, &SITE);
        (table.hold)(object, store, store_length);
        (table.hold)(object, store, store_length);
        (table.release)(object);
        assert!(drops().is_empty(), "the holder keeps it live");
        assert_eq!(
            report_lines(),
            [
                "allocation check: objects still live at exit: 1",
                "  main::Model, created at main.prism:8:13: 1",
                "allocation check: references held by foreign code: 2",
                "  main::Model, created at main.prism:8:13, held by todo::Store: 2",
            ]
        );
        (table.release)(object);
        (table.release)(object);
        assert_eq!(drops().len(), 1, "destroyed with its last reference");
        assert!(report_lines().is_empty(), "its records went with it");

        // An `unhold` of a label that holds nothing is a release, and removes no other
        // label's record.
        let other = (table.allocate)(&RECORD, &SITE);
        (table.hold)(other, store, store_length);
        (table.retain)(other);
        (table.unhold)(other, sync, sync_length);
        assert_eq!(count_word(other), 2 * ONE_REFERENCE);
        assert_eq!(
            report_lines()[3],
            "  main::Model, created at main.prism:8:13, held by todo::Store: 1"
        );
        (table.unhold)(other, store, store_length);
        (table.release)(other);
    }
    assert_eq!(drops().len(), 2);
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// The label of a holder, as a library passes it: the address and length of static text.
fn label(text: &'static str) -> (*const u8, usize) {
    (text.as_ptr(), text.len())
}

/// `code-generation`, "An object made and released through the table".
#[test]
fn an_object_made_and_released_through_the_table() {
    static RECORD: TypeDescriptor = recorded("Handled", 8, 20);
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: the table is a static of the runtime.
    let table = unsafe { &*prism_runtime::prism_rt_runtime_table() };
    assert_eq!((table.version, table.object_layout), (3, 7));
    assert_eq!(table.version, prism_runtime::RUNTIME_TABLE_VERSION);
    assert_eq!(table.object_layout, prism_runtime::OBJECT_LAYOUT_VERSION);
    assert!(table.is_compatible(1, 7));
    let (name, length) = label("demo::Handle");
    // SAFETY: three references are taken, by the allocation, `retain` and `hold`, and three
    // given up, on this thread.
    unsafe {
        let object = (table.allocate)(&RECORD, std::ptr::null());
        assert_eq!(object as usize % 16, 0);
        assert_eq!(count_word(object), NEW_COUNT_WORD);
        (table.retain)(object);
        (table.hold)(object, name, length);
        assert_eq!(count_word(object), 3 * ONE_REFERENCE);
        (table.release)(object);
        (table.unhold)(object, name, length);
        assert_eq!(count_word(object), ONE_REFERENCE);
        assert!(drops().is_empty(), "not before the last call");
        (table.release)(object);
        assert_eq!(drops(), vec![(object as usize, DESTROYING_COUNT_WORD)]);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// A Rust value a library keeps in a Prism object: it owns a `String`, and counts its drops.
struct Store {
    name: String,
    items: Vec<u32>,
}

static STORES_DROPPED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Drop for Store {
    fn drop(&mut self) {
        assert_eq!(self.name, "inbox");
        STORES_DROPPED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The drop entry a macro would emit for `Store`: Rust's `Drop`, in place.
unsafe extern "C" fn drop_store(value: *mut u8) {
    std::ptr::drop_in_place(value as *mut Store)
}

/// The descriptor a macro would emit for `Store`, every field written out: the struct's size
/// and alignment, "never trace", its `Drop` as the drop entry, no other entry, its name and a
/// fingerprint of its own.
static STORE: TypeDescriptor = TypeDescriptor {
    size: std::mem::size_of::<Store>(),
    alignment: std::mem::align_of::<Store>() as u32,
    flags: prism_runtime::NO_CYCLE_FLAG,
    drop: Some(drop_store),
    trace: None,
    equals: None,
    hash: None,
    text: None,
    directory: 0,
    name: "demo::Store".as_ptr(),
    name_length: "demo::Store".len(),
    fingerprint: *b"rust:demo::Store\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
    tag: 0,
    variable_kind: 0,
    iteration: std::ptr::null(),
};

/// `code-generation`, "An object of a descriptor defined in Rust".
#[test]
fn an_object_of_a_descriptor_defined_in_rust() {
    use std::sync::atomic::Ordering;
    let _lock = prism_runtime::test_lock();
    start_checked();
    STORES_DROPPED.store(0, Ordering::SeqCst);
    assert_eq!(STORE.name(), "demo::Store");
    // SAFETY: the table is a static of the runtime; the object is allocated, initialized,
    // read and released on this thread.
    unsafe {
        let table = &*prism_runtime::prism_rt_runtime_table();
        let object = (table.allocate)(&STORE, std::ptr::null());
        assert_eq!(object as usize % 16, 0, "a Rust value aligned to 16 fits");
        (object as *mut Store).write(Store {
            name: String::from("inbox"),
            items: vec![1, 2, 3],
        });
        (table.retain)(object);
        assert_eq!((*(object as *const Store)).items, [1, 2, 3]);
        (table.release)(object);
        assert_eq!(STORES_DROPPED.load(Ordering::SeqCst), 0);
        (table.release)(object);
    }
    assert_eq!(STORES_DROPPED.load(Ordering::SeqCst), 1, "`Drop` ran once");
    // No allocation is live, and an invalid free would have ended the process.
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

// The report of the objects still live (`execution`, D9 and D12 of `object-headers`).

/// A descriptor named `name`, leaked, with the entries of `like`.
fn named_descriptor(name: String, like: &TypeDescriptor) -> &'static TypeDescriptor {
    let name: &'static str = Box::leak(name.into_boxed_str());
    let mut fingerprint = [0u8; 32];
    fingerprint[..name.len().min(32)].copy_from_slice(&name.as_bytes()[..name.len().min(32)]);
    Box::leak(Box::new(TypeDescriptor {
        drop: like.drop,
        trace: like.trace,
        flags: like.flags,
        ..TypeDescriptor::new(name, like.size, like.alignment, fingerprint)
    }))
}

/// The trace entry of an object whose contents are one reference, or null.
unsafe extern "C" fn trace_link(
    value: *const u8,
    visit: prism_runtime::VisitFunction,
    context: *mut u8,
) {
    let next = *(value as *const *mut u8);
    if !next.is_null() {
        visit(context, next);
    }
}

/// An object that holds one reference, released with it and traced.
static LINKED: TypeDescriptor = TypeDescriptor {
    drop: Some(drop_link),
    trace: Some(trace_link),
    ..TypeDescriptor::new("Linked", 8, 8, [30; 32])
};

/// A new object of `descriptor` created at `site`, holding `next`.
unsafe fn linked(
    descriptor: &'static TypeDescriptor,
    site: &'static prism_runtime::Location,
    next: *mut u8,
) -> *mut u8 {
    let object = prism_rt_object_allocate(descriptor, site);
    *(object as *mut *mut u8) = next;
    object
}

fn report_lines() -> Vec<String> {
    prism_runtime::object_report()
        .map(|report| report.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// `execution`, "Leaked objects are grouped and the list is cut".
#[test]
fn leaked_objects_are_grouped_and_the_list_is_cut() {
    static SITE: prism_runtime::Location = prism_runtime::Location::new("main.prism", 4, 9);
    static LEAF: TypeDescriptor = TypeDescriptor::new("leaf", 8, 8, [31; 32]);
    let _lock = prism_runtime::test_lock();
    start_checked();
    assert_eq!(prism_runtime::object_report(), None, "no object is live");
    let a = named_descriptor("A".to_string(), &LEAF);
    // SAFETY: the objects are left live on purpose.
    unsafe {
        // Made in an order that is not the report's.
        for index in (0..22).rev() {
            let other = named_descriptor(format!("B{:02}", index), &LEAF);
            prism_rt_object_allocate(other, &SITE);
            if index % 8 == 0 {
                prism_rt_object_allocate(a, &SITE);
            }
        }
    }
    let lines = report_lines();
    assert_eq!(lines[0], "allocation check: objects still live at exit: 25");
    assert_eq!(lines[1], "  A, created at main.prism:4:9: 3");
    let expected: Vec<String> = (0..19)
        .map(|index| format!("  B{:02}, created at main.prism:4:9: 1", index))
        .collect();
    assert_eq!(lines[2..21], expected[..]);
    assert_eq!(lines[21], "  ... and 3 more");
    assert_eq!(lines.len(), 22, "no cycle among them: {:#?}", lines);
    // The same report again: nothing in it depends on an address or on the order of a table.
    assert_eq!(report_lines(), lines);
    prism_runtime::start(Vec::new(), false);
    assert_eq!(prism_runtime::object_report(), None, "outside the check");
}

/// `execution`, "Long paths and many cycles are cut".
#[test]
fn long_paths_and_many_cycles_are_cut() {
    static SITES: [prism_runtime::Location; 12] = {
        let mut sites = [prism_runtime::Location::new("ring.prism", 0, 1); 12];
        let mut index = 0;
        while index < 12 {
            sites[index] = prism_runtime::Location::new("ring.prism", index as u32 + 1, 1);
            index += 1;
        }
        sites
    };
    static ALONE: prism_runtime::Location = prism_runtime::Location::new("self.prism", 1, 1);
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: the objects are left live on purpose; each holds one reference it was given.
    unsafe {
        // A ring of 12 objects, each holding the next, made in ring order.
        let ring: Vec<*mut u8> = SITES
            .iter()
            .map(|site| linked(&LINKED, site, std::ptr::null_mut()))
            .collect();
        for (index, object) in ring.iter().enumerate() {
            *(*object as *mut *mut u8) = ring[(index + 1) % 12];
        }
        // Then 11 objects each holding itself.
        for _ in 0..11 {
            let object = linked(&LINKED, &ALONE, std::ptr::null_mut());
            *(object as *mut *mut u8) = object;
        }
    }
    let lines = report_lines();
    assert_eq!(lines[0], "allocation check: objects still live at exit: 23");
    let cycles = lines
        .iter()
        .position(|line| line == "allocation check: reference cycles: 12")
        .unwrap_or_else(|| panic!("{:#?}", lines));
    // The first 8 objects of the ring, then the cut.
    let ring: Vec<String> = (1..=8)
        .map(|line| format!("Linked (ring.prism:{}:1)", line))
        .collect();
    assert_eq!(lines[cycles + 1], format!("  {} -> ...", ring.join(" -> ")));
    // Nine lines of one object each.
    for line in &lines[cycles + 2..cycles + 11] {
        assert_eq!(line, "  Linked (self.prism:1:1) -> Linked (self.prism:1:1)");
    }
    assert_eq!(lines[cycles + 11], "  ... and 2 more");
    assert_eq!(lines.len(), cycles + 12);
    prism_runtime::start(Vec::new(), false);
}

/// A million leaked objects in a chain: the report walks them without recursion, on a thread
/// with a small stack, and finds no cycle; with the last one holding the first, one cycle.
#[test]
fn a_million_leaked_objects_are_reported_with_a_small_stack() {
    static SITE: prism_runtime::Location = prism_runtime::Location::new("chain.prism", 2, 5);
    let _lock = prism_runtime::test_lock();
    let thread = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            prism_runtime::start(Vec::new(), true);
            // SAFETY: the objects are left live on purpose.
            let (first, last) = unsafe {
                let last = linked(&LINKED, &SITE, std::ptr::null_mut());
                let mut head = last;
                for _ in 1..MANY_OBJECTS {
                    head = linked(&LINKED, &SITE, head);
                }
                (head, last)
            };
            let lines = report_lines();
            assert_eq!(
                lines,
                [
                    format!(
                        "allocation check: objects still live at exit: {}",
                        MANY_OBJECTS
                    ),
                    format!("  Linked, created at chain.prism:2:5: {}", MANY_OBJECTS),
                ]
            );
            // Closing the chain while a local reference to `first` is still held keeps the
            // million-object ring reachable (outside root): D1 reports no unreachable cycle.
            // SAFETY: `last` is live and holds nothing yet.
            unsafe {
                *(last as *mut *mut u8) = first;
                prism_rt_object_retain(first);
            }
            let lines_held = report_lines();
            assert_eq!(
                lines_held.len(),
                2,
                "outside handle keeps ring alive: {:?}",
                lines_held
            );
            // Dropping the local handle leaves the million-object ring keeping only itself alive.
            // SAFETY: `first` has count 2 (one from `last`, one from our local handle).
            unsafe {
                prism_rt_object_release(first);
            }
            let lines = report_lines();
            assert_eq!(lines[2], "allocation check: reference cycles: 1");
            assert!(lines[3].ends_with(" -> ..."), "{}", lines[3]);
            assert_eq!(lines[3].matches("Linked (chain.prism:2:5)").count(), 8);
            assert_eq!(lines.len(), 4);
            prism_runtime::start(Vec::new(), false);
        })
        .unwrap();
    thread.join().unwrap();
}

/// `execution`, "A leak of a foreign object names it".
#[test]
fn a_leak_of_a_foreign_object_names_it() {
    static SITE: prism_runtime::Location = prism_runtime::Location::new("src/store.rs", 3, 9);
    static RECORD: TypeDescriptor = TypeDescriptor {
        flags: prism_runtime::NO_CYCLE_FLAG,
        ..TypeDescriptor::new("demo::Store", 24, 8, [32; 32])
    };
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: the table is a static of the runtime; the objects are left live on purpose.
    unsafe {
        let table = &*prism_runtime::prism_rt_runtime_table();
        // The one without a site first: the report still lists it after the other.
        (table.allocate)(&RECORD, std::ptr::null());
        (table.allocate)(&RECORD, &SITE);
    }
    assert_eq!(
        report_lines(),
        [
            "allocation check: objects still live at exit: 2",
            "  demo::Store, created at src/store.rs:3:9: 1",
            "  demo::Store, created by foreign code: 1",
        ]
    );
    prism_runtime::start(Vec::new(), false);
}

/// `execution`, "A reference foreign code still holds".
#[test]
fn a_reference_foreign_code_still_holds() {
    static SITE: prism_runtime::Location = prism_runtime::Location::new("main.prism", 8, 13);
    static RECORD: TypeDescriptor = recorded("main::Model", 16, 33);
    let _lock = prism_runtime::test_lock();
    start_checked();
    let (store, store_length) = label("todo::Store");
    let (sync, sync_length) = label("todo::Sync");
    // SAFETY: the table is a static of the runtime; the object stays live through the two
    // references `todo::Store` holds.
    unsafe {
        let table = &*prism_runtime::prism_rt_runtime_table();
        let object = (table.allocate)(&RECORD, &SITE);
        (table.hold)(object, store, store_length);
        (table.hold)(object, sync, sync_length);
        (table.hold)(object, store, store_length);
        (table.unhold)(object, sync, sync_length);
        (table.release)(object);
        assert_eq!(count_word(object), 2 * ONE_REFERENCE);
        assert_eq!(
            report_lines(),
            [
                "allocation check: objects still live at exit: 1",
                "  main::Model, created at main.prism:8:13: 1",
                "allocation check: references held by foreign code: 2",
                "  main::Model, created at main.prism:8:13, held by todo::Store: 2",
            ]
        );
        // Given up, the object is destroyed and nothing is reported.
        (table.unhold)(object, store, store_length);
        (table.unhold)(object, store, store_length);
    }
    assert_eq!(drops().len(), 1);
    assert_eq!(prism_runtime::object_report(), None);
    assert_eq!(prism_runtime::finish(), 0);
}

/// The three sections of the report, in their order: the objects, the references foreign code
/// holds, the cycles. Under D1, an object held by foreign code is reachable from outside, so the
/// unreachable cycle (`a <-> b`) and the foreign-held objects are separate, and one held without
/// a site says so.
#[test]
fn the_sections_of_the_report_are_in_order() {
    static FIRST: prism_runtime::Location = prism_runtime::Location::new("main.prism", 7, 13);
    static SECOND: prism_runtime::Location = prism_runtime::Location::new("main.prism", 8, 13);
    static HELD: prism_runtime::Location = prism_runtime::Location::new("main.prism", 9, 13);
    let _lock = prism_runtime::test_lock();
    start_checked();
    let node = named_descriptor("main::Node".to_string(), &LINKED);
    let (cache, cache_length) = label("demo::Cache");
    // SAFETY: the table is a static of the runtime; the objects are left live on purpose.
    unsafe {
        let table = &*prism_runtime::prism_rt_runtime_table();
        // Unreachable cycle: `a` and `b` hold only each other (count 1 each).
        let a = linked(node, &FIRST, std::ptr::null_mut());
        let b = linked(node, &SECOND, a);
        *(a as *mut *mut u8) = b;
        // Foreign-held object with a site.
        let kept = linked(node, &HELD, std::ptr::null_mut());
        (table.hold)(kept, cache, cache_length);
        (table.release)(kept);
        // Foreign-held object without a site.
        let foreign = (table.allocate)(node, std::ptr::null());
        *(foreign as *mut *mut u8) = std::ptr::null_mut();
        (table.hold)(foreign, cache, cache_length);
        // Unbalanced calls change nothing they should not: an `unhold` of a label that holds
        // nothing is a plain release, here of the reference the test still has.
        let (other, other_length) = label("demo::Other");
        (table.retain)(foreign);
        (table.unhold)(foreign, other, other_length);
        (table.release)(foreign);
    }
    assert_eq!(
        report_lines(),
        [
            "allocation check: objects still live at exit: 4",
            "  main::Node, created at main.prism:7:13: 1",
            "  main::Node, created at main.prism:8:13: 1",
            "  main::Node, created at main.prism:9:13: 1",
            "  main::Node, created by foreign code: 1",
            "allocation check: references held by foreign code: 2",
            "  main::Node, created at main.prism:9:13, held by demo::Cache: 1",
            "  main::Node, created by foreign code, held by demo::Cache: 1",
            "allocation check: reference cycles: 1",
            "  main::Node (main.prism:7:13) -> main::Node (main.prism:8:13) -> main::Node (main.prism:7:13)",
        ]
    );
    prism_runtime::start(Vec::new(), false);
}

/// Cycles of several shapes among live objects: two cycles that share an object are one
/// component, reported once by its first-made object and a shortest path; an object that a
/// cycle holds is on none; and an outside holder (`objects[4]`) keeps the component reachable
/// until that holder is dropped.
#[test]
fn cycles_of_several_shapes() {
    /// The contents: three references or nulls.
    unsafe extern "C" fn trace_three(
        value: *const u8,
        visit: prism_runtime::VisitFunction,
        context: *mut u8,
    ) {
        for index in 0..3 {
            let held = *(value as *const *mut u8).add(index);
            if !held.is_null() {
                visit(context, held);
            }
        }
    }
    unsafe extern "C" fn drop_three(value: *mut u8) {
        for index in 0..3 {
            let held = *(value as *const *mut u8).add(index);
            if !held.is_null() {
                prism_rt_object_release(held);
            }
        }
    }
    static THREE: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_three),
        trace: Some(trace_three),
        ..TypeDescriptor::new("Three", 24, 8, [34; 32])
    };
    static SITES: [prism_runtime::Location; 7] = {
        let mut sites = [prism_runtime::Location::new("g.prism", 0, 1); 7];
        let mut index = 0;
        while index < 7 {
            sites[index] = prism_runtime::Location::new("g.prism", index as u32 + 1, 1);
            index += 1;
        }
        sites
    };
    let _lock = prism_runtime::test_lock();
    start_checked();
    // SAFETY: reference counts are maintained accurately for every stored edge.
    unsafe {
        let objects: Vec<*mut u8> = SITES
            .iter()
            .map(|site| {
                let object = prism_rt_object_allocate(&THREE, site);
                (object as *mut [*mut u8; 3]).write([std::ptr::null_mut(); 3]);
                object
            })
            .collect();
        let hold = |holder: usize, slot: usize, held: usize| {
            *(objects[holder] as *mut *mut u8).add(slot) = objects[held];
            prism_rt_object_retain(objects[held]);
        };
        // 1 -> 2 -> 3 -> 1, and 2 -> 4 -> 2: two cycles sharing 2, one component of 1 to 4.
        hold(0, 0, 1);
        hold(1, 0, 2);
        hold(2, 0, 0);
        hold(1, 1, 3);
        hold(3, 0, 1);
        // 5 holds the component and is held by nothing (outside root until dropped);
        // 3 holds 6, which holds nothing.
        hold(4, 0, 0);
        hold(2, 1, 5);
        // 7 holds itself, and the component.
        hold(6, 0, 6);
        hold(6, 1, 2);
        // Drop the test's initial handles for every object except `objects[4]`:
        // `objects[4]` still has an outside reference, keeping 0..=3 and 5 alive, while
        // `objects[6]` (which only holds itself and alive `objects[2]`) is already unreachable!
        for &index in &[0usize, 1, 2, 3, 5, 6] {
            prism_rt_object_release(objects[index]);
        }
        let lines_with_holder = report_lines();
        let cycles = lines_with_holder
            .iter()
            .position(|line| line.starts_with("allocation check: reference cycles"))
            .unwrap();
        assert_eq!(
            lines_with_holder[cycles..],
            [
                "allocation check: reference cycles: 1",
                "  Three (g.prism:7:1) -> Three (g.prism:7:1)",
            ]
        );
        // Now drop `objects[4]` (destroying it and releasing its reference to `objects[0]`):
        // the 0..=3 component becomes unreachable too.
        prism_rt_object_release(objects[4]);
    }
    let lines = report_lines();
    let cycles = lines
        .iter()
        .position(|line| line.starts_with("allocation check: reference cycles"))
        .unwrap();
    assert_eq!(
        lines[cycles..],
        [
            "allocation check: reference cycles: 2",
            "  Three (g.prism:1:1) -> Three (g.prism:2:1) -> Three (g.prism:3:1) -> Three (g.prism:1:1)",
            "  Three (g.prism:7:1) -> Three (g.prism:7:1)",
        ]
    );
    prism_runtime::start(Vec::new(), false);
}

/// The table's entries check the thread only under the allocation check, and pass on the
/// thread that allocated the object (`execution`, "An Object Is Used Only on the Thread That
/// Made It"; the failing side is a child process in `allocation_check_tests.rs`).
#[test]
fn the_tables_entries_pass_on_the_owning_thread_and_without_the_check() {
    static RECORD: TypeDescriptor = recorded("Bound", 8, 35);
    let _lock = prism_runtime::test_lock();
    let (name, length) = label("demo::Handle");
    // SAFETY: the table is a static of the runtime.
    let table = unsafe { &*prism_runtime::prism_rt_runtime_table() };
    // Under the check, on the owning thread: every entry passes.
    start_checked();
    // SAFETY: the references taken are given up, on the thread that allocated the object.
    unsafe {
        let object = (table.allocate)(&RECORD, std::ptr::null());
        (table.retain)(object);
        (table.hold)(object, name, length);
        (table.unhold)(object, name, length);
        (table.release)(object);
        (table.release)(object);
    }
    assert_eq!(drops().len(), 1);
    assert_eq!(prism_runtime::finish(), 0);
    // Without the check nothing is looked up: another thread's calls pass (the rule that an
    // object belongs to one thread still holds; here the first thread waits meanwhile).
    prism_runtime::start(Vec::new(), false);
    DROPS.lock().unwrap().clear();
    // SAFETY: the object is used by one thread at a time.
    unsafe {
        let object = (table.allocate)(&RECORD, std::ptr::null()) as usize;
        std::thread::spawn(move || {
            let object = object as *mut u8;
            (table.retain)(object);
            (table.hold)(object, name_of("demo::Handle"), 12);
            (table.unhold)(object, name_of("demo::Handle"), 12);
            (table.release)(object);
        })
        .join()
        .unwrap();
        assert_eq!(count_word(object as *mut u8), ONE_REFERENCE);
        (table.release)(object as *mut u8);
    }
    assert_eq!(drops().len(), 1);
    // An object the check does not know, made before the run started, passes too.
    // SAFETY: as above.
    unsafe {
        let early = (table.allocate)(&RECORD, std::ptr::null());
        prism_runtime::start(Vec::new(), true);
        DROPS.lock().unwrap().clear();
        (table.retain)(early);
        (table.release)(early);
        assert_eq!(count_word(early), ONE_REFERENCE);
        // It is not the run's to free: leave it.
    }
    prism_runtime::start(Vec::new(), false);
}

/// The address of static text, for a closure that cannot capture a raw pointer.
fn name_of(text: &'static str) -> *const u8 {
    text.as_ptr()
}

/// Task 2.2 (D1): every kind of outside holder — a frame local, a composition slot (`Any` word
/// retained outside the object graph), a handler / foreign hold, a static or frame object, an
/// untraced legacy environment, an object under construction, and an object being destroyed —
/// keeps a cycle reachable (zero false positives) and D1 writes no count word.
#[test]
fn d1_outside_holders_prevent_false_cycle_reports_and_never_write_counts() {
    static A_SITE: prism_runtime::Location = prism_runtime::Location::new("outside.prism", 1, 1);
    static B_SITE: prism_runtime::Location = prism_runtime::Location::new("outside.prism", 2, 1);
    static ENV_SITE: prism_runtime::Location = prism_runtime::Location::new("outside.prism", 3, 1);
    static UNTRACED_ENV: TypeDescriptor = TypeDescriptor {
        flags: 0,
        ..TypeDescriptor::new("LegacyClosureEnv", 8, 8, [61; 32])
    };
    static TRACED_PANIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    unsafe extern "C" fn trace_must_not_run(
        _: *const u8,
        _: prism_runtime::VisitFunction,
        _: *mut u8,
    ) {
        TRACED_PANIC.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    static DESTROYING_NODE: TypeDescriptor = TypeDescriptor {
        trace: Some(trace_must_not_run),
        ..TypeDescriptor::new("DestroyingNode", 8, 8, [62; 32])
    };

    /// Helper: builds `a <-> b` with balanced internal counts (1 each), PLUS an extra outside
    /// reference on `a` (`a.rc = 2, b.rc = 1`) that the caller owns.
    unsafe fn make_cycle_with_handle() -> (*mut u8, *mut u8) {
        let a = linked(&LINKED, &A_SITE, std::ptr::null_mut());
        let b = linked(&LINKED, &B_SITE, a);
        *(a as *mut *mut u8) = b;
        // Retain `a` once more so caller owns a frame handle (`a.rc = 2, b.rc = 1`).
        prism_rt_object_retain(a);
        (a, b)
    }

    let _lock = prism_runtime::test_lock();

    // (a) Frame value holding a cycle member, plus verifying count words are never modified.
    start_checked();
    unsafe {
        let (a, b) = make_cycle_with_handle();
        let before = (count_word(a), count_word(b));
        let lines = report_lines();
        assert!(
            !lines.iter().any(|l| l.contains("reference cycles")),
            "frame handle must keep cycle alive: {:?}",
            lines
        );
        assert_eq!((count_word(a), count_word(b)), before, "D1 writes no count");
        prism_rt_object_release(a);
        let before_unreachable = (count_word(a), count_word(b));
        let lines = report_lines();
        assert!(
            lines
                .iter()
                .any(|l| l == "allocation check: reference cycles: 1"),
            "once frame handle drops, cycle is reported: {:?}",
            lines
        );
        assert_eq!(
            (count_word(a), count_word(b)),
            before_unreachable,
            "D1 writes no count even when finding a cycle"
        );
    }

    // (b) Composition slot holding an `Any` word (retained via `prism_rt_word_retain`, untraced).
    start_checked();
    unsafe {
        let (a, _b) = make_cycle_with_handle();
        let slot_word = a as u64;
        prism_runtime::prism_rt_word_retain(slot_word);
        prism_rt_object_release(a);
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "composition slot must keep cycle alive"
        );
        prism_runtime::prism_rt_word_release(slot_word);
        assert!(
            report_lines()
                .iter()
                .any(|l| l == "allocation check: reference cycles: 1"),
            "once composition slot releases, cycle is reported"
        );
    }

    // (c) Handler / Modifier entry holding via `RuntimeTable::hold`.
    start_checked();
    unsafe {
        let table = &*prism_runtime::prism_rt_runtime_table();
        let (a, _b) = make_cycle_with_handle();
        let (handler, handler_len) = label("ui::ClickHandler");
        (table.hold)(a, handler, handler_len);
        prism_rt_object_release(a);
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "handler hold must keep cycle alive"
        );
        (table.unhold)(a, handler, handler_len);
        assert!(
            report_lines()
                .iter()
                .any(|l| l == "allocation check: reference cycles: 1"),
            "once handler unholds, cycle is reported"
        );
    }

    // (d) Static object and frame-flagged object: never reported as unreachable cycles.
    start_checked();
    unsafe {
        let (a, b) = make_cycle_with_handle();
        // Simulate a static root retaining `a` (static object is not in `OBJECTS.live`).
        prism_rt_object_retain(a);
        prism_rt_object_release(a);
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "static root retaining cycle member must keep cycle alive"
        );
        // Also verify STATIC_BIT and FRAME_BIT on tracked objects treat them as outside roots.
        let s = linked(&LINKED, &A_SITE, std::ptr::null_mut());
        *(s as *mut *mut u8) = s;
        (*ObjectHeader::of(s)).count = prism_runtime::STATIC_COUNT_WORD;
        let f = linked(&LINKED, &B_SITE, std::ptr::null_mut());
        *(f as *mut *mut u8) = f;
        (*ObjectHeader::of(f)).count = prism_runtime::FRAME_COUNT_WORD;
        let _ = (a, b);
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "STATIC_BIT and FRAME_BIT objects must be treated as outside roots"
        );
    }

    // (e) Untraced legacy closure environment (`trace: None`) holding a counted reference to `a`.
    start_checked();
    unsafe {
        let (a, _b) = make_cycle_with_handle();
        let env = prism_rt_object_allocate(&UNTRACED_ENV, &ENV_SITE);
        *(env as *mut *mut u8) = a; // transfers caller's handle on `a` into untraced `env`
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "untraced environment holding cycle member must hide cycle rather than invent one"
        );
    }

    // (f) Object under construction: zeroed allocation whose `init` wired a child pointing back
    // to `this` while the constructor frame still owns `this`.
    start_checked();
    unsafe {
        let this_obj = prism_rt_object_allocate_zeroed(&LINKED, &A_SITE);
        // `this` starts with null link and rc = 1: clearly not a cycle.
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "fresh zeroed object under construction must report no cycle"
        );
        // `init` constructs child pointing back to `this` and stores it on `this`, while
        // constructor frame still holds `this` (`this.rc = 2`).
        prism_rt_object_retain(this_obj);
        let child = linked(&LINKED, &B_SITE, this_obj);
        *(this_obj as *mut *mut u8) = child;
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "object under construction with back-link must report no cycle while constructor runs"
        );
    }

    // (g) Object being destroyed (`DESTROYING_BIT`): trace entry must NOT be invoked, and neither
    // the destroying object nor its peer is reported as a cycle.
    start_checked();
    TRACED_PANIC.store(false, std::sync::atomic::Ordering::SeqCst);
    unsafe {
        let dying = prism_rt_object_allocate(&DESTROYING_NODE, &A_SITE);
        let peer = linked(&LINKED, &B_SITE, dying);
        *(dying as *mut *mut u8) = peer;
        // Simulate `destroy_now` setting `DESTROYING_COUNT_WORD` while drop runs.
        let header = ObjectHeader::of(dying);
        (*header).count = prism_runtime::DESTROYING_COUNT_WORD;
        let before = (*header).count;
        let lines = report_lines();
        assert!(
            !TRACED_PANIC.load(std::sync::atomic::Ordering::SeqCst),
            "D1 must never trace an object with DESTROYING_BIT set"
        );
        assert!(
            !lines.iter().any(|l| l.contains("reference cycles")),
            "destroying object and its children must not be reported as a cycle: {:?}",
            lines
        );
        assert_eq!(
            (*header).count,
            before,
            "D1 must not mutate DESTROYING_COUNT_WORD"
        );
    }

    prism_runtime::start(Vec::new(), false);
}

/// Task 2.2 (D1 + `shared-function-values` part closures): verifies exact inside-count
/// accounting for every part-closure shape — owner-held, unreachable cycle with owner-held part
/// closure, outside-held part closure via direct `Fn` / `Any?` / struct field / `WordArray`,
/// double-count regression checks, and live outside root (heap or stack) keeping owner alive.
#[test]
fn d1_part_closures_exact_inside_counts() {
    use prism_runtime::closure::{Capture, ClosureTable, CAPTURE_PART_OWNER, DESCRIBED, PART};

    #[repr(C)]
    struct Model {
        peer: *mut u8,
        on_click: *mut u8,
        any: u64,
        struct_fn: *mut u8,
    }
    unsafe extern "C" fn trace_model(
        value: *const u8,
        visit: prism_runtime::VisitFunction,
        context: *mut u8,
    ) {
        let m = &*(value as *const Model);
        if !m.peer.is_null() {
            visit(context, m.peer);
        }
        if !m.on_click.is_null() {
            // Direct class function property: visits only the closure object.
            visit(context, m.on_click);
        }
        if m.any != 0 {
            prism_runtime::prism_rt_word_trace(m.any, visit, context);
        }
        if !m.struct_fn.is_null() {
            prism_runtime::prism_rt_trace_function_outside(m.struct_fn, visit, context);
        }
    }
    unsafe extern "C" fn drop_model(value: *mut u8) {
        let m = &*(value as *const Model);
        if !m.peer.is_null() {
            prism_rt_object_release(m.peer);
        }
        if !m.on_click.is_null() {
            prism_runtime::prism_rt_part_closure_release_from_owner(m.on_click, value);
        }
        if m.any != 0 {
            prism_runtime::prism_rt_word_release(m.any);
        }
        if !m.struct_fn.is_null() {
            prism_rt_object_release(m.struct_fn);
        }
    }

    #[repr(C)]
    struct PartDescriptor {
        descriptor: TypeDescriptor,
        table: ClosureTable,
        captures: [Capture; 1],
    }
    static SLOT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static PART_SITE: prism_runtime::Location = prism_runtime::Location::new("part.prism", 10, 5);
    static MODEL_SITE: prism_runtime::Location = prism_runtime::Location::new("part.prism", 20, 5);
    static OTHER_SITE: prism_runtime::Location = prism_runtime::Location::new("part.prism", 30, 5);

    static MODEL_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_model),
        trace: Some(trace_model),
        ..TypeDescriptor::new("main::Model", std::mem::size_of::<Model>(), 8, [71; 32])
    };
    let part_desc = PartDescriptor {
        descriptor: TypeDescriptor {
            flags: prism_runtime::CLOSURE_FLAG,
            drop: Some(prism_runtime::prism_rt_closure_drop),
            trace: Some(prism_runtime::prism_rt_closure_trace),
            ..TypeDescriptor::new("() -> Unit", 8, 8, [72; 32])
        },
        table: ClosureTable {
            slot: (&SLOT as *const std::sync::atomic::AtomicUsize).cast(),
            site: &PART_SITE,
            flags: DESCRIBED | PART,
            capture_count: 1,
        },
        captures: [Capture {
            kind: CAPTURE_PART_OWNER,
            offset: 0,
        }],
    };

    unsafe fn make_model_with_part(
        part_desc: &TypeDescriptor,
        site: *const prism_runtime::Location,
    ) -> (*mut u8, *mut u8) {
        let m = prism_rt_object_allocate_zeroed(&MODEL_DESC, site);
        prism_rt_object_retain(m);
        let p = prism_runtime::prism_rt_closure_allocate_part(part_desc);
        p.cast::<*mut u8>().write(m);
        (*(m as *mut Model)).on_click = p;
        prism_runtime::prism_rt_part_closure_store_to_owner(p, m);
        (m, p)
    }

    let _lock = prism_runtime::test_lock();

    // 1. Live owner + its own part closure -> ZERO false cycle report.
    start_checked();
    unsafe {
        let (m, _p) = make_model_with_part(&part_desc.descriptor, &MODEL_SITE);
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "live owner with own part closure must not report a cycle"
        );
        prism_rt_object_release(m);
    }
    assert_eq!(prism_runtime::finish(), 0);

    // 2. Unreachable cycle `A -> B -> A` where `A` owns a part closure -> part closure is NOT
    // an outside root of `A`, and `A -> B -> A` IS reported.
    start_checked();
    unsafe {
        let (a, _p) = make_model_with_part(&part_desc.descriptor, &MODEL_SITE);
        let b = prism_rt_object_allocate_zeroed(&MODEL_DESC, &OTHER_SITE);
        (*(a as *mut Model)).peer = b;
        prism_rt_object_retain(b);
        (*(b as *mut Model)).peer = a;
        prism_rt_object_retain(a);
        // Drop both local handles so only `a <-> b` (and `a.on_click -> p`) remain.
        prism_rt_object_release(a);
        prism_rt_object_release(b);
        let lines = report_lines();
        assert!(
            lines
                .iter()
                .any(|l| l == "allocation check: reference cycles: 1"),
            "unreachable A <-> B where A owns a part closure must be reported: {:?}",
            lines
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("main::Model (part.prism:20:5) -> main::Model (part.prism:30:5) -> main::Model (part.prism:20:5)")),
            "cycle path should be A -> B -> A: {:?}",
            lines
        );
    }

    // 3. Double-counting regression (Any? word): outside holder `X != O` holds `O`'s part
    // closure `P` in `X.any`, `O.peer = X`, and caller STILL holds one local ref to `O`.
    // Must NOT falsely report a cycle while local holds `O`; MUST report once local releases `O`.
    start_checked();
    unsafe {
        let (o, p) = make_model_with_part(&part_desc.descriptor, &MODEL_SITE);
        let x = prism_rt_object_allocate_zeroed(&MODEL_DESC, &OTHER_SITE);
        // `X.any = P` (outside share: retains both `P` and `O`).
        (*(x as *mut Model)).any = prism_runtime::prism_rt_closure_share(p) as u64;
        // `O.peer = X` (transfers caller's handle on `X` to `O`).
        (*(o as *mut Model)).peer = x;
        // Caller STILL holds 1 local ref to `O` (`O.rc == 2`, `inside[O] == 1`).
        let while_live = report_lines();
        assert!(
            !while_live.iter().any(|l| l.contains("reference cycles")),
            "no double-counting of part owner through X.any: {:?}",
            while_live
        );
        // Release local ref to `O` (`O.rc == 1 == inside[O]`, `X.rc == 1 == inside[X]`):
        // now `O -> X -> O` is a true unreachable cycle.
        prism_rt_object_release(o);
        let once_dead = report_lines();
        assert!(
            once_dead
                .iter()
                .any(|l| l == "allocation check: reference cycles: 1"),
            "unreachable cycle through outside X.any -> part -> O must be reported: {:?}",
            once_dead
        );
    }

    // 4. Double-counting regression (struct fn via `prism_rt_trace_function_outside`):
    // outside holder `X != O` holds `P` in `X.struct_fn`, `O.peer = X`, caller holds local `O`.
    start_checked();
    unsafe {
        let (o, p) = make_model_with_part(&part_desc.descriptor, &MODEL_SITE);
        let x = prism_rt_object_allocate_zeroed(&MODEL_DESC, &OTHER_SITE);
        (*(x as *mut Model)).struct_fn = prism_runtime::prism_rt_closure_share(p);
        (*(o as *mut Model)).peer = x;
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "no double-counting of part owner through X.struct_fn"
        );
        prism_rt_object_release(o);
        assert!(
            report_lines()
                .iter()
                .any(|l| l == "allocation check: reference cycles: 1"),
            "unreachable cycle through outside X.struct_fn -> part -> O must be reported"
        );
    }

    // 5. Self-cycle through `O`'s own `struct_fn` (`prism_rt_trace_function_outside`):
    // `O.struct_fn = share(P)` creates a real self-cycle once local `O` releases.
    start_checked();
    unsafe {
        let (o, p) = make_model_with_part(&part_desc.descriptor, &MODEL_SITE);
        (*(o as *mut Model)).struct_fn = prism_runtime::prism_rt_closure_share(p);
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "local ref to O keeps self-cycle alive"
        );
        prism_rt_object_release(o);
        assert!(
            report_lines()
                .iter()
                .any(|l| l == "allocation check: reference cycles: 1"),
            "self-cycle through O.struct_fn must be reported once unreachable"
        );
    }

    // 6. Unreachable `Model` whose part closure is held by a live outside root (both via a live
    // heap holder `H` and via a direct stack handle `cb`): `Model` stays reachable, ZERO false
    // cycle report even if `Model` itself participates in `Model <-> Peer`.
    start_checked();
    unsafe {
        let (m, p) = make_model_with_part(&part_desc.descriptor, &MODEL_SITE);
        let peer = prism_rt_object_allocate_zeroed(&MODEL_DESC, &OTHER_SITE);
        (*(m as *mut Model)).peer = peer;
        prism_rt_object_retain(peer);
        (*(peer as *mut Model)).peer = m;
        prism_rt_object_retain(m);
        // (6a) Direct stack variable `cb` holds `share(p)` while local `m` and `peer` drop.
        let cb = prism_runtime::prism_rt_closure_share(p);
        prism_rt_object_release(m);
        prism_rt_object_release(peer);
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "stack variable holding part closure must keep owner cycle reachable"
        );
        // (6b) Move `cb` into a live heap holder `h` (`h` has an outside stack ref).
        let h = prism_rt_object_allocate_zeroed(&MODEL_DESC, &OTHER_SITE);
        (*(h as *mut Model)).struct_fn = cb; // transfers `cb` ownership into `h`
        assert!(
            !report_lines()
                .iter()
                .any(|l| l.contains("reference cycles")),
            "live heap holder of part closure must keep owner cycle reachable"
        );
        // Dropping `h` releases `cb` -> releases `p` and `m` -> now `m <-> peer` is unreachable.
        prism_rt_object_release(h);
        assert!(
            report_lines()
                .iter()
                .any(|l| l == "allocation check: reference cycles: 1"),
            "once live outside holder of part closure drops, owner cycle is reported"
        );
    }

    prism_runtime::start(Vec::new(), false);
}

/// Task 3.2 (D3): `report_new_cycles` formats live/session cycle reports with object counts,
/// retained bytes (including unreachable held leaves, excluding live shared objects), `.property`
/// names, `@Weak` help selection (last nullable ref vs `@Weak { ... }` vs fallback), remembers
/// reported addresses until freed, frees nothing, and writes no count word.
#[test]
fn d3_live_cycle_report_formatting_and_deduplication() {
    use prism_object::{
        TraceField, TraceFieldTable, FIELD_NAMES_FLAG, TRACE_FIELD_NULLABLE_REF,
        TRACE_FIELD_THIS_CAPTURE, TRACE_SLOT_POINTER,
    };

    #[repr(C)]
    struct NamedNodeDescriptor {
        descriptor: TypeDescriptor,
        fields_ptr: *const TraceFieldTable,
    }
    unsafe impl Sync for NamedNodeDescriptor {}
    #[repr(C)]
    struct SingleFieldTable {
        header: TraceFieldTable,
        fields: [TraceField; 2],
    }

    unsafe extern "C" fn trace_pair(
        value: *const u8,
        visit: prism_runtime::VisitFunction,
        context: *mut u8,
    ) {
        let slots = value as *const *mut u8;
        for i in 0..2 {
            let p = *slots.add(i);
            if !p.is_null() {
                visit(context, p);
            }
        }
    }
    unsafe extern "C" fn drop_pair(value: *mut u8) {
        let slots = value as *const *mut u8;
        for i in 0..2 {
            let p = *slots.add(i);
            if !p.is_null() {
                prism_rt_object_release(p);
            }
        }
    }

    static SITE_A: prism_runtime::Location = prism_runtime::Location::new("d3.prism", 10, 5);
    static SITE_B: prism_runtime::Location = prism_runtime::Location::new("d3.prism", 11, 5);
    static SITE_LEAF: prism_runtime::Location = prism_runtime::Location::new("d3.prism", 12, 5);

    static LEAF_DESC: TypeDescriptor = TypeDescriptor {
        flags: prism_runtime::NO_CYCLE_FLAG,
        ..TypeDescriptor::new("main::Leaf", 16, 8, [81; 32])
    };
    static TABLE_A: SingleFieldTable = SingleFieldTable {
        header: TraceFieldTable {
            super_table: std::ptr::null(),
            super_trace_slot: std::ptr::null(),
            base_offset: 0,
            field_count: 2,
        },
        fields: [
            TraceField {
                name: b"forward".as_ptr(),
                name_length: 7,
                offset: 0,
                flags: TRACE_SLOT_POINTER | TRACE_FIELD_NULLABLE_REF,
                sub_trace: None,
            },
            TraceField {
                name: b"leaf".as_ptr(),
                name_length: 4,
                offset: 8,
                flags: TRACE_SLOT_POINTER,
                sub_trace: None,
            },
        ],
    };
    static TABLE_B: SingleFieldTable = SingleFieldTable {
        header: TraceFieldTable {
            super_table: std::ptr::null(),
            super_trace_slot: std::ptr::null(),
            base_offset: 0,
            field_count: 2,
        },
        fields: [
            TraceField {
                name: b"parent".as_ptr(),
                name_length: 6,
                offset: 0,
                flags: TRACE_SLOT_POINTER | TRACE_FIELD_NULLABLE_REF,
                sub_trace: None,
            },
            TraceField {
                name: b"shared".as_ptr(),
                name_length: 6,
                offset: 8,
                flags: TRACE_SLOT_POINTER,
                sub_trace: None,
            },
        ],
    };
    static DESC_A: NamedNodeDescriptor = NamedNodeDescriptor {
        descriptor: TypeDescriptor {
            flags: FIELD_NAMES_FLAG,
            drop: Some(drop_pair),
            trace: Some(trace_pair),
            ..TypeDescriptor::new("main::A", 16, 8, [82; 32])
        },
        fields_ptr: &TABLE_A.header,
    };
    static DESC_B: NamedNodeDescriptor = NamedNodeDescriptor {
        descriptor: TypeDescriptor {
            flags: FIELD_NAMES_FLAG,
            drop: Some(drop_pair),
            trace: Some(trace_pair),
            ..TypeDescriptor::new("main::B", 16, 8, [83; 32])
        },
        fields_ptr: &TABLE_B.header,
    };
    static TABLE_LAMBDA: SingleFieldTable = SingleFieldTable {
        header: TraceFieldTable {
            super_table: std::ptr::null(),
            super_trace_slot: std::ptr::null(),
            base_offset: 0,
            field_count: 2,
        },
        fields: [
            TraceField {
                name: b"this".as_ptr(),
                name_length: 4,
                offset: 0,
                flags: TRACE_SLOT_POINTER | TRACE_FIELD_THIS_CAPTURE,
                sub_trace: None,
            },
            TraceField {
                name: b"unused".as_ptr(),
                name_length: 6,
                offset: 8,
                flags: TRACE_SLOT_POINTER,
                sub_trace: None,
            },
        ],
    };
    static DESC_LAMBDA: NamedNodeDescriptor = NamedNodeDescriptor {
        descriptor: TypeDescriptor {
            flags: FIELD_NAMES_FLAG,
            drop: Some(drop_pair),
            trace: Some(trace_pair),
            ..TypeDescriptor::new("() -> Unit", 16, 8, [84; 32])
        },
        fields_ptr: &TABLE_LAMBDA.header,
    };

    let _lock = prism_runtime::test_lock();
    // Run with live-object tracking ON, full allocation check OFF (watch-session mode!).
    prism_runtime::start_with_tracking(Vec::new(), false, true);
    unsafe {
        // Build cycle A <-> B, where A holds an unreachable leaf (32 bytes = 16 header + 16 body)
        // and B holds a LIVE shared leaf (still held on the stack, so NOT counted in cycle bytes).
        let a = prism_rt_object_allocate_zeroed(&DESC_A.descriptor, &SITE_A);
        let b = prism_rt_object_allocate_zeroed(&DESC_B.descriptor, &SITE_B);
        let dead_leaf = prism_rt_object_allocate_zeroed(&LEAF_DESC, &SITE_LEAF);
        let live_leaf = prism_rt_object_allocate_zeroed(&LEAF_DESC, &SITE_LEAF);

        *(a as *mut *mut u8).add(0) = b;
        *(a as *mut *mut u8).add(1) = dead_leaf; // transfers ownership of dead_leaf
        *(b as *mut *mut u8).add(0) = a;
        prism_rt_object_retain(live_leaf);
        *(b as *mut *mut u8).add(1) = live_leaf; // live_leaf has rc = 2 (stack + B)

        let counts_before = (count_word(a), count_word(b), count_word(dead_leaf));
        let first_report = prism_runtime::report_new_cycles().expect("must report new cycle");
        // 3 unreachable objects (A: 32B, B: 32B, dead_leaf: 32B) = 96 bytes; live_leaf excluded!
        assert_eq!(
            first_report,
            concat!(
                "cycle: 2 objects that only each other keep alive (96 bytes with what it holds)\n",
                "  main::A (d3.prism:10:5) .forward -> main::B (d3.prism:11:5) .parent -> main::A (d3.prism:10:5)\n",
                "  = help: mark one reference of the cycle '@Weak', for example 'parent' of 'main::B', or clear it when the owner is done"
            )
        );
        // Must free nothing and write no count word!
        assert_eq!(
            (count_word(a), count_word(b), count_word(dead_leaf)),
            counts_before
        );
        // Deduplication: running again reports NOTHING!
        assert_eq!(prism_runtime::report_new_cycles(), None);

        // Break the cycle and free A, B, dead_leaf, live_leaf cleanly.
        *(a as *mut *mut u8).add(0) = std::ptr::null_mut();
        prism_rt_object_release(b); // frees B -> releases A -> frees A & dead_leaf
        prism_rt_object_release(live_leaf);

        // Build a brand-new cycle (possibly reusing A's freed pool address!) involving a
        // `this`-capturing lambda: must be reported (proving `forget_object` cleared `reported`)
        // and help must suggest `'@Weak { ... }'`.
        let a2 = prism_rt_object_allocate_zeroed(&DESC_A.descriptor, &SITE_A);
        let lam = prism_rt_object_allocate_zeroed(&DESC_LAMBDA.descriptor, &SITE_B);
        *(a2 as *mut *mut u8).add(0) = lam;
        *(lam as *mut *mut u8).add(0) = a2;
        let second_report = prism_runtime::report_new_cycles().expect("new cycle after free");
        assert!(
            second_report.contains("for example '@Weak { ... }'"),
            "lambda this-capture must suggest @Weak {{ ... }}:\n{}",
            second_report
        );
        assert_eq!(prism_runtime::report_new_cycles(), None);

        // Clean up second cycle.
        *(a2 as *mut *mut u8).add(0) = std::ptr::null_mut();
        prism_rt_object_release(lam);

        // Self-cycle wording: "cycle: 1 object that keeps itself alive".
        let solo = prism_rt_object_allocate_zeroed(&DESC_A.descriptor, &SITE_A);
        *(solo as *mut *mut u8).add(0) = solo;
        let solo_report = prism_runtime::report_new_cycles().expect("self-cycle");
        assert!(
            solo_report.starts_with(
                "cycle: 1 object that keeps itself alive (32 bytes with what it holds)\n"
            ),
            "self-cycle wording:\n{}",
            solo_report
        );
        *(solo as *mut *mut u8).add(0) = std::ptr::null_mut();
        prism_rt_object_release(solo);
    }
    prism_runtime::start(Vec::new(), false);
}

/// Finding 1 (`cycle-reports`): Dropping the last outside reference to an existing cycle
/// (`rc: 2 -> 1`) frees zero objects and adds zero instructions to `prism_rt_object_release`;
/// notifying `record_object_activity()` (as Wave 2's session driver does after any UI event,
/// composition pass, side effect, or reload) advances `object_activity()`, and
/// `report_new_cycles()` transitions from `None` to `Some(...)`.
#[test]
fn object_activity_advances_on_non_freeing_release_exposing_cycle() {
    unsafe extern "C" fn trace_one(
        value: *const u8,
        visit: prism_runtime::VisitFunction,
        context: *mut u8,
    ) {
        let ptr = *(value as *const *mut u8);
        if !ptr.is_null() {
            visit(context, ptr);
        }
    }
    unsafe extern "C" fn drop_one(value: *mut u8) {
        let ptr = *(value as *const *mut u8);
        if !ptr.is_null() {
            prism_rt_object_release(ptr);
        }
    }
    static SITE: prism_runtime::Location = prism_runtime::Location::new("activity.prism", 5, 5);
    static NODE_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_one),
        trace: Some(trace_one),
        ..TypeDescriptor::new("main::Node", 8, 8, [91; 32])
    };
    let _lock = prism_runtime::test_lock();
    prism_runtime::start_with_tracking(Vec::new(), false, true);
    unsafe {
        let before_alloc = prism_runtime::object_activity();
        let a = prism_rt_object_allocate_zeroed(&NODE_DESC, &SITE);
        let b = prism_rt_object_allocate_zeroed(&NODE_DESC, &SITE);
        assert!(prism_runtime::object_activity() >= before_alloc + 2);
        // Form cycle A <-> B while keeping an outside reference to A (A.rc = 2, B.rc = 1).
        *(a as *mut *mut u8) = b;
        prism_rt_object_retain(a);
        *(b as *mut *mut u8) = a;

        // While the outside reference keeps A alive, no cycle is reported.
        assert_eq!(prism_runtime::report_new_cycles(), None);

        let before_event = prism_runtime::object_activity();
        // Drop the outside reference: A.rc goes 2 -> 1, freeing ZERO objects.
        prism_rt_object_release(a);
        // Session driver records that an event/pass/reload ran.
        prism_runtime::record_object_activity();
        let after_event = prism_runtime::object_activity();
        assert!(
            after_event > before_event,
            "record_object_activity must advance object_activity ({} -> {})",
            before_event,
            after_event
        );

        let report = prism_runtime::report_new_cycles().expect("cycle must now be reported");
        assert!(
            report.starts_with("cycle: 2 objects that only each other keep alive ("),
            "unexpected report:\n{}",
            report
        );

        // Clean up cycle: freeing objects also advances object_activity().
        let before_free = prism_runtime::object_activity();
        *(a as *mut *mut u8) = std::ptr::null_mut();
        prism_rt_object_release(b);
        assert!(prism_runtime::object_activity() >= before_free + 2);
    }
    prism_runtime::start(Vec::new(), false);
}

/// Finding 4 (`cycle-reports`): Calling `report_new_cycles()` from a non-owner thread while a
/// run is active must fail cleanly before dereferencing any raw object pointer.
#[test]
fn report_new_cycles_rejects_off_thread_call_while_run_active() {
    let _lock = prism_runtime::test_lock();
    prism_runtime::start_with_tracking(Vec::new(), false, true);
    let result = std::thread::spawn(prism_runtime::report_new_cycles).join();
    // Reset runtime state before asserting so later tests stay clean even on failure.
    prism_runtime::start(Vec::new(), false);
    let panic = result.expect_err("off-thread report_new_cycles while active must panic");
    let message = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(|s| s.as_str()))
        .unwrap_or("");
    assert!(
        message.contains("report_new_cycles must run on the program thread"),
        "unexpected panic message: {:?}",
        message
    );
}

/// Minor polish (`cycle-reports` D3): On a cycle longer than `REPORTED_PATH` (8 steps, truncated
/// with `-> ...`), `format_help_line` must prefer a nullable class/interface property visible in
/// the first 8 steps over one hidden past `...`.
#[test]
fn d3_help_prefers_visible_step_within_reported_path() {
    use prism_object::{
        TraceField, TraceFieldTable, FIELD_NAMES_FLAG, TRACE_FIELD_NULLABLE_REF, TRACE_SLOT_POINTER,
    };

    #[repr(C)]
    struct OneFieldTable {
        header: TraceFieldTable,
        field: TraceField,
    }
    unsafe impl Sync for OneFieldTable {}

    #[repr(C)]
    struct OneFieldDesc {
        descriptor: TypeDescriptor,
        fields_ptr: *const TraceFieldTable,
    }
    unsafe impl Sync for OneFieldDesc {}

    unsafe extern "C" fn trace_one(
        value: *const u8,
        visit: prism_runtime::VisitFunction,
        context: *mut u8,
    ) {
        let ptr = *(value as *const *mut u8);
        if !ptr.is_null() {
            visit(context, ptr);
        }
    }
    unsafe extern "C" fn drop_one(value: *mut u8) {
        let ptr = *(value as *const *mut u8);
        if !ptr.is_null() {
            prism_rt_object_release(ptr);
        }
    }

    static SITE: prism_runtime::Location = prism_runtime::Location::new("long.prism", 1, 1);
    static PLAIN_TABLE: OneFieldTable = OneFieldTable {
        header: TraceFieldTable {
            super_table: std::ptr::null(),
            super_trace_slot: std::ptr::null(),
            base_offset: 0,
            field_count: 1,
        },
        field: TraceField {
            name: b"next".as_ptr(),
            name_length: 4,
            offset: 0,
            flags: TRACE_SLOT_POINTER,
            sub_trace: None,
        },
    };
    static VISIBLE_TABLE: OneFieldTable = OneFieldTable {
        header: TraceFieldTable {
            super_table: std::ptr::null(),
            super_trace_slot: std::ptr::null(),
            base_offset: 0,
            field_count: 1,
        },
        field: TraceField {
            name: b"visible".as_ptr(),
            name_length: 7,
            offset: 0,
            flags: TRACE_SLOT_POINTER | TRACE_FIELD_NULLABLE_REF,
            sub_trace: None,
        },
    };
    static HIDDEN_TABLE: OneFieldTable = OneFieldTable {
        header: TraceFieldTable {
            super_table: std::ptr::null(),
            super_trace_slot: std::ptr::null(),
            base_offset: 0,
            field_count: 1,
        },
        field: TraceField {
            name: b"hidden".as_ptr(),
            name_length: 6,
            offset: 0,
            flags: TRACE_SLOT_POINTER | TRACE_FIELD_NULLABLE_REF,
            sub_trace: None,
        },
    };
    static PLAIN_DESC: OneFieldDesc = OneFieldDesc {
        descriptor: TypeDescriptor {
            flags: FIELD_NAMES_FLAG,
            drop: Some(drop_one),
            trace: Some(trace_one),
            ..TypeDescriptor::new("main::Step", 8, 8, [92; 32])
        },
        fields_ptr: &PLAIN_TABLE.header,
    };
    static VISIBLE_DESC: OneFieldDesc = OneFieldDesc {
        descriptor: TypeDescriptor {
            flags: FIELD_NAMES_FLAG,
            drop: Some(drop_one),
            trace: Some(trace_one),
            ..TypeDescriptor::new("main::VisibleNode", 8, 8, [93; 32])
        },
        fields_ptr: &VISIBLE_TABLE.header,
    };
    static HIDDEN_DESC: OneFieldDesc = OneFieldDesc {
        descriptor: TypeDescriptor {
            flags: FIELD_NAMES_FLAG,
            drop: Some(drop_one),
            trace: Some(trace_one),
            ..TypeDescriptor::new("main::HiddenNode", 8, 8, [94; 32])
        },
        fields_ptr: &HIDDEN_TABLE.header,
    };

    let _lock = prism_runtime::test_lock();
    prism_runtime::start_with_tracking(Vec::new(), false, true);
    unsafe {
        // 10-node cycle: node 2 has `.visible` (within first 8), node 9 has `.hidden` (past `...`).
        let mut nodes = Vec::with_capacity(10);
        for i in 0..10 {
            let desc = match i {
                2 => &VISIBLE_DESC.descriptor,
                9 => &HIDDEN_DESC.descriptor,
                _ => &PLAIN_DESC.descriptor,
            };
            nodes.push(prism_rt_object_allocate_zeroed(desc, &SITE));
        }
        for i in 0..10 {
            *(nodes[i] as *mut *mut u8) = nodes[(i + 1) % 10];
        }

        let report = prism_runtime::report_new_cycles().expect("10-node cycle must report");
        assert!(
            report.contains("-> ..."),
            "path should truncate:\n{}",
            report
        );
        assert!(
            report.ends_with(
                "  = help: mark one reference of the cycle '@Weak', for example 'visible' of 'main::VisibleNode', or clear it when the owner is done"
            ),
            "help must prefer visible candidate within REPORTED_PATH over hidden past '...':\n{}",
            report
        );

        *(nodes[0] as *mut *mut u8) = std::ptr::null_mut();
        prism_rt_object_release(nodes[1]);
    }
    prism_runtime::start(Vec::new(), false);
}

// Weak references runtime tests (`weak-references`, Tasks 2.1 and 2.2).

static WEAK_SITE: prism_runtime::Location = prism_runtime::Location::new("weak.prism", 1, 1);

#[test]
fn weak_cell_target_dies_first() {
    static RECORD: TypeDescriptor = recorded("WeakTarget", 8, 201);
    let _lock = prism_runtime::test_lock();
    start_checked();
    unsafe {
        let target = prism_rt_object_allocate(&RECORD, &WEAK_SITE);
        assert_eq!(count_word(target) & prism_runtime::WEAK_BIT, 0);
        let cell = prism_runtime::prism_rt_weak_make(target);
        assert!(!cell.is_null());
        assert_eq!(prism_runtime::weak_table_len(), 1);
        assert_ne!(count_word(target) & prism_runtime::WEAK_BIT, 0);
        // Weak cell descriptor size is 8 bytes (24 bytes with 16-byte header) and NO_CYCLE_FLAG.
        let desc = &*(*ObjectHeader::of(cell)).descriptor;
        assert_eq!(desc.size, std::mem::size_of::<*mut u8>());
        assert_ne!(desc.flags & prism_runtime::NO_CYCLE_FLAG, 0);
        assert!(desc.trace.is_none());

        // Reading while alive retains target.
        let read = prism_runtime::prism_rt_weak_read(cell);
        assert_eq!(read, target);
        assert_eq!(prism_runtime::reference_count(count_word(target)), 2);
        prism_rt_object_release(read);
        assert_eq!(prism_runtime::reference_count(count_word(target)), 1);

        // Destroying target clears cell before drop entry runs.
        prism_rt_object_release(target);
        assert_eq!(drops(), vec![(target as usize, DESTROYING_COUNT_WORD)]);
        assert_eq!(prism_runtime::weak_table_len(), 0);
        assert!(prism_runtime::prism_rt_weak_read(cell).is_null());

        // Releasing weak cell frees it cleanly.
        prism_rt_object_release(cell);
    }
    let stats = allocation_statistics();
    assert_eq!(stats.live_allocations, 0);
    assert_eq!(stats.live_bytes, 0);
    assert!(prism_runtime::object_report().is_none());
}

#[test]
fn weak_cell_holders_die_first_and_remake() {
    static RECORD: TypeDescriptor = recorded("WeakTargetAlive", 8, 202);
    let _lock = prism_runtime::test_lock();
    start_checked();
    unsafe {
        let target = prism_rt_object_allocate(&RECORD, &WEAK_SITE);
        let cell1 = prism_runtime::prism_rt_weak_make(target);
        assert_ne!(count_word(target) & prism_runtime::WEAK_BIT, 0);
        assert_eq!(prism_runtime::weak_table_len(), 1);

        // Holder dies while target is still alive: clears WEAK_BIT and removes table entry.
        prism_rt_object_release(cell1);
        assert_eq!(count_word(target) & prism_runtime::WEAK_BIT, 0);
        assert_eq!(prism_runtime::weak_table_len(), 0);
        assert!(drops().is_empty());

        // Making another weak reference to the same live target allocates a fresh cell.
        let cell2 = prism_runtime::prism_rt_weak_make(target);
        assert!(!cell2.is_null());
        assert_ne!(count_word(target) & prism_runtime::WEAK_BIT, 0);
        let read = prism_runtime::prism_rt_weak_read(cell2);
        assert_eq!(read, target);
        prism_rt_object_release(read);

        prism_rt_object_release(target);
        assert!(prism_runtime::prism_rt_weak_read(cell2).is_null());
        prism_rt_object_release(cell2);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::weak_table_len(), 0);
}

#[test]
fn weak_cell_multiple_holders_independent_clear_and_overwrite() {
    static RECORD_A: TypeDescriptor = recorded("TargetA", 8, 203);
    static RECORD_B: TypeDescriptor = recorded("TargetB", 8, 204);
    let _lock = prism_runtime::test_lock();
    start_checked();
    unsafe {
        let a = prism_rt_object_allocate(&RECORD_A, &WEAK_SITE);
        let b = prism_rt_object_allocate(&RECORD_B, &WEAK_SITE);

        let w1 = prism_runtime::prism_rt_weak_make(a);
        let w2 = prism_runtime::prism_rt_weak_make(a);
        let w3 = prism_runtime::prism_rt_weak_make(a);
        assert_eq!(w1, w2);
        assert_eq!(w2, w3);
        assert_eq!(prism_runtime::reference_count(count_word(w1)), 3);

        // Clear w1 (release its cell ref): w2 and w3 keep reading A.
        prism_rt_object_release(w1);
        assert_eq!(prism_runtime::reference_count(count_word(w2)), 2);
        let r2 = prism_runtime::prism_rt_weak_read(w2);
        assert_eq!(r2, a);
        prism_rt_object_release(r2);

        // Overwrite w2 with weak reference to B: w3 still reads A, w2 reads B.
        prism_rt_object_release(w2);
        let w2_new = prism_runtime::prism_rt_weak_make(b);
        assert_ne!(w2_new, w3);
        let r_b = prism_runtime::prism_rt_weak_read(w2_new);
        assert_eq!(r_b, b);
        prism_rt_object_release(r_b);
        let r3 = prism_runtime::prism_rt_weak_read(w3);
        assert_eq!(r3, a);
        prism_rt_object_release(r3);

        // Kill A: w3 becomes null while w2_new still reads B.
        prism_rt_object_release(a);
        assert!(prism_runtime::prism_rt_weak_read(w3).is_null());
        let r_b2 = prism_runtime::prism_rt_weak_read(w2_new);
        assert_eq!(r_b2, b);
        prism_rt_object_release(r_b2);

        prism_rt_object_release(w3);
        prism_rt_object_release(w2_new);
        prism_rt_object_release(b);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::weak_table_len(), 0);
}

#[test]
fn weak_cell_target_without_drop_entry_clears_on_fast_free() {
    static NO_DROP: TypeDescriptor = TypeDescriptor {
        flags: prism_runtime::NO_CYCLE_FLAG,
        ..TypeDescriptor::new("PlainLeaf", 8, 8, [205; 32])
    };
    let _lock = prism_runtime::test_lock();
    start_checked();
    unsafe {
        let target = prism_rt_object_allocate(&NO_DROP, &WEAK_SITE);
        let cell = prism_runtime::prism_rt_weak_make(target);
        assert_eq!(prism_runtime::weak_table_len(), 1);
        prism_rt_object_release(target);
        assert_eq!(prism_runtime::weak_table_len(), 0);
        assert!(prism_runtime::prism_rt_weak_read(cell).is_null());
        prism_rt_object_release(cell);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
}

#[test]
fn weak_cell_cleared_before_own_drop_hook_and_destruction_queue() {
    use std::cell::RefCell;

    thread_local! {
        static EVENTS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    // Object whose contents hold a weak cell pointer to inspect during its own drop hook.
    #[repr(C)]
    struct Observer {
        weak_cell: *mut u8,
    }
    unsafe extern "C" fn drop_self_observer(value: *mut u8) {
        let obs = &*(value as *const Observer);
        // Own weak cell MUST already be null before this drop hook runs.
        assert!(prism_runtime::prism_rt_weak_read(obs.weak_cell).is_null());
        // Making a new weak ref to `this` while DESTROYING_BIT is set MUST return null.
        assert!(prism_runtime::prism_rt_weak_make(value).is_null());
        EVENTS.with(|e| e.borrow_mut().push("self_obs"));
        prism_rt_object_release(obs.weak_cell);
    }
    static SELF_OBS_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_self_observer),
        ..TypeDescriptor::new("SelfObserver", 8, 8, [206; 32])
    };

    // Container A drops B (queued first) and C (queued second). When B's drop hook runs, C is
    // still sitting in the destruction queue with its count word overwritten as a link pointer.
    // B reads its weak cell to C and MUST observe null without touching C!
    #[repr(C)]
    struct Container {
        first: *mut u8,
        second: *mut u8,
    }
    unsafe extern "C" fn drop_container(value: *mut u8) {
        let c = &*(value as *const Container);
        EVENTS.with(|e| e.borrow_mut().push("container"));
        prism_rt_object_release(c.first);
        prism_rt_object_release(c.second);
    }
    unsafe extern "C" fn drop_queued_reader(value: *mut u8) {
        let obs = &*(value as *const Observer);
        EVENTS.with(|e| e.borrow_mut().push("reader"));
        // C is queued right behind us: its weak cell MUST already be cleared!
        assert!(
            prism_runtime::prism_rt_weak_read(obs.weak_cell).is_null(),
            "queued target's weak cell must read null before its drop hook runs"
        );
        prism_rt_object_release(obs.weak_cell);
    }
    unsafe extern "C" fn drop_queued_target(_value: *mut u8) {
        EVENTS.with(|e| e.borrow_mut().push("target"));
    }
    static CONTAINER_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_container),
        ..TypeDescriptor::new("Container", 16, 8, [207; 32])
    };
    static READER_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_queued_reader),
        ..TypeDescriptor::new("QueuedReader", 8, 8, [208; 32])
    };
    static TARGET_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_queued_target),
        ..TypeDescriptor::new("QueuedTarget", 8, 8, [209; 32])
    };

    let _lock = prism_runtime::test_lock();
    start_checked();
    EVENTS.with(|e| e.borrow_mut().clear());
    unsafe {
        // Part 1: self-weak reference + own drop hook.
        let s = prism_rt_object_allocate(&SELF_OBS_DESC, &WEAK_SITE);
        let weak_s = prism_runtime::prism_rt_weak_make(s);
        *(s as *mut Observer) = Observer { weak_cell: weak_s };
        prism_rt_object_release(s);
        assert_eq!(prism_runtime::weak_table_len(), 0);

        // Part 2: destruction queue ordering — B reads C's weak cell while C is queued!
        let c = prism_rt_object_allocate(&TARGET_DESC, &WEAK_SITE);
        let weak_c = prism_runtime::prism_rt_weak_make(c);
        let b = prism_rt_object_allocate(&READER_DESC, &WEAK_SITE);
        *(b as *mut Observer) = Observer { weak_cell: weak_c };
        let a = prism_rt_object_allocate(&CONTAINER_DESC, &WEAK_SITE);
        *(a as *mut Container) = Container {
            first: b,
            second: c,
        };
        prism_rt_object_release(a);
    }
    EVENTS.with(|e| {
        assert_eq!(
            *e.borrow(),
            vec!["self_obs", "container", "reader", "target"]
        );
    });
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::weak_table_len(), 0);
}

#[test]
fn weak_cell_released_and_remade_during_nested_destruction() {
    #[repr(C)]
    struct Holder {
        live_target: *mut u8,
        weak_cell: *mut u8,
    }
    unsafe extern "C" fn drop_holder(value: *mut u8) {
        let h = &*(value as *const Holder);
        // Release the only weak cell to `live_target` while DESTRUCTION.active == true:
        // weak_cell_drop runs synchronously so `WEAK_BIT` and table entry are cleared now.
        prism_rt_object_release(h.weak_cell);
        assert_eq!(count_word(h.live_target) & prism_runtime::WEAK_BIT, 0);
        // Immediately make a brand-new weak cell for the still-live target!
        let fresh = prism_runtime::prism_rt_weak_make(h.live_target);
        assert!(!fresh.is_null());
        let read = prism_runtime::prism_rt_weak_read(fresh);
        assert_eq!(read, h.live_target);
        prism_rt_object_release(read);
        prism_rt_object_release(fresh);
    }
    static TARGET_DESC: TypeDescriptor = recorded("NestedLiveTarget", 8, 210);
    static HOLDER_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_holder),
        ..TypeDescriptor::new("NestedHolder", 16, 8, [211; 32])
    };

    let _lock = prism_runtime::test_lock();
    start_checked();
    unsafe {
        let target = prism_rt_object_allocate(&TARGET_DESC, &WEAK_SITE);
        let cell = prism_runtime::prism_rt_weak_make(target);
        let holder = prism_rt_object_allocate(&HOLDER_DESC, &WEAK_SITE);
        *(holder as *mut Holder) = Holder {
            live_target: target,
            weak_cell: cell,
        };
        prism_rt_object_release(holder);
        assert_eq!(prism_runtime::weak_table_len(), 0);
        assert_eq!(count_word(target) & prism_runtime::WEAK_BIT, 0);
        prism_rt_object_release(target);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::weak_table_len(), 0);
}

#[test]
fn weak_word_handles_null_immediates_static_boxes_and_heap_objects() {
    static HEAP_DESC: TypeDescriptor = recorded("WordWeakTarget", 8, 212);
    let _lock = prism_runtime::test_lock();
    start_checked();
    unsafe {
        // 1. Null word.
        assert_eq!(prism_runtime::prism_rt_weak_make_word(0), 0);
        assert_eq!(prism_runtime::prism_rt_weak_read_word(0), 0);

        // 2. Narrow immediate (Int 42): kept directly with zero allocations.
        let int_word = prism_runtime::word_layout::narrow(prism_runtime::word_layout::INT, 42);
        let stored_int = prism_runtime::prism_rt_weak_make_word(int_word);
        assert_eq!(stored_int, int_word);
        assert_eq!(prism_runtime::prism_rt_weak_read_word(stored_int), int_word);
        prism_runtime::prism_rt_word_release(stored_int);

        // 3. Boxed Long (BOX_FLAG): kept alive until storage released, zero leaks.
        let long_box = prism_runtime::prism_rt_box_long(123_456_789_012, &WEAK_SITE);
        let stored_long = prism_runtime::prism_rt_weak_make_word(long_box);
        assert_eq!(stored_long, long_box);
        // Release original box reference; WeakReference storage still keeps the number box alive.
        prism_runtime::prism_rt_word_release(long_box);
        let got_long = prism_runtime::prism_rt_weak_read_word(stored_long);
        assert_eq!(got_long, stored_long);
        assert_eq!(*(got_long as *const i64), 123_456_789_012);
        prism_runtime::prism_rt_word_release(got_long);
        prism_runtime::prism_rt_word_release(stored_long);

        // 4. Static object (STATIC_BIT): kept alive, never cleared or freed.
        let mut static_obj = OwnedObject::new(STATIC_COUNT_WORD, &HEAP_DESC);
        let static_word = static_obj.reference() as u64;
        let stored_static = prism_runtime::prism_rt_weak_make_word(static_word);
        assert_eq!(stored_static, static_word);
        let got_static = prism_runtime::prism_rt_weak_read_word(stored_static);
        assert_eq!(got_static, static_word);
        prism_runtime::prism_rt_word_release(got_static);
        prism_runtime::prism_rt_word_release(stored_static);
        assert_eq!(count_word(static_obj.reference()), STATIC_COUNT_WORD);

        // 5. Counted heap object: stored via weak cell, clears when target dies.
        let obj = prism_rt_object_allocate(&HEAP_DESC, &WEAK_SITE);
        let stored_obj = prism_runtime::prism_rt_weak_make_word(obj as u64);
        assert_ne!(stored_obj, obj as u64);
        assert_ne!(stored_obj, 0);
        let got_obj = prism_runtime::prism_rt_weak_read_word(stored_obj);
        assert_eq!(got_obj, obj as u64);
        prism_runtime::prism_rt_word_release(got_obj);
        prism_rt_object_release(obj);
        assert_eq!(prism_runtime::prism_rt_weak_read_word(stored_obj), 0);
        prism_runtime::prism_rt_word_release(stored_obj);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::weak_table_len(), 0);
}

#[test]
fn weak_cell_on_part_closure_clears_before_owner_queue_and_drop() {
    use prism_object::NEW_PART_COUNT_WORD;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static QUEUE_READS_NON_NULL: AtomicUsize = AtomicUsize::new(0);
    static SELF_DROP_READS_NON_NULL: AtomicUsize = AtomicUsize::new(0);
    static MAKE_DURING_DROP_NON_ZERO: AtomicUsize = AtomicUsize::new(0);

    // Part closure contents: offset 0 = uncounted owner pointer.
    static PART_DESC: TypeDescriptor = recorded("PartClosureWeakTest", 8, 213);

    // Model with: offset 0 = part closure (released via release_without_owner by calling
    // decrement), offset 8 = optional weak cell to probe during own drop.
    unsafe extern "C" fn drop_model(contents: *mut u8) {
        let slots = contents as *mut *mut u8;
        let part = *slots.add(0);
        let probe_cell = *slots.add(1);
        if !probe_cell.is_null() {
            let read = prism_runtime::prism_rt_weak_read_word(probe_cell as u64);
            if read != 0 {
                SELF_DROP_READS_NON_NULL.fetch_add(1, Ordering::SeqCst);
                prism_runtime::prism_rt_word_release(read);
            }
            // Attempting to create a weak reference to `part` while `owner` is destroying must
            // yield 0 (no dangling cell).
            let made = prism_runtime::prism_rt_weak_make_word(part as u64);
            if made != 0 {
                MAKE_DURING_DROP_NON_ZERO.fetch_add(1, Ordering::SeqCst);
                prism_runtime::prism_rt_word_release(made);
            }
            prism_rt_object_release(probe_cell);
        }
        if !part.is_null() {
            // Release the part closure's internal owner-held reference without decrementing owner.
            prism_runtime::prism_rt_part_closure_release_from_owner(part, contents);
        }
    }

    // Probe: offset 0 = weak cell to a queued model's part closure.
    unsafe extern "C" fn drop_probe(contents: *mut u8) {
        let cell = *(contents as *mut *mut u8);
        if !cell.is_null() {
            let read = prism_runtime::prism_rt_weak_read_word(cell as u64);
            if read != 0 {
                QUEUE_READS_NON_NULL.fetch_add(1, Ordering::SeqCst);
                prism_runtime::prism_rt_word_release(read);
            }
            prism_rt_object_release(cell);
        }
    }

    // Batch: drops probe (queued first), then model (queued second), then extra (sets model's
    // count word to a non-zero next pointer in the destruction queue).
    unsafe extern "C" fn drop_batch(contents: *mut u8) {
        let slots = contents as *mut *mut u8;
        for i in 0..3 {
            let child = *slots.add(i);
            if !child.is_null() {
                prism_rt_object_release(child);
            }
        }
    }

    static MODEL_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_model),
        ..recorded("PartOwnerModel", 16, 214)
    };
    static PROBE_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_probe),
        ..recorded("PartQueueProbe", 8, 215)
    };
    static BATCH_DESC: TypeDescriptor = TypeDescriptor {
        drop: Some(drop_batch),
        ..recorded("PartQueueBatch", 24, 216)
    };

    let _lock = prism_runtime::test_lock();
    start_checked();
    QUEUE_READS_NON_NULL.store(0, Ordering::SeqCst);
    SELF_DROP_READS_NON_NULL.store(0, Ordering::SeqCst);
    MAKE_DURING_DROP_NON_ZERO.store(0, Ordering::SeqCst);

    unsafe {
        let make_model_with_part = || -> (*mut u8, *mut u8) {
            let model = prism_rt_object_allocate_zeroed(&MODEL_DESC, &WEAK_SITE);
            let part = prism_rt_object_allocate(&PART_DESC, &WEAK_SITE);
            (*ObjectHeader::of(part)).count = NEW_PART_COUNT_WORD;
            *(part as *mut *mut u8) = model;
            *(model as *mut *mut u8) = part;
            (model, part)
        };

        // Case 1 (Reproducer A): `model` is queued in `destroy_in_turn` with a non-zero next
        // pointer (`extra`), and earlier queued `probe` reads `wcb` during its drop hook.
        let (model_a, part_a) = make_model_with_part();
        let cell_a = prism_runtime::prism_rt_weak_make_word(part_a as u64) as *mut u8;
        assert_ne!(cell_a, std::ptr::null_mut());
        assert_eq!(prism_runtime::part_weak_table_len(), 1);
        let probe = prism_rt_object_allocate_zeroed(&PROBE_DESC, &WEAK_SITE);
        *(probe as *mut *mut u8) = cell_a;
        let extra = prism_rt_object_allocate_zeroed(&PROBE_DESC, &WEAK_SITE);
        let batch = prism_rt_object_allocate_zeroed(&BATCH_DESC, &WEAK_SITE);
        *(batch as *mut *mut u8).add(0) = probe;
        *(batch as *mut *mut u8).add(1) = model_a;
        *(batch as *mut *mut u8).add(2) = extra;
        prism_rt_object_release(batch);
        assert_eq!(QUEUE_READS_NON_NULL.load(Ordering::SeqCst), 0);
        assert_eq!(prism_runtime::weak_table_len(), 0);
        assert_eq!(prism_runtime::part_weak_table_len(), 0);

        // Case 2 (Reproducer B): `model_b`'s own drop hook reads weak cell to its part closure
        // AND tries to make a new weak ref to its part closure while destroying.
        let (model_b, part_b) = make_model_with_part();
        let cell_b = prism_runtime::prism_rt_weak_make_word(part_b as u64) as *mut u8;
        assert_ne!(cell_b, std::ptr::null_mut());
        *((model_b as *mut *mut u8).add(1)) = cell_b;
        prism_rt_object_release(model_b);
        assert_eq!(SELF_DROP_READS_NON_NULL.load(Ordering::SeqCst), 0);
        assert_eq!(MAKE_DURING_DROP_NON_ZERO.load(Ordering::SeqCst), 0);
        assert_eq!(prism_runtime::weak_table_len(), 0);
        assert_eq!(prism_runtime::part_weak_table_len(), 0);

        // Case 3: Owner has BOTH an own weak cell and a part-closure weak cell; dropping the own
        // weak cell first must leave WEAK_BIT set on owner so owner death still clears part cell.
        let (model_c, part_c) = make_model_with_part();
        let own_cell = prism_runtime::prism_rt_weak_make(model_c);
        let part_cell = prism_runtime::prism_rt_weak_make_word(part_c as u64) as *mut u8;
        prism_rt_object_release(own_cell);
        assert_ne!(count_word(model_c) & prism_object::WEAK_BIT, 0);
        prism_rt_object_release(model_c);
        assert_eq!(prism_runtime::prism_rt_weak_read_word(part_cell as u64), 0);
        prism_rt_object_release(part_cell);

        // Case 4: Part closure dies (overwritten) while owner stays alive; unlinks cleanly and
        // clears WEAK_BIT on owner.
        let (model_d, part_d) = make_model_with_part();
        let part_cell_d = prism_runtime::prism_rt_weak_make_word(part_d as u64) as *mut u8;
        *(model_d as *mut *mut u8) = std::ptr::null_mut();
        prism_runtime::prism_rt_part_closure_release_from_owner(part_d, model_d);
        assert_eq!(
            prism_runtime::prism_rt_weak_read_word(part_cell_d as u64),
            0
        );
        assert_eq!(count_word(model_d) & prism_object::WEAK_BIT, 0);
        assert_eq!(prism_runtime::part_weak_table_len(), 0);
        prism_rt_object_release(part_cell_d);
        prism_rt_object_release(model_d);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::weak_table_len(), 0);
    assert_eq!(prism_runtime::part_weak_table_len(), 0);
}
