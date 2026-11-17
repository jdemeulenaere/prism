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
use crate::string::{prism_rt_string_descriptor, StringView};
use crate::word::{DOUBLE_DESCRIPTOR, LONG_DESCRIPTOR};
use prism_object::word::{id_of, is_narrow, is_reference, payload, tag_of};
use prism_object::word::{BOOLEAN, BYTE, CHAR, FLOAT, INT, SHORT};
use prism_object::{ObjectHeader, TypeDescriptor};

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
    let Some(left) = object_of(receiver, &LONG_DESCRIPTOR) else {
        not_comparable(receiver, &LONG_DESCRIPTOR, "Long")
    };
    let Some(right) = object_of(other, &LONG_DESCRIPTOR) else {
        not_comparable(other, &LONG_DESCRIPTOR, "Long")
    };
    sign((*(left as *const i64)).cmp(&*(right as *const i64)))
}

/// `Double.compareTo` through `Comparable`: two boxes, in the total order.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_double(receiver: u64, other: u64) -> i32 {
    let Some(left) = object_of(receiver, &DOUBLE_DESCRIPTOR) else {
        not_comparable(receiver, &DOUBLE_DESCRIPTOR, "Double")
    };
    let Some(right) = object_of(other, &DOUBLE_DESCRIPTOR) else {
        not_comparable(other, &DOUBLE_DESCRIPTOR, "Double")
    };
    total_order(*(left as *const f64), *(right as *const f64))
}

/// `String.compareTo` through `Comparable`: by UTF-16 units, as the typed one.
///
/// # Safety
///
/// As for [`compare_int`].
pub unsafe extern "C" fn compare_string(receiver: u64, other: u64) -> i32 {
    let Some(left) = object_of(receiver, &prism_rt_string_descriptor) else {
        not_comparable(receiver, &prism_rt_string_descriptor, "String")
    };
    let Some(right) = object_of(other, &prism_rt_string_descriptor) else {
        not_comparable(other, &prism_rt_string_descriptor, "String")
    };
    crate::string::compare::compare(StringView::of(left), StringView::of(right))
}

/// `compareTo` of two words of a scalar or a string, as the receiver's kind's `Comparable`
/// gives it: the collections' sorting and `min`/`max` compare elements that are not objects
/// through it (the twelfth implementer of `kotlin-collections`), until the descriptors carry
/// their `Comparable` tables (task 3.5). A word of any other kind raises the class-cast error
/// to `Comparable`, as Kotlin's sort of elements that are not comparable does on the JVM.
///
/// # Safety
///
/// `receiver` and `other` must point at words whose references, if any, are live; the caller
/// keeps both.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_compare_scalar_words(
    receiver: *const u64,
    other: *const u64,
) -> i32 {
    let (receiver, other) = (*receiver, *other);
    if is_narrow(receiver) {
        let compare = match id_of(tag_of(receiver)) {
            INT => compare_int,
            SHORT => compare_short,
            BYTE => compare_byte,
            CHAR => compare_char,
            BOOLEAN => compare_boolean,
            FLOAT => compare_float,
            _ => not_comparable(receiver, std::ptr::null(), "Comparable"),
        };
        return compare(receiver, other);
    }
    if is_reference(receiver) {
        let held = (*ObjectHeader::of(receiver as *mut u8)).descriptor;
        if std::ptr::eq(held, &LONG_DESCRIPTOR) {
            return compare_long(receiver, other);
        }
        if std::ptr::eq(held, &DOUBLE_DESCRIPTOR) {
            return compare_double(receiver, other);
        }
        if std::ptr::eq(held, &prism_rt_string_descriptor) {
            return compare_string(receiver, other);
        }
    }
    not_comparable(receiver, std::ptr::null(), "Comparable")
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
                "panic: class cast: Long cannot be cast to Int\n"
            );
            assert_eq!(
                call(compare_string, word(&strings[0]), int(1)),
                "panic: class cast: Int cannot be cast to String\n"
            );
            for word in [a, b, c].into_iter().chain(doubles) {
                prism_rt_word_release(word);
            }
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }
}
