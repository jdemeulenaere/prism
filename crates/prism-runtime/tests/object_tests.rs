//! The runtime's objects (`object-headers`): counting, destruction through the descriptor in an
//! object's header, static objects and the destruction queue, tested from Rust with
//! descriptors written by hand, as generated code and foreign libraries define them.
//!
//! The allocation check and the recorded events are process-wide, so every test takes
//! [`prism_runtime::test_lock`]; the binary is a process of its own.

use prism_runtime::{
    allocation_statistics, prism_rt_object_allocate, prism_rt_object_release,
    prism_rt_object_release_at, prism_rt_object_retain, ObjectHeader, TypeDescriptor,
    DESTROYING_COUNT_WORD, NEW_COUNT_WORD, ONE_REFERENCE, STATIC_COUNT_WORD,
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

    fn reference(&mut self) -> *mut u8 {
        &mut self.contents as *mut u64 as *mut u8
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
                for _ in 0..1_000_000 {
                    let node = prism_rt_object_allocate(&LINK, std::ptr::null());
                    *(node as *mut *mut u8) = head;
                    head = node;
                }
                assert_eq!(allocation_statistics().live_allocations, 1_000_000);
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
    assert_eq!((table.version, table.object_layout), (1, 1));
    assert_eq!(table.version, prism_runtime::RUNTIME_TABLE_VERSION);
    assert_eq!(table.object_layout, prism_runtime::OBJECT_LAYOUT_VERSION);
    assert!(table.is_compatible(1, 1));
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
    hash: std::ptr::null(),
    text: std::ptr::null(),
    methods: std::ptr::null(),
    name: "demo::Store".as_ptr(),
    name_length: "demo::Store".len(),
    fingerprint: *b"rust:demo::Store\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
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
