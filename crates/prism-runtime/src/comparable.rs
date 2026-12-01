//! `compareTo` of the scalars and strings reached through `Comparable` (D17 of
//! `kotlin-collections`): one function per kind, taking the receiver's word and the other
//! word, which fills the one slot of the kind's `Comparable` table.
//!
//! Each gives what Kotlin 2.1 on the JVM gives through `Comparable`, which is the boxed type's
//! `compareTo`: `Int`, `Long` and `Boolean` answer -1, 0 or 1; `Byte`, `Short` and `Char` the
//! difference of their values (`Byte.compare` is `x - y`); `Float` and `Double` -1, 0 or 1 in
//! their total order (`-0.0 < 0.0`, every NaN equal and above every number); `String` the
//! difference of the first UTF-16 units that differ, or of the lengths. An `other` word of
//! another type raises the class-cast error a cast to the receiver's type raises, as the JVM's
//! bridge method does; the function raises as its last action and holds nothing then. None
//! calls generated code.

use crate::errors::class_cast_error;
use crate::string::{string_descriptor, StringView};
use crate::word::{double_descriptor, long_descriptor};
use prism_object::word::{id_of, is_narrow, is_reference, payload, tag_of};
use prism_object::word::{BOOLEAN, BYTE, CHAR, FLOAT, INT, SHORT};
use prism_object::{ObjectHeader, SingleSlotInterfaceTable, StaticCodeSlot, TypeDescriptor};

/// Defines the one-slot `Comparable` interface table for a runtime descriptor, pointing through
/// a static slot (D-019) to its `compare_*` entry.
macro_rules! comparable_table {
    ($slot:ident, $table:ident, $entry:ident) => {
        static $slot: StaticCodeSlot = StaticCodeSlot($entry as *const u8);
        pub(crate) static $table: SingleSlotInterfaceTable = SingleSlotInterfaceTable([&$slot]);
    };
}

comparable_table!(BOOLEAN_SLOT, BOOLEAN_COMPARABLE_TABLE, compare_boolean);
comparable_table!(BYTE_SLOT, BYTE_COMPARABLE_TABLE, compare_byte);
comparable_table!(SHORT_SLOT, SHORT_COMPARABLE_TABLE, compare_short);
comparable_table!(CHAR_SLOT, CHAR_COMPARABLE_TABLE, compare_char);
comparable_table!(INT_SLOT, INT_COMPARABLE_TABLE, compare_int);
comparable_table!(FLOAT_SLOT, FLOAT_COMPARABLE_TABLE, compare_float);
comparable_table!(LONG_SLOT, LONG_COMPARABLE_TABLE, compare_long);
comparable_table!(DOUBLE_SLOT, DOUBLE_COMPARABLE_TABLE, compare_double);
comparable_table!(STRING_SLOT, STRING_COMPARABLE_TABLE, compare_string);

/// The payload of `word` when it is a narrow immediate of `id`.
fn immediate(word: u64, id: u32) -> Option<u32> {
    (is_narrow(word) && id_of(tag_of(word)) == id).then(|| payload(word))
}

/// The contents of the object `word` refers to when it is one of `descriptor`.
///
/// # Safety
///
/// `word`, if it is a reference, must refer to a live object.
unsafe fn object_of(word: u64, descriptor: &'static TypeDescriptor) -> Option<*const u8> {
    if !is_reference(word) {
        return None;
    }
    let held = (*ObjectHeader::of(word as *mut u8)).descriptor;
    std::ptr::eq(held, descriptor).then_some(word as *const u8)
}

/// Raises the error of `word` cast to the type `name`, of `descriptor` when it has one.
///
/// # Safety
///
/// `word`, if it is a reference, must refer to a live object.
unsafe fn not_comparable(word: u64, descriptor: *const TypeDescriptor, name: &'static str) -> ! {
    let error = class_cast_error(
        word,
        descriptor,
        name.as_ptr(),
        name.len(),
        std::ptr::null(),
    );
    crate::unwind::raise(error)
}

/// The sign of `ordering` as Kotlin's `Integer.compare` gives it.
fn sign(ordering: std::cmp::Ordering) -> i32 {
    ordering as i32
}

/// Reads both words as immediates of `id`, or raises.
///
/// # Safety
///
/// As for the entries.
unsafe fn immediates(receiver: u64, other: u64, id: u32, name: &'static str) -> (u32, u32) {
    let descriptor =
        crate::word::built_in_descriptor(id).map_or(std::ptr::null(), |d| d as *const _);
    let Some(left) = immediate(receiver, id) else {
        not_comparable(receiver, descriptor, name)
    };
    let Some(right) = immediate(other, id) else {
        not_comparable(other, descriptor, name)
    };
    (left, right)
}

/// `Int.compareTo` through `Comparable`.
///
/// # Safety
///
/// `receiver` and `other` must be words whose references, if any, are live.
pub unsafe extern "C" fn compare_int(receiver: u64, other: u64) -> i32 {
    let (left, right) = immediates(receiver, other, INT, "Int");
    sign((left as i32).cmp(&(right as i32)))
}

/// `Short.compareTo` through `Comparable`: the difference.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_short(receiver: u64, other: u64) -> i32 {
    let (left, right) = immediates(receiver, other, SHORT, "Short");
    (left as i32 as i16 as i32) - (right as i32 as i16 as i32)
}

/// `Byte.compareTo` through `Comparable`: the difference.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_byte(receiver: u64, other: u64) -> i32 {
    let (left, right) = immediates(receiver, other, BYTE, "Byte");
    (left as i32 as i8 as i32) - (right as i32 as i8 as i32)
}

/// `Char.compareTo` through `Comparable`: the difference of the two UTF-16 units.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_char(receiver: u64, other: u64) -> i32 {
    let (left, right) = immediates(receiver, other, CHAR, "Char");
    (left as u16 as i32) - (right as u16 as i32)
}

/// `Boolean.compareTo` through `Comparable`: `false < true`.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_boolean(receiver: u64, other: u64) -> i32 {
    let (left, right) = immediates(receiver, other, BOOLEAN, "Boolean");
    sign((left != 0).cmp(&(right != 0)))
}

/// Kotlin's total order of `Double` (`java.lang.Double.compare`): `-0.0 < 0.0`, every NaN
/// equal to every other and above every number.
fn total_order(left: f64, right: f64) -> i32 {
    match (left.is_nan(), right.is_nan()) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => -1,
        (false, false) => sign(left.total_cmp(&right)),
    }
}

/// `Float.compareTo` through `Comparable`: the total order.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_float(receiver: u64, other: u64) -> i32 {
    let (left, right) = immediates(receiver, other, FLOAT, "Float");
    total_order(
        f64::from(f32::from_bits(left)),
        f64::from(f32::from_bits(right)),
    )
}

/// `Long.compareTo` through `Comparable`: two boxes.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_long(receiver: u64, other: u64) -> i32 {
    let descriptor = long_descriptor();
    let Some(left) = object_of(receiver, descriptor) else {
        not_comparable(receiver, descriptor, "Long")
    };
    let Some(right) = object_of(other, descriptor) else {
        not_comparable(other, descriptor, "Long")
    };
    sign((*(left as *const i64)).cmp(&*(right as *const i64)))
}

/// `Double.compareTo` through `Comparable`: two boxes, in the total order.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_double(receiver: u64, other: u64) -> i32 {
    let descriptor = double_descriptor();
    let Some(left) = object_of(receiver, descriptor) else {
        not_comparable(receiver, descriptor, "Double")
    };
    let Some(right) = object_of(other, descriptor) else {
        not_comparable(other, descriptor, "Double")
    };
    total_order(*(left as *const f64), *(right as *const f64))
}

/// `String.compareTo` through `Comparable`: by UTF-16 units, as the typed one.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_string(receiver: u64, other: u64) -> i32 {
    let descriptor = string_descriptor();
    let Some(left) = object_of(receiver, descriptor) else {
        not_comparable(receiver, descriptor, "String")
    };
    let Some(right) = object_of(other, descriptor) else {
        not_comparable(other, descriptor, "String")
    };
    crate::string::compare::compare(StringView::of(left), StringView::of(right))
}

/// `Float.compareTo` called directly: Kotlin's total order (`-0.0f < 0.0f`, `NaN == NaN > +Inf`).
#[no_mangle]
pub extern "C" fn prism_rt_float_compare(left: f32, right: f32) -> i32 {
    total_order(f64::from(left), f64::from(right))
}

/// `Double.compareTo` called directly: Kotlin's total order (`-0.0 < 0.0`, `NaN == NaN > +Inf`).
#[no_mangle]
pub extern "C" fn prism_rt_double_compare(left: f64, right: f64) -> i32 {
    total_order(left, right)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::allocation::{allocation_statistics, start_tracking, test_lock};
    use crate::string::SharedString;
    use crate::word::{prism_rt_box_double, prism_rt_box_long, prism_rt_word_release};
    use prism_object::word::narrow;

    fn int(value: i32) -> u64 {
        narrow(INT, value as u32)
    }

    /// Calls `compare` on the two words through a protected call, giving its result or the
    /// report of its error.
    fn call(compare: unsafe extern "C" fn(u64, u64) -> i32, left: u64, right: u64) -> String {
        // SAFETY: the entries take two words and raise last.
        unsafe {
            let (error, result) =
                crate::unwind::protected_call2(compare as *const () as usize, left, right);
            if error.is_error() {
                let report = crate::errors::report_text(error);
                crate::object::prism_rt_object_release(error.0 as *mut u8);
                report
            } else {
                (result as u32 as i32).to_string()
            }
        }
    }

    /// `standard-library`, "Numbers, Characters, Booleans and Strings Are Comparable": every
    /// kind against what Kotlin 2.1.10 printed for `c(a, b)` with
    /// `fun <T : Comparable<T>> c(a: T, b: T) = a.compareTo(b)` (the apply's probe).
    #[test]
    fn kotlin_s_answers_through_comparable() {
        let _lock = test_lock();
        start_tracking(true);
        let ints = [
            (1, 5, "-1"),
            (5, 1, "1"),
            (3, 3, "0"),
            (i32::MIN, i32::MAX, "-1"),
        ];
        for (a, b, expected) in ints {
            assert_eq!(call(compare_int, int(a), int(b)), expected);
        }
        let byte = |v: i8| narrow(BYTE, v as i32 as u32);
        assert_eq!(call(compare_byte, byte(1), byte(5)), "-4");
        assert_eq!(call(compare_byte, byte(-128), byte(127)), "-255");
        let short = |v: i16| narrow(SHORT, v as i32 as u32);
        assert_eq!(call(compare_short, short(1), short(500)), "-499");
        let char = |v: u16| narrow(CHAR, u32::from(v));
        assert_eq!(
            call(compare_char, char(b'a' as u16), char(b'c' as u16)),
            "-2"
        );
        assert_eq!(call(compare_char, char(0xD83D), char(b'a' as u16)), "55260");
        let boolean = |v: bool| narrow(BOOLEAN, u32::from(v));
        assert_eq!(call(compare_boolean, boolean(false), boolean(true)), "-1");
        assert_eq!(call(compare_boolean, boolean(true), boolean(false)), "1");
        assert_eq!(call(compare_boolean, boolean(true), boolean(true)), "0");
        let float = |v: f32| narrow(FLOAT, v.to_bits());
        assert_eq!(call(compare_float, float(-0.0), float(0.0)), "-1");
        assert_eq!(
            call(compare_float, float(f32::NAN), float(f32::INFINITY)),
            "1"
        );
        assert_eq!(call(compare_float, float(f32::NAN), float(-f32::NAN)), "0");
        assert_eq!(call(compare_float, float(1.5), float(-2.0)), "1");
        // SAFETY: the boxes and strings are released below.
        unsafe {
            let long = |v: i64| prism_rt_box_long(v, std::ptr::null());
            let (a, b, c) = (long(1), long(5), long(i64::MIN));
            assert_eq!(call(compare_long, a, b), "-1");
            assert_eq!(call(compare_long, c, a), "-1");
            assert_eq!(call(compare_long, b, a), "1");
            let double = |v: f64| prism_rt_box_double(v, std::ptr::null());
            let doubles = [-0.0, 0.0, f64::NAN, f64::INFINITY, 1.5, 2.5].map(double);
            assert_eq!(call(compare_double, doubles[0], doubles[1]), "-1");
            assert_eq!(call(compare_double, doubles[1], doubles[0]), "1");
            assert_eq!(call(compare_double, doubles[2], doubles[3]), "1");
            assert_eq!(call(compare_double, doubles[2], doubles[2]), "0");
            assert_eq!(call(compare_double, doubles[4], doubles[5]), "-1");
            let strings = ["a", "c", "ab", "", "abc"].map(SharedString::new);
            let pair = SharedString::from_utf16(&[0xD83D, 0xDE00]);
            let high = SharedString::from_utf16(&[0xFFFF]);
            let word = |s: &SharedString| s.reference() as u64;
            assert_eq!(
                call(compare_string, word(&strings[0]), word(&strings[1])),
                "-2"
            );
            assert_eq!(
                call(compare_string, word(&strings[2]), word(&strings[0])),
                "1"
            );
            assert_eq!(
                call(compare_string, word(&strings[3]), word(&strings[4])),
                "-3"
            );
            assert_eq!(
                call(compare_string, word(&strings[4]), word(&strings[4])),
                "0"
            );
            assert_eq!(call(compare_string, word(&pair), word(&high)), "-10178");
            // A word of another type fails as a cast to the receiver's type does: a boxed
            // `Long` reached as a `Comparable<Int>` is no `Int`.
            assert_eq!(
                call(compare_int, int(1), a),
                "ClassCastException: Long cannot be cast to Int\n"
            );
            assert_eq!(
                call(compare_string, word(&strings[0]), int(1)),
                "ClassCastException: Int cannot be cast to String\n"
            );
            for word in [a, b, c].into_iter().chain(doubles) {
                prism_rt_word_release(word);
            }
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }

    /// Simulates the backend's directory probe and slot lookup on every scalar and string
    /// descriptor, verifying that `descriptor - 16` holds `Comparable`'s id, `descriptor - 8`
    /// reaches its `compare_*` entry through one slot indirection, and `descriptor + TABLES_OFFSET`
    /// holds an empty display of depth 0.
    #[test]
    fn runtime_descriptors_dispatch_comparable_through_their_directories() {
        use prism_object::{
            directory_index, directory_word, ClassTables, COMPARABLE_INTERFACE_ID,
            DIRECTORY_ENTRY_SIZE, TABLES_OFFSET,
        };
        let cases: [(&TypeDescriptor, *const u8); 9] = [
            (
                crate::word::built_in_descriptor(BOOLEAN).unwrap(),
                compare_boolean as *const u8,
            ),
            (
                crate::word::built_in_descriptor(BYTE).unwrap(),
                compare_byte as *const u8,
            ),
            (
                crate::word::built_in_descriptor(SHORT).unwrap(),
                compare_short as *const u8,
            ),
            (
                crate::word::built_in_descriptor(CHAR).unwrap(),
                compare_char as *const u8,
            ),
            (
                crate::word::built_in_descriptor(INT).unwrap(),
                compare_int as *const u8,
            ),
            (
                crate::word::built_in_descriptor(FLOAT).unwrap(),
                compare_float as *const u8,
            ),
            (long_descriptor(), compare_long as *const u8),
            (double_descriptor(), compare_double as *const u8),
            (string_descriptor(), compare_string as *const u8),
        ];
        for (descriptor, expected_code) in cases {
            assert_eq!(descriptor.directory, directory_word(0, 0));
            assert_eq!(
                directory_index(descriptor.directory, COMPARABLE_INTERFACE_ID),
                0
            );
            // SAFETY: every listed descriptor lives inside a `SingleInterfaceDescriptor`.
            unsafe {
                let base = descriptor as *const TypeDescriptor as *const u8;
                let entry_id = *(base.sub(DIRECTORY_ENTRY_SIZE) as *const u64);
                assert_eq!(entry_id, COMPARABLE_INTERFACE_ID);
                let table = *(base.sub(DIRECTORY_ENTRY_SIZE - 8) as *const *const *const *const u8);
                let slot = *table;
                let code = *slot;
                assert_eq!(code, expected_code);
                let tables = &*(base.add(TABLES_OFFSET) as *const ClassTables);
                assert_eq!(tables.depth, 0);
                assert_eq!(tables.table_length, 0);
                assert!(tables.display.iter().all(|&entry| entry == 0));
            }
        }
    }
}
