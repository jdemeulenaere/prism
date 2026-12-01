//! The runtime's array (D3 of `kotlin-collections`): the one object kind under every
//! collection, a fixed number of elements inline, of words or of 32-bit integers.
//!
//! An array is a reference to an object of one of the runtime's two array descriptors, whose
//! contents are an [`ArrayContents`] (the length and the kind) and the elements
//! ([`array_contents_size`] bytes in all). It never changes its length: the library's classes
//! make a longer one and release the old. A word array holds a reference for each element that
//! is one, released by its drop entry and visited by its trace entry; an integer array holds
//! nothing. The library sees them as the internal types `WordArray` and `IntArray`, whose
//! `size`, `get` and `set` the code generator lowers inline; making, copying and filling are
//! the entries here. Each entry checks its indices against the lengths before it changes
//! anything, and raises as its last action (D9 of `error-unwinding`), so no entry holds anything
//! across a raise; none calls generated code.

use crate::errors::{error_with_words, ErrorWord};
use crate::panic::{panic_without_location, PanicKind};
use prism_object::word::is_reference;
use prism_object::{
    array_contents_size, array_element_size, ArrayContents, Location, TypeDescriptor,
    VisitFunction, ARRAY_ELEMENTS_OFFSET, ARRAY_INT_KIND, ARRAY_MAXIMUM_LENGTH, ARRAY_WORD_KIND,
    NO_CYCLE_FLAG, STATIC_COUNT_WORD, VARIABLE_KIND_ARRAY, VARIABLE_SIZE_FLAG,
};

/// The fingerprint of a runtime descriptor named `name`: a constant, since there is one such
/// descriptor in every process and its type never changes.
const fn fingerprint(name: &[u8]) -> [u8; 32] {
    let mut fingerprint = [0u8; 32];
    let mut index = 0;
    while index < name.len() && index < 32 {
        fingerprint[index] = name[index];
        index += 1;
    }
    fingerprint
}

/// The descriptor of every word array: variable-size, its allocation computed from its length
/// and kind; its drop entry releases each word and its trace entry visits each reference.
#[allow(non_upper_case_globals)]
#[no_mangle]
pub static prism_rt_word_array_descriptor: TypeDescriptor = TypeDescriptor {
    flags: VARIABLE_SIZE_FLAG,
    drop: Some(drop_words),
    trace: Some(trace_words),
    variable_kind: VARIABLE_KIND_ARRAY,
    ..TypeDescriptor::new("WordArray", 0, 8, fingerprint(b"prism::WordArray"))
};

/// The descriptor of every integer array: variable-size, holding nothing to release or trace.
#[allow(non_upper_case_globals)]
#[no_mangle]
pub static prism_rt_int_array_descriptor: TypeDescriptor = TypeDescriptor {
    flags: VARIABLE_SIZE_FLAG | NO_CYCLE_FLAG,
    variable_kind: VARIABLE_KIND_ARRAY,
    ..TypeDescriptor::new("IntArray", 0, 8, fingerprint(b"prism::IntArray"))
};

/// The descriptor of arrays of `kind`.
fn descriptor_of(kind: u32) -> &'static TypeDescriptor {
    if kind == ARRAY_INT_KIND {
        &prism_rt_int_array_descriptor
    } else {
        &prism_rt_word_array_descriptor
    }
}

/// An empty array of the runtime: a header with the static count word and the two words, never
/// freed whatever its count (D3: an `ArrayList` made with no capacity allocates nothing).
#[repr(C, align(16))]
pub(crate) struct StaticArray {
    // In a cell, so that the static is writable memory: counting it writes its count word,
    // which the static bit keeps from ever reaching destruction.
    count: std::cell::UnsafeCell<u64>,
    descriptor: *const TypeDescriptor,
    contents: ArrayContents,
}

// SAFETY: a static array has no element and is never freed; its count word is only changed by
// counting on the program thread, where the static bit keeps it alive.
unsafe impl Sync for StaticArray {}

impl StaticArray {
    /// Its reference, with no count taken.
    fn reference(&'static self) -> *mut u8 {
        // SAFETY: the contents are 16 bytes after the start, past the header.
        unsafe { (self as *const StaticArray as *mut u8).add(prism_object::HEADER_SIZE) }
    }

    /// Its reference, which the caller owns: a count is taken, as for any owned reference.
    pub(crate) fn share(&'static self) -> *mut u8 {
        let reference = self.reference();
        // SAFETY: a static array is a live object.
        unsafe { crate::object::prism_rt_object_retain(reference) };
        reference
    }
}

/// The empty word array.
pub(crate) static EMPTY_WORDS: StaticArray = StaticArray {
    count: std::cell::UnsafeCell::new(STATIC_COUNT_WORD),
    descriptor: &prism_rt_word_array_descriptor,
    contents: ArrayContents {
        length: 0,
        kind: ARRAY_WORD_KIND,
    },
};

/// The empty integer array.
pub(crate) static EMPTY_INTS: StaticArray = StaticArray {
    count: std::cell::UnsafeCell::new(STATIC_COUNT_WORD),
    descriptor: &prism_rt_int_array_descriptor,
    contents: ArrayContents {
        length: 0,
        kind: ARRAY_INT_KIND,
    },
};

/// The two words of the array `array`.
///
/// # Safety
///
/// `array` must refer to a live array.
#[inline(always)]
unsafe fn contents(array: *const u8) -> ArrayContents {
    *(array as *const ArrayContents)
}

/// The elements of the word array `array`.
///
/// # Safety
///
/// `array` must refer to a live word array.
#[inline(always)]
unsafe fn words(array: *mut u8) -> *mut u64 {
    array.add(ARRAY_ELEMENTS_OFFSET) as *mut u64
}

/// The drop entry of word arrays: releases each word once.
///
/// # Safety
///
/// `array` must refer to a word array being destroyed.
unsafe extern "C" fn drop_words(array: *mut u8) {
    let length = contents(array).length as usize;
    let elements = words(array);
    // Numbers, characters and `null` own nothing: an array of them is freed without a pass of
    // releases.
    if !holds_reference(elements, length) {
        return;
    }
    for index in 0..length {
        // Cleared before the release, so that nothing reads a released word from the array.
        let word = std::mem::replace(&mut *elements.add(index), 0);
        crate::word::prism_rt_word_release(word);
    }
}

/// Whether any of the `length` words at `elements` is a reference: one pass the compiler
/// vectorizes, with no branch per word.
///
/// # Safety
///
/// `elements` must be valid for reads of `length` words.
#[inline]
unsafe fn holds_reference(elements: *const u64, length: usize) -> bool {
    let words = std::slice::from_raw_parts(elements, length);
    words
        .iter()
        .fold(0u64, |found, &word| found | u64::from(is_reference(word)))
        != 0
}

/// The trace entry of word arrays: visits each word that is a reference.
///
/// # Safety
///
/// `array` must refer to a live word array.
unsafe extern "C" fn trace_words(array: *const u8, visit: VisitFunction, context: *mut u8) {
    let length = contents(array).length as usize;
    let elements = array.add(ARRAY_ELEMENTS_OFFSET) as *const u64;
    for index in 0..length {
        let word = *elements.add(index);
        if is_reference(word) {
            visit(context, word as *mut u8);
        }
    }
}

/// The error of an index or a range outside an array of `length`: `IndexOutOfBoundsException`
/// with Kotlin's message for the index.
///
/// # Safety
///
/// `location` must be null or a location record valid for the run.
unsafe fn out_of_bounds(index: i64, length: i64, location: *const Location) -> ErrorWord {
    error_with_words(
        PanicKind::IndexOutOfBounds,
        [index as u64, length as u64],
        location,
    )
}

/// A new array of `kind` and `length` elements, counted once, every element zero: a word
/// array's words are `null`. A length of zero gives the runtime's static empty array of the
/// kind, which allocates nothing.
///
/// # Safety
///
/// `kind` must be [`ARRAY_WORD_KIND`] or [`ARRAY_INT_KIND`]; `length` must be at most
/// [`ARRAY_MAXIMUM_LENGTH`].
pub(crate) unsafe fn allocate(kind: u32, length: usize) -> *mut u8 {
    debug_assert!(length <= ARRAY_MAXIMUM_LENGTH);
    if length == 0 {
        return if kind == ARRAY_INT_KIND {
            EMPTY_INTS.share()
        } else {
            EMPTY_WORDS.share()
        };
    }
    let length = length as u32;
    let size = array_contents_size(kind, length);
    let array = crate::object::allocate_variable(descriptor_of(kind), size);
    (array as *mut ArrayContents).write(ArrayContents { length, kind });
    std::ptr::write_bytes(
        array.add(ARRAY_ELEMENTS_OFFSET),
        0,
        size - ARRAY_ELEMENTS_OFFSET,
    );
    array
}

/// Checks a kind given by generated code: anything else is an internal error of the compiler.
fn checked_kind(kind: i32) -> u32 {
    match kind as u32 {
        ARRAY_WORD_KIND => ARRAY_WORD_KIND,
        ARRAY_INT_KIND => ARRAY_INT_KIND,
        _ => panic_without_location(PanicKind::Unreachable, ""),
    }
}

/// `WordArray(length)` and `IntArray(length)`: a new array of `kind` with `length` zero
/// elements. A negative length raises `IllegalArgumentException`; a length the allocator cannot
/// give is `out of memory`.
///
/// # Safety
///
/// `location` must be null or a location record valid for the run.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_array_new(
    kind: i32,
    length: i32,
    location: *const Location,
) -> *mut u8 {
    let kind = checked_kind(kind);
    if length < 0 {
        crate::unwind::raise(negative_size(length, location));
    }
    allocate(kind, length as usize)
}

/// The error of a negative array size.
unsafe fn negative_size(length: i32, location: *const Location) -> ErrorWord {
    crate::errors::error(
        PanicKind::IllegalArgument,
        negative_size_text(length),
        location,
    )
}

/// The static text of a negative size: one text for all, since an error's text is static data.
fn negative_size_text(_length: i32) -> &'static str {
    "Array size is negative."
}

/// `array.copyOf(length)`: a new array of the kind of `array` holding its first
/// `min(length, array.size)` elements, then zeros (`null` words); each word copied is retained.
///
/// # Safety
///
/// `array` must refer to a live array; `location` as for [`prism_rt_array_new`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_array_copy_of(
    array: *mut u8,
    length: i32,
    location: *const Location,
) -> *mut u8 {
    if length < 0 {
        crate::unwind::raise(negative_size(length, location));
    }
    let source = contents(array);
    let copy = allocate(source.kind, length as usize);
    let count = (source.length as usize).min(length as usize);
    if source.kind == ARRAY_WORD_KIND {
        let (from, to) = (words(array), words(copy));
        std::ptr::copy_nonoverlapping(from, to, count);
        // Each reference copied is counted once more; an array of numbers takes one pass.
        if holds_reference(to, count) {
            for index in 0..count {
                crate::word::prism_rt_word_retain(*to.add(index));
            }
        }
    } else {
        std::ptr::copy_nonoverlapping(
            array.add(ARRAY_ELEMENTS_OFFSET),
            copy.add(ARRAY_ELEMENTS_OFFSET),
            count * array_element_size(ARRAY_INT_KIND),
        );
    }
    copy
}

/// `source.copyInto(destination, destinationOffset, startIndex, endIndex)`: copies the
/// elements `startIndex..<endIndex` of `source` to `destination` from `destinationOffset`, as
/// Kotlin's does, the two arrays possibly one, the ranges possibly overlapping. A range outside
/// either array raises `IndexOutOfBoundsException` before anything changes. For words, each
/// slot is written as `set` writes it: the new word retained and stored, then the old one
/// released, in the order that reads every source word before it is overwritten; so the
/// arrays hold valid words at every step, and a release that destroys an object finds them so.
///
/// # Safety
///
/// `source` and `destination` must refer to live arrays; `location` as for
/// [`prism_rt_array_new`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_array_copy_into(
    source: *mut u8,
    destination: *mut u8,
    destination_offset: i32,
    start: i32,
    end: i32,
    location: *const Location,
) {
    let (from, to) = (contents(source), contents(destination));
    if from.kind != to.kind {
        panic_without_location(PanicKind::Unreachable, "");
    }
    let (source_length, destination_length) = (from.length as i64, to.length as i64);
    let (offset, start, end) = (destination_offset as i64, start as i64, end as i64);
    if start < 0 || start > source_length {
        crate::unwind::raise(out_of_bounds(start, source_length, location));
    }
    if end < start || end > source_length {
        crate::unwind::raise(out_of_bounds(end, source_length, location));
    }
    let count = end - start;
    if offset < 0 || offset + count > destination_length {
        let index = if offset < 0 { offset } else { offset + count };
        crate::unwind::raise(out_of_bounds(index, destination_length, location));
    }
    let (start, offset, count) = (start as usize, offset as usize, count as usize);
    if from.kind == ARRAY_INT_KIND {
        std::ptr::copy(
            (source.add(ARRAY_ELEMENTS_OFFSET) as *const u32).add(start),
            (destination.add(ARRAY_ELEMENTS_OFFSET) as *mut u32).add(offset),
            count,
        );
        return;
    }
    let (from, to) = (words(source), words(destination));
    // Forwards when the destination starts before the source, backwards otherwise: either way
    // a source slot is read before the copy overwrites it, as `memmove` reads.
    let backwards = std::ptr::eq(source, destination) && offset > start;
    for step in 0..count {
        let index = if backwards { count - 1 - step } else { step };
        let word = *from.add(start + index);
        crate::word::prism_rt_word_retain(word);
        let old = std::mem::replace(&mut *to.add(offset + index), word);
        crate::word::prism_rt_word_release(old);
    }
}

/// `array.fill(value, fromIndex, toIndex)`: stores `value` in the elements
/// `fromIndex..<toIndex`, a word retained once per slot and each old word released after its
/// slot is written; for an integer array, the low 32 bits of `value`. A range outside the array
/// raises `IndexOutOfBoundsException` before anything changes. The caller keeps its own
/// reference to `value`.
///
/// # Safety
///
/// `array` must refer to a live array, and `value` be a word whose reference, if any, is live;
/// `location` as for [`prism_rt_array_new`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_array_fill(
    array: *mut u8,
    value: u64,
    from: i32,
    to: i32,
    location: *const Location,
) {
    let held = contents(array);
    let length = held.length as i64;
    let (from, to) = (from as i64, to as i64);
    if from < 0 || from > length {
        crate::unwind::raise(out_of_bounds(from, length, location));
    }
    if to < from || to > length {
        crate::unwind::raise(out_of_bounds(to, length, location));
    }
    let (from, to) = (from as usize, to as usize);
    if held.kind == ARRAY_INT_KIND {
        let elements = array.add(ARRAY_ELEMENTS_OFFSET) as *mut u32;
        for index in from..to {
            *elements.add(index) = value as u32;
        }
        return;
    }
    let elements = words(array);
    for index in from..to {
        crate::word::prism_rt_word_retain(value);
        let old = std::mem::replace(&mut *elements.add(index), value);
        crate::word::prism_rt_word_release(old);
    }
}

/// Makes `list`, an `ArrayList` made in Prism, hold exactly `elements`, in order, each word
/// retained, and releases the words it held: a structural change, so its modification count
/// moves (D14 of `kotlin-collections`, the measure policies' lists). Its array is replaced by a
/// longer one only when `elements` do not fit, so refilling a list with as many elements as
/// before allocates nothing.
///
/// # Safety
///
/// `list` must refer to a live `ArrayList`, laid out as [`ArrayListContents`] says, that no
/// code reads during the call, and every word of `elements` must be a live word.
pub unsafe fn array_list_refill(list: *mut u8, elements: &[u64]) {
    let fields = list as *mut crate::ArrayListContents;
    let storage = (*fields).storage;
    let old_length = (*fields).length as usize;
    for &word in elements {
        crate::word::prism_rt_word_retain(word);
    }
    (*fields).modifications = (*fields).modifications.wrapping_add(1);
    if (contents(storage).length as usize) < elements.len() {
        // A longer array: the old one, released, releases the words it held.
        let grown = allocate(ARRAY_WORD_KIND, elements.len());
        std::ptr::copy_nonoverlapping(elements.as_ptr(), words(grown), elements.len());
        (*fields).storage = grown;
        (*fields).length = elements.len() as i32;
        crate::object::prism_rt_object_release(storage);
        return;
    }
    // The list's length is set first, so that a release that destroys an object never finds
    // it holding a released word.
    (*fields).length = elements.len() as i32;
    let held = words(storage);
    for index in 0..old_length.max(elements.len()) {
        let new = elements.get(index).copied().unwrap_or(0);
        let previous = std::mem::replace(&mut *held.add(index), new);
        crate::word::prism_rt_word_release(previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::allocation::{allocation_statistics, start_tracking, test_lock};
    use crate::object::{prism_rt_object_release, prism_rt_object_retain};
    use crate::word::prism_rt_box_long;
    use prism_object::word::is_reference as word_is_reference;
    use prism_object::{reference_count, ObjectHeader};

    fn count_of(reference: *mut u8) -> u64 {
        // SAFETY: the tests read live objects only.
        unsafe { reference_count((*ObjectHeader::of(reference)).count) }
    }

    /// A boxed `Long`: an object a word array holds a reference to.
    fn boxed(value: i64) -> u64 {
        // SAFETY: a null site is allowed.
        let word = unsafe { prism_rt_box_long(value, std::ptr::null()) };
        assert!(word_is_reference(word));
        word
    }

    fn words_of(array: *mut u8) -> Vec<u64> {
        // SAFETY: a live word array.
        unsafe {
            let length = contents(array).length as usize;
            std::slice::from_raw_parts(words(array), length).to_vec()
        }
    }

    /// `code-generation`, "Static empty arrays": the empty arrays survive 100,000 releases more
    /// than retains, and an array of no element allocates nothing.
    #[test]
    fn static_empty_arrays_survive_every_release() {
        let _lock = test_lock();
        start_tracking(true);
        // SAFETY: the static arrays are always live.
        unsafe {
            for kind in [ARRAY_WORD_KIND, ARRAY_INT_KIND] {
                let array = prism_rt_array_new(kind as i32, 0, std::ptr::null());
                assert_eq!(contents(array), ArrayContents { length: 0, kind });
                for _ in 0..100_001 {
                    prism_rt_object_release(array);
                }
                assert_eq!(contents(array).length, 0);
                prism_rt_object_retain(array);
                let copy = prism_rt_array_copy_of(array, 0, std::ptr::null());
                assert_eq!(copy, array);
                prism_rt_object_release(copy);
            }
        }
        assert_eq!(allocation_statistics().allocations_made, 0);
        start_tracking(false);
    }

    /// A freed word array releases each word once; an integer array releases nothing.
    #[test]
    fn a_freed_word_array_releases_each_word_once() {
        let _lock = test_lock();
        start_tracking(true);
        // SAFETY: the words and arrays are owned by the test and released below.
        unsafe {
            let array = prism_rt_array_new(ARRAY_WORD_KIND as i32, 300, std::ptr::null());
            assert!(words_of(array).iter().all(|word| *word == 0));
            let shared = boxed(1 << 40);
            for index in 0..300 {
                let word = if index % 3 == 0 {
                    prism_object::word::narrow(prism_object::word::INT, index as u32)
                } else if index % 3 == 1 {
                    boxed(index)
                } else {
                    crate::word::prism_rt_word_retain(shared);
                    shared
                };
                *words(array).add(index as usize) = word;
            }
            assert_eq!(count_of(shared as *mut u8), 101);
            let mut traced = 0usize;
            unsafe extern "C" fn visit(context: *mut u8, _reference: *mut u8) {
                *(context as *mut usize) += 1;
            }
            trace_words(array, visit, &mut traced as *mut usize as *mut u8);
            assert_eq!(traced, 200);
            prism_rt_object_release(array);
            assert_eq!(count_of(shared as *mut u8), 1);
            crate::word::prism_rt_word_release(shared);
            let integers = prism_rt_array_new(ARRAY_INT_KIND as i32, 7, std::ptr::null());
            prism_rt_array_fill(integers, u64::MAX, 0, 7, std::ptr::null());
            prism_rt_object_release(integers);
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }

    /// Copies retain the words they copy, overlapping ranges move as `memmove` does, and a
    /// fill retains its word once per slot.
    #[test]
    fn copies_retain_and_overlapping_ranges_move() {
        let _lock = test_lock();
        start_tracking(true);
        // SAFETY: as above.
        unsafe {
            let array = prism_rt_array_new(ARRAY_WORD_KIND as i32, 6, std::ptr::null());
            let values: Vec<u64> = (0..5).map(|n| boxed(1000 + n)).collect();
            for (index, word) in values.iter().enumerate() {
                *words(array).add(index) = *word;
            }
            // ArrayList.add(1, x): shift right by one within the array.
            prism_rt_array_copy_into(array, array, 2, 1, 5, std::ptr::null());
            assert_eq!(
                words_of(array),
                [values[0], values[1], values[1], values[2], values[3], values[4]]
            );
            assert_eq!(count_of(values[1] as *mut u8), 2);
            // ArrayList.removeAt(1): shift left by one, then clear the last slot.
            prism_rt_array_copy_into(array, array, 1, 2, 6, std::ptr::null());
            prism_rt_array_fill(array, 0, 5, 6, std::ptr::null());
            assert_eq!(words_of(array)[..5], values[..]);
            assert!(values.iter().all(|word| count_of(*word as *mut u8) == 1));
            // A copy longer than the source, and one shorter.
            let longer = prism_rt_array_copy_of(array, 9, std::ptr::null());
            assert_eq!(words_of(longer)[..5], values[..]);
            assert!(words_of(longer)[5..].iter().all(|word| *word == 0));
            let shorter = prism_rt_array_copy_of(array, 2, std::ptr::null());
            assert_eq!(words_of(shorter), values[..2]);
            assert_eq!(count_of(values[0] as *mut u8), 3);
            prism_rt_array_fill(longer, values[4], 0, 9, std::ptr::null());
            assert_eq!(count_of(values[4] as *mut u8), 1 + 9);
            for array in [array, longer, shorter] {
                prism_rt_object_release(array);
            }
            // The arrays held the only references left: everything is freed.
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }

    /// Integer arrays copy their integers, overlapping, and never read one as a word.
    #[test]
    fn integer_arrays_copy_integers() {
        let _lock = test_lock();
        start_tracking(true);
        // SAFETY: as above.
        unsafe {
            let array = prism_rt_array_new(ARRAY_INT_KIND as i32, 5, std::ptr::null());
            let elements = array.add(ARRAY_ELEMENTS_OFFSET) as *mut u32;
            for index in 0..5 {
                *elements.add(index) = index as u32 + 1;
            }
            prism_rt_array_copy_into(array, array, 1, 0, 4, std::ptr::null());
            let read = |array: *mut u8, length: usize| {
                std::slice::from_raw_parts(array.add(ARRAY_ELEMENTS_OFFSET) as *const u32, length)
                    .to_vec()
            };
            assert_eq!(read(array, 5), [1, 1, 2, 3, 4]);
            let copy = prism_rt_array_copy_of(array, 3, std::ptr::null());
            assert_eq!(read(copy, 3), [1, 1, 2]);
            assert_eq!(contents(copy).kind, ARRAY_INT_KIND);
            prism_rt_object_release(array);
            prism_rt_object_release(copy);
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }

    /// Every range outside an array raises before anything changes, through a protected call,
    /// with Kotlin's message for the index.
    #[test]
    fn ranges_outside_an_array_raise() {
        let _lock = test_lock();
        start_tracking(true);
        unsafe extern "C" fn copy_past_the_end(array: u64) {
            let array = array as *mut u8;
            prism_rt_array_copy_into(array, array, 2, 0, 3, std::ptr::null());
        }
        unsafe extern "C" fn fill_backwards(array: u64) {
            prism_rt_array_fill(array as *mut u8, 0, 3, 2, std::ptr::null());
        }
        unsafe extern "C" fn negative(_array: u64) {
            prism_rt_array_new(ARRAY_WORD_KIND as i32, -1, std::ptr::null());
        }
        // SAFETY: the array is owned by the test; the errors are released.
        unsafe {
            let array = prism_rt_array_new(ARRAY_WORD_KIND as i32, 4, std::ptr::null());
            let word = boxed(7);
            *words(array) = word;
            for (function, report) in [
                (
                    copy_past_the_end as unsafe extern "C" fn(u64),
                    "IndexOutOfBoundsException: Index 5 out of bounds for length 4\n",
                ),
                (
                    fill_backwards,
                    "IndexOutOfBoundsException: Index 2 out of bounds for length 4\n",
                ),
                (
                    negative,
                    "IllegalArgumentException: Array size is negative.\n",
                ),
            ] {
                let (error, _) =
                    crate::unwind::protected_call1(function as *const () as usize, array as u64);
                assert!(error.is_error());
                assert_eq!(crate::errors::report_text(error), report);
                prism_rt_object_release(error.0 as *mut u8);
                assert_eq!(words_of(array)[0], word);
                assert_eq!(count_of(word as *mut u8), 1);
            }
            prism_rt_object_release(array);
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }
}
