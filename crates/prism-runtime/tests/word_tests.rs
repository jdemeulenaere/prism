//! Words in the runtime (`uniform-words`): boxes, counts, equality, hash and text of words
//! whose type nothing states, the type-id registry and the box counts, tested from Rust with
//! words and descriptors written by hand, as generated code and foreign libraries make them.
//!
//! The allocation check and the recorded events are process-wide, so every test that starts a
//! run takes [`prism_runtime::test_lock`]; the binary is a process of its own. The registry
//! is the process's too: each test uses fingerprints of its own.

use prism_runtime::word_layout::{
    is_reference, narrow, tag, BOOLEAN, CHAR, FIRST_ASSIGNED_ID, FLOAT, INT,
};
use prism_runtime::{
    allocation_statistics, box_counts, prism_rt_box_double, prism_rt_box_long,
    prism_rt_object_allocate, prism_rt_object_release, prism_rt_word_clone_at,
    prism_rt_word_equals, prism_rt_word_equals_at, prism_rt_word_hash, prism_rt_word_is,
    prism_rt_word_release, prism_rt_word_release_at, prism_rt_word_retain, prism_rt_word_to_string,
    reset_box_counts, type_registry, ObjectHeader, PrismString, TypeDescriptor, BOX_FLAG,
    DOUBLE_DESCRIPTOR, LONG_DESCRIPTOR, NEW_COUNT_WORD, NO_CYCLE_FLAG, ONE_REFERENCE,
};
use std::sync::Mutex;

/// Starts a run on this thread with the allocation check on or off, nothing counted.
fn start(checked: bool) {
    prism_runtime::start(Vec::new(), checked);
    reset_box_counts();
}

/// A fingerprint no other test and no compiled type has.
fn fingerprint(name: &str) -> [u8; 32] {
    let mut bytes = [0u8; 32];
    bytes[..name.len()].copy_from_slice(name.as_bytes());
    bytes
}

const TRUE: u64 = narrow(BOOLEAN, 1);
const FALSE: u64 = narrow(BOOLEAN, 0);
const LETTER_A: u64 = narrow(CHAR, 'a' as u32);

/// The count word of the object `word` refers to.
unsafe fn count_word(word: u64) -> u64 {
    (*ObjectHeader::of(word as *mut u8)).count
}

/// The descriptor in the header of the object `word` refers to.
unsafe fn descriptor_of(word: u64) -> &'static TypeDescriptor {
    &*(*ObjectHeader::of(word as *mut u8)).descriptor
}

unsafe fn equals(left: u64, right: u64) -> bool {
    let by_value = prism_rt_word_equals(left, right);
    // The glue entry answers as the entry point does, in both orders.
    assert_eq!(prism_rt_word_equals_at(&left, &right), by_value);
    assert_eq!(prism_rt_word_equals(right, left), by_value);
    by_value != 0
}

unsafe fn hash(word: u64) -> i32 {
    prism_rt_word_hash(&word)
}

/// `toString()` of `word`, its string freed.
unsafe fn text(word: u64) -> String {
    let mut result = std::mem::MaybeUninit::<PrismString>::uninit();
    prism_rt_word_to_string(result.as_mut_ptr(), &word);
    let mut result = result.assume_init();
    let text = result.as_str().to_string();
    prism_runtime::prism_rt_string_drop(&mut result);
    text
}

/// `code-generation`, "A box made by the runtime".
#[test]
fn a_box_made_by_the_runtime() {
    let _lock = prism_runtime::test_lock();
    start(true);
    // SAFETY: the box is live until its release, on this thread.
    unsafe {
        let word = prism_rt_box_double(1.5, std::ptr::null());
        assert!(is_reference(word));
        assert_eq!(word % 16, 0);
        assert_eq!(count_word(word), 65536);
        assert_eq!(count_word(word), NEW_COUNT_WORD);
        let descriptor = descriptor_of(word);
        assert!(std::ptr::eq(descriptor, &DOUBLE_DESCRIPTOR));
        assert_eq!(descriptor.name(), "Double");
        assert_eq!((descriptor.size, descriptor.alignment), (8, 8));
        assert_eq!(descriptor.flags, 3);
        assert_eq!(descriptor.flags, NO_CYCLE_FLAG | BOX_FLAG);
        assert!(descriptor.drop.is_none() && descriptor.trace.is_none());
        assert!(descriptor.equals.is_some() && descriptor.hash.is_some());
        assert!(descriptor.text.is_some());
        assert_eq!(descriptor.tag, 0);
        assert_eq!(*(word as *const f64), 1.5);
        let statistics = allocation_statistics();
        assert_eq!(
            (statistics.live_allocations, statistics.live_bytes),
            (1, 24)
        );
        prism_rt_word_release(word);
        let statistics = allocation_statistics();
        assert_eq!((statistics.live_allocations, statistics.live_bytes), (0, 0));

        // The integer box: the same shape, another descriptor, named after the 64-bit integer.
        let word = prism_rt_box_long(-7, std::ptr::null());
        let descriptor = descriptor_of(word);
        assert!(std::ptr::eq(descriptor, &LONG_DESCRIPTOR));
        assert_eq!(descriptor.name(), "Long");
        assert_eq!((descriptor.size, descriptor.flags), (8, 3));
        assert_eq!(*(word as *const i64), -7);
        assert_eq!(allocation_statistics().live_bytes, 24);
        prism_rt_word_release(word);
        assert_eq!(allocation_statistics().live_allocations, 0);
    }
    assert_eq!(prism_runtime::finish(), 0);
}

/// Counts over words (D10): nothing is loaded through `null` or an immediate, and a reference
/// is counted like a share.
#[test]
fn counting_words_tests_for_null_and_immediates() {
    let _lock = prism_runtime::test_lock();
    start(true);
    // SAFETY: the words that are references refer to live objects; the others are no
    // addresses, so a function that loaded through one would fault here.
    unsafe {
        for word in [
            0,
            TRUE,
            FALSE,
            LETTER_A,
            narrow(INT, u32::MAX),
            narrow(FLOAT, f32::NAN.to_bits()),
            narrow(FIRST_ASSIGNED_ID + 1000, 3),
            // A wide immediate, which nothing builds: it owns nothing either.
            0xFFFF_FFFF_FFFF_FFF7,
            0b11,
        ] {
            prism_rt_word_retain(word);
            prism_rt_word_release(word);
            prism_rt_word_release_at(&word as *const u64 as *mut u64);
            let mut copy = 0u64;
            prism_rt_word_clone_at(&mut copy, &word);
            assert_eq!(copy, word);
            assert_eq!(prism_rt_word_is(word, &DOUBLE_DESCRIPTOR), 0);
        }

        let word = prism_rt_box_double(2.5, std::ptr::null());
        prism_rt_word_retain(word);
        assert_eq!(count_word(word), 2 * ONE_REFERENCE);
        let mut copy = 0u64;
        prism_rt_word_clone_at(&mut copy, &word);
        assert_eq!(copy, word);
        assert_eq!(count_word(word), 3 * ONE_REFERENCE);
        prism_rt_word_release(word);
        prism_rt_word_release_at(&mut copy);
        assert_eq!(count_word(word), ONE_REFERENCE);
        assert_eq!(allocation_statistics().live_allocations, 1);
        prism_rt_word_release(word);
        assert_eq!(allocation_statistics().live_allocations, 0);
    }
    assert_eq!(prism_runtime::finish(), 0);
}

/// What the recording entries saw: the addresses they were given.
static EQUALS_CALLS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static HASH_CALLS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static TEXT_CALLS: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

unsafe extern "C" fn recording_equals(left: *const u8, right: *const u8) -> u8 {
    EQUALS_CALLS
        .lock()
        .unwrap()
        .push((left as usize, right as usize));
    1
}

unsafe extern "C" fn recording_hash(value: *const u8) -> i32 {
    HASH_CALLS.lock().unwrap().push(value as usize);
    // More than 32 bits would be returned by compiled code that returns a 64-bit integer:
    // only the low half is the hash.
    -559038737
}

/// Writes `entry text`, and records the address and the four bytes it was given.
unsafe extern "C" fn recording_text(result: *mut u8, value: *const u8) {
    TEXT_CALLS
        .lock()
        .unwrap()
        .push((value as usize, *(value as *const u32)));
    (result as *mut PrismString).write(PrismString::owned("entry text"));
}

/// `code-generation`, "Entries of a descriptor defined in Rust".
#[test]
fn entries_of_a_descriptor_defined_in_rust() {
    static RECORD: TypeDescriptor = TypeDescriptor {
        equals: Some(recording_equals),
        hash: Some(recording_hash),
        text: Some(recording_text),
        ..TypeDescriptor::new("demo::Point", 8, 8, [41; 32])
    };
    let _lock = prism_runtime::test_lock();
    start(true);
    EQUALS_CALLS.lock().unwrap().clear();
    HASH_CALLS.lock().unwrap().clear();
    TEXT_CALLS.lock().unwrap().clear();
    // SAFETY: the two objects are live until their releases, on this thread.
    unsafe {
        let first = prism_rt_object_allocate(&RECORD, std::ptr::null());
        let second = prism_rt_object_allocate(&RECORD, std::ptr::null());
        (first as *mut u64).write(3);
        (second as *mut u64).write(4);
        let (first, second) = (first as u64, second as u64);
        assert_eq!(prism_rt_word_equals(first, second), 1);
        assert_eq!(
            *EQUALS_CALLS.lock().unwrap(),
            vec![(first as usize, second as usize)]
        );
        // The hash is the low 32 bits of what the entry returned, sign-extended.
        assert_eq!(hash(first), -559038737);
        assert_eq!(*HASH_CALLS.lock().unwrap(), vec![first as usize]);
        assert_eq!(text(first), "entry text");
        assert_eq!(*TEXT_CALLS.lock().unwrap(), vec![(first as usize, 3)]);
        // An object and itself are equal without the entry.
        assert_eq!(prism_rt_word_equals(first, first), 1);
        assert_eq!(EQUALS_CALLS.lock().unwrap().len(), 1);
        prism_rt_object_release(first as *mut u8);
        prism_rt_object_release(second as *mut u8);
    }
    assert_eq!(prism_runtime::finish(), 0);
}

/// `code-generation`, "An object without entries".
#[test]
fn an_object_without_entries() {
    static HANDLE: TypeDescriptor = TypeDescriptor::new("demo::Handle", 8, 8, [42; 32]);
    let _lock = prism_runtime::test_lock();
    start(true);
    // SAFETY: the two objects are live until their releases, on this thread.
    unsafe {
        let first = prism_rt_object_allocate(&HANDLE, std::ptr::null()) as u64;
        let second = prism_rt_object_allocate(&HANDLE, std::ptr::null()) as u64;
        assert!(equals(first, first) && equals(second, second));
        assert!(!equals(first, second));
        // The identity hash: the same on two calls, and another for the other object.
        assert_eq!(hash(first), hash(first));
        assert_ne!(hash(first), hash(second));
        assert_eq!(
            text(first),
            format!("demo::Handle@{:x}", hash(first) as i32 as u32)
        );
        assert_eq!(
            text(second),
            format!("demo::Handle@{:x}", hash(second) as i32 as u32)
        );
        prism_rt_object_release(first as *mut u8);
        prism_rt_object_release(second as *mut u8);
    }
    assert_eq!(prism_runtime::finish(), 0);
}

/// An object whose descriptor has an equality entry and no hash entry (a share, D12): its
/// hash depends on its type alone, so that two equal values have equal hashes.
#[test]
fn a_hash_without_an_entry_follows_the_types_equality() {
    static COMPARED: TypeDescriptor = TypeDescriptor {
        equals: Some(recording_equals),
        ..TypeDescriptor::new("demo::Compared", 8, 8, [43; 32])
    };
    static OTHER: TypeDescriptor = TypeDescriptor {
        equals: Some(recording_equals),
        ..TypeDescriptor::new("demo::Other", 8, 8, [44; 32])
    };
    let _lock = prism_runtime::test_lock();
    start(true);
    // SAFETY: the objects are live until their releases, on this thread.
    unsafe {
        let first = prism_rt_object_allocate(&COMPARED, std::ptr::null()) as u64;
        let second = prism_rt_object_allocate(&COMPARED, std::ptr::null()) as u64;
        let other = prism_rt_object_allocate(&OTHER, std::ptr::null()) as u64;
        assert_eq!(hash(first), hash(second));
        assert_ne!(hash(first), hash(other));
        assert_eq!(text(first), text(second));
        assert!(text(first).starts_with("demo::Compared@"));
        for word in [first, second, other] {
            prism_rt_object_release(word as *mut u8);
        }
    }
    assert_eq!(prism_runtime::finish(), 0);
}

/// `code-generation`, "An immediate of a registered id".
#[test]
fn an_immediate_of_a_registered_id() {
    static DP: TypeDescriptor = TypeDescriptor {
        flags: NO_CYCLE_FLAG,
        equals: Some(recording_equals),
        hash: Some(recording_hash),
        text: Some(recording_text),
        ..TypeDescriptor::new("demo::Dp", 4, 4, [45; 32])
    };
    let _lock = prism_runtime::test_lock();
    start(true);
    EQUALS_CALLS.lock().unwrap().clear();
    HASH_CALLS.lock().unwrap().clear();
    TEXT_CALLS.lock().unwrap().clear();
    let id = type_registry::type_id(&fingerprint("word-tests:registered-immediate"));
    assert!(id >= 16);
    let word = narrow(id, 3);
    // SAFETY: the word is an immediate; its entries are given the address of its payload.
    unsafe {
        // Before the descriptor is published the runtime still answers, from the word alone.
        assert_eq!(hash(word), 3);
        assert_eq!(text(word), "?@3");
        assert!(!equals(word, narrow(id, 4)));
        assert!(TEXT_CALLS.lock().unwrap().is_empty());

        type_registry::publish(id, &DP);
        assert_eq!(text(word), "entry text");
        let calls = TEXT_CALLS.lock().unwrap().clone();
        assert_eq!(calls.len(), 1);
        // The entry was called with the address of four bytes holding 3.
        assert_eq!(calls[0].1, 3);
        assert_eq!(hash(word), -559038737);
        assert_eq!(HASH_CALLS.lock().unwrap().len(), 1);
        // Identical immediates are equal without the entry; two payloads of one type are
        // what the type's equality says.
        assert_eq!(prism_rt_word_equals(word, word), 1);
        assert!(EQUALS_CALLS.lock().unwrap().is_empty());
        assert_eq!(prism_rt_word_equals(word, narrow(id, 4)), 1);
        assert_eq!(EQUALS_CALLS.lock().unwrap().len(), 1);
        // An immediate of another type differs, whatever the entry would say.
        assert_eq!(prism_rt_word_equals(word, narrow(CHAR, 3)), 0);
        assert_eq!(EQUALS_CALLS.lock().unwrap().len(), 1);
        type_registry::retract(id, &DP);
        assert_eq!(text(word), "?@3");
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// `code-generation`, "The runtime's own ids".
#[test]
fn the_runtimes_own_ids() {
    // SAFETY: the runtime's own descriptors are statics.
    let (boolean, character) = unsafe {
        (
            &*type_registry::descriptor(1).expect("the descriptor of id 1"),
            &*type_registry::descriptor(4).expect("the descriptor of id 4"),
        )
    };
    assert_eq!(
        (boolean.name(), boolean.size, boolean.tag),
        ("Boolean", 1, 5)
    );
    assert_eq!(
        (character.name(), character.size, character.tag),
        ("Char", 4, 17)
    );
    assert_eq!((boolean.tag, character.tag), (tag(BOOLEAN), tag(CHAR)));
    assert_eq!(boolean.flags & NO_CYCLE_FLAG, 1);
    assert_eq!(character.flags & NO_CYCLE_FLAG, 1);
    assert_eq!(boolean.flags & BOX_FLAG, 0);
    // Their entries answer as the entry points do for the immediates.
    let (yes, letter) = (1u8, 'a' as u32);
    // SAFETY: each entry is given the address of a value of its type.
    unsafe {
        assert_eq!(boolean.hash.unwrap()(&yes), 1231);
        assert_eq!(character.hash.unwrap()((&letter as *const u32).cast()), 97);
    }
    // `Byte`, `Short`, the 32-bit `Int` and `Float` have theirs (item 2 of `uniform-words`'
    // landing orders, done by `numeric-tower`).
    for (id, name, size) in [
        (2, "Byte", 1),
        (3, "Short", 2),
        (5, "Int", 4),
        (6, "Float", 4),
    ] {
        // SAFETY: the runtime publishes its own descriptors, which are statics.
        let descriptor = unsafe { &*type_registry::descriptor(id).expect("a numeric kind") };
        assert_eq!(
            (descriptor.name(), descriptor.size, descriptor.tag),
            (name, size, tag(id)),
            "id {}",
            id
        );
        assert_eq!(descriptor.flags & NO_CYCLE_FLAG, 1);
    }
    // The ids the runtime has not given a kind to, and 0, have none.
    for id in [0, 7, 15] {
        assert!(type_registry::descriptor(id).is_none(), "id {}", id);
    }
    // Publishing over one of the runtime's ids does nothing.
    static IMPOSTOR: TypeDescriptor = TypeDescriptor::new("demo::Impostor", 1, 1, [46; 32]);
    type_registry::publish(1, &IMPOSTOR);
    type_registry::retract(4, character);
    assert!(std::ptr::eq(
        type_registry::descriptor(1).unwrap(),
        boolean as *const TypeDescriptor
    ));
    assert!(type_registry::descriptor(4).is_some());
}

/// `prism_rt_word_equals`, `_hash` and `_to_string` over every kind of word (D11).
#[test]
fn equality_hash_and_text_of_every_kind_of_word() {
    static POINT: TypeDescriptor = TypeDescriptor {
        equals: Some(long_contents_equal),
        ..TypeDescriptor::new("demo::Point", 8, 8, [47; 32])
    };
    // The record of the same type in another unit: another address, the same fingerprint.
    static POINT_ELSEWHERE: TypeDescriptor = TypeDescriptor {
        equals: Some(long_contents_equal),
        ..TypeDescriptor::new("demo::Point", 8, 8, [47; 32])
    };
    static SIZE: TypeDescriptor = TypeDescriptor {
        equals: Some(long_contents_equal),
        ..TypeDescriptor::new("demo::Size", 8, 8, [48; 32])
    };
    unsafe extern "C" fn long_contents_equal(left: *const u8, right: *const u8) -> u8 {
        u8::from(*(left as *const u64) == *(right as *const u64))
    }
    unsafe fn object(descriptor: &'static TypeDescriptor, contents: u64) -> u64 {
        let reference = prism_rt_object_allocate(descriptor, std::ptr::null());
        (reference as *mut u64).write(contents);
        reference as u64
    }
    let _lock = prism_runtime::test_lock();
    start(true);
    // SAFETY: every reference is to a live object until the releases at the end.
    unsafe {
        let null = std::ptr::null();
        let half = prism_rt_box_double(1.5, null);
        let other_half = prism_rt_box_double(1.5, null);
        let nan = prism_rt_box_double(f64::NAN, null);
        let other_nan = prism_rt_box_double(-f64::NAN, null);
        let zero = prism_rt_box_double(0.0, null);
        let minus_zero = prism_rt_box_double(-0.0, null);
        let seven = prism_rt_box_long(7, null);
        let other_seven = prism_rt_box_long(7, null);
        let seven_as_double = prism_rt_box_double(7.0, null);
        let point = object(&POINT, 7);
        let same_point = object(&POINT_ELSEWHERE, 7);
        let other_point = object(&POINT, 8);
        let size = object(&SIZE, 7);
        let words = [
            ("null", 0),
            ("true", TRUE),
            ("false", FALSE),
            ("a", LETTER_A),
            ("1.5", half),
            ("1.5", other_half),
            ("NaN", nan),
            ("NaN", other_nan),
            ("0.0", zero),
            ("-0.0", minus_zero),
            ("7", seven),
            ("7", other_seven),
            ("7.0", seven_as_double),
            ("point", point),
            ("point", same_point),
            ("other point", other_point),
            ("size", size),
        ];
        // The pairs that are equal without being identical; every other pair of different
        // words differs.
        let equal_pairs = [
            (half, other_half),
            (nan, other_nan),
            (seven, other_seven),
            (point, same_point),
        ];
        for (left_name, left) in words {
            for (right_name, right) in words {
                let expected = left == right
                    || equal_pairs.contains(&(left, right))
                    || equal_pairs.contains(&(right, left));
                assert_eq!(
                    equals(left, right),
                    expected,
                    "{} == {}",
                    left_name,
                    right_name
                );
                // Equal words have equal hashes.
                if expected {
                    assert_eq!(hash(left), hash(right), "{} and {}", left_name, right_name);
                }
            }
        }
        // A boxed 7 and a boxed 7.0 differ, and so do the two zeros, as Kotlin's `equals` has
        // them; a box never equals an object of another descriptor with the same bytes.
        assert!(!equals(seven, seven_as_double));
        assert!(!equals(zero, minus_zero));
        assert!(!equals(seven, point));
        assert!(!equals(point, size));

        // Kotlin's hash codes.
        assert_eq!(hash(0), 0);
        assert_eq!(hash(TRUE), 1231);
        assert_eq!(hash(FALSE), 1237);
        assert_eq!(hash(LETTER_A), 97);
        assert_eq!(hash(half), 1073217536);
        assert_eq!(hash(seven), 7);
        assert_eq!(hash(nan), 2146959360);
        assert_ne!(hash(zero), hash(minus_zero));
        // An immediate of a kind the runtime has no descriptor of yet hashes to its payload.
        assert_eq!(hash(narrow(INT, -3i32 as u32)), -3);

        // The text `print` writes.
        assert_eq!(text(0), "null");
        assert_eq!(text(TRUE), "true");
        assert_eq!(text(FALSE), "false");
        assert_eq!(text(LETTER_A), "a");
        assert_eq!(text(narrow(CHAR, 0x1F600)), "\u{1F600}");
        assert_eq!(text(half), "1.5");
        assert_eq!(text(nan), "NaN");
        assert_eq!(text(minus_zero), "-0.0");
        assert_eq!(text(seven), "7");
        assert_eq!(text(seven_as_double), "7.0");
        assert_eq!(
            text(point),
            format!("demo::Point@{:x}", hash(point) as i32 as u32)
        );

        // The out-of-line type test: a reference whose descriptor matches.
        assert_eq!(prism_rt_word_is(point, &POINT), 1);
        assert_eq!(prism_rt_word_is(same_point, &POINT), 1);
        assert_eq!(prism_rt_word_is(point, &POINT_ELSEWHERE), 1);
        assert_eq!(prism_rt_word_is(size, &POINT), 0);
        assert_eq!(prism_rt_word_is(seven, &POINT), 0);
        assert_eq!(prism_rt_word_is(point, &LONG_DESCRIPTOR), 0);
        assert_eq!(prism_rt_word_is(seven, &LONG_DESCRIPTOR), 1);
        assert_eq!(prism_rt_word_is(seven, &DOUBLE_DESCRIPTOR), 0);

        for (_, word) in words {
            prism_rt_word_release(word);
        }
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// The registry (D14): one id per fingerprint whoever asks first, and a retracted row reads as
/// none.
#[test]
fn eight_threads_get_one_id_per_fingerprint() {
    const FINGERPRINTS: usize = 64;
    let threads: Vec<_> = (0..8)
        .map(|thread| {
            std::thread::spawn(move || {
                // Each thread asks for every fingerprint, starting somewhere else.
                (0..FINGERPRINTS)
                    .map(|step| {
                        let index = (step + thread * 11) % FINGERPRINTS;
                        let name = format!("word-tests:threads:{}", index);
                        (index, type_registry::type_id(&fingerprint(&name)))
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let mut ids = [0u32; FINGERPRINTS];
    for thread in threads {
        for (index, id) in thread.join().unwrap() {
            assert!(id >= FIRST_ASSIGNED_ID);
            assert!(ids[index] == 0 || ids[index] == id, "fingerprint {}", index);
            ids[index] = id;
        }
    }
    let mut unique = ids.to_vec();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), FINGERPRINTS);

    static RECORD: TypeDescriptor = TypeDescriptor::new("demo::Row", 4, 4, [49; 32]);
    let id = ids[0];
    assert!(type_registry::descriptor(id).is_none());
    type_registry::publish(id, &RECORD);
    assert!(std::ptr::eq(
        type_registry::descriptor(id).unwrap(),
        &RECORD as *const TypeDescriptor
    ));
    type_registry::retract(id, &RECORD);
    assert!(type_registry::descriptor(id).is_none());
    // The id is the fingerprint's for good.
    assert_eq!(
        type_registry::type_id(&fingerprint("word-tests:threads:0")),
        id
    );
}

/// `execution`, "Boxes Are Counted by Type" (D16), from the runtime's side.
#[test]
fn boxes_are_counted_while_allocations_are_instrumented() {
    let _lock = prism_runtime::test_lock();
    // With the check off nothing is counted.
    start(false);
    // SAFETY: each box is released once, on this thread.
    unsafe {
        for _ in 0..3 {
            prism_rt_word_release(prism_rt_box_double(1.5, std::ptr::null()));
        }
    }
    assert_eq!(box_counts(), Vec::new());
    assert_eq!(prism_runtime::finish(), 0);

    start(true);
    // SAFETY: as above.
    unsafe {
        for _ in 0..3 {
            prism_rt_word_release(prism_rt_box_double(1.5, std::ptr::null()));
        }
        assert_eq!(box_counts(), vec![("Double".to_string(), 3)]);
        prism_rt_word_release(prism_rt_box_long(1, std::ptr::null()));
        assert_eq!(
            box_counts(),
            vec![("Double".to_string(), 3), ("Long".to_string(), 1)]
        );
        // An immediate is no box.
        prism_rt_word_release(TRUE);
        reset_box_counts();
        assert_eq!(box_counts(), Vec::new());

        // Counting allocates nothing beyond the boxes.
        let before = allocation_statistics().allocations_made;
        let boxes: Vec<u64> = (0..100)
            .map(|index| prism_rt_box_double(index as f64, std::ptr::null()))
            .collect();
        assert_eq!(allocation_statistics().allocations_made - before, 100);
        assert_eq!(box_counts(), vec![("Double".to_string(), 100)]);
        for word in boxes {
            prism_rt_word_release(word);
        }
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
    reset_box_counts();
}

/// Boxes of more descriptors than a thread's table has rows go to one row.
#[test]
fn boxes_of_many_descriptors_share_a_row() {
    let _lock = prism_runtime::test_lock();
    start(true);
    // Seventy box descriptors, as value classes over 64-bit values will define them.
    let descriptors: Vec<&'static TypeDescriptor> = (0..70u8)
        .map(|index| {
            let name: &'static str = Box::leak(format!("demo::Wide{:02}", index).into_boxed_str());
            &*Box::leak(Box::new(TypeDescriptor {
                flags: NO_CYCLE_FLAG | BOX_FLAG,
                ..TypeDescriptor::new(name, 8, 8, [100 + index; 32])
            }))
        })
        .collect();
    // SAFETY: each object is released once, on this thread.
    unsafe {
        for descriptor in &descriptors {
            prism_rt_object_release(prism_rt_object_allocate(*descriptor, std::ptr::null()));
        }
    }
    let counts = box_counts();
    assert_eq!(counts.len(), 65);
    assert_eq!(counts.iter().map(|(_, count)| count).sum::<u64>(), 70);
    assert!(counts.contains(&(prism_runtime::OTHER_BOXES.to_string(), 6)));
    assert!(counts.contains(&("demo::Wide00".to_string(), 1)));
    reset_box_counts();
    assert_eq!(prism_runtime::finish(), 0);
}

/// The runtime's half of the cost of a box (D18): a `Double` boxed and its box released,
/// 10 million times, on a release build. Run with
/// `cargo test --release -p prism-runtime --test word_tests -- --ignored --nocapture`.
#[test]
#[ignore]
fn box_and_release_cost() {
    const PAIRS: u32 = 10_000_000;
    let _lock = prism_runtime::test_lock();
    start(false);
    let mut best = f64::INFINITY;
    for _ in 0..9 {
        let started = std::time::Instant::now();
        let mut sum = 0u64;
        for index in 0..PAIRS {
            // SAFETY: the box is released once, on this thread.
            unsafe {
                let word = std::hint::black_box(prism_rt_box_double(
                    std::hint::black_box(f64::from(index)),
                    std::ptr::null(),
                ));
                sum = sum.wrapping_add(word);
                prism_rt_word_release(word);
            }
        }
        std::hint::black_box(sum);
        let nanoseconds = started.elapsed().as_nanos() as f64 / f64::from(PAIRS);
        best = best.min(nanoseconds);
    }
    println!(
        "a Double boxed and released through the runtime: {:.2} ns (best of 9 runs of {} pairs)",
        best, PAIRS
    );
    assert_eq!(prism_runtime::finish(), 0);
}
