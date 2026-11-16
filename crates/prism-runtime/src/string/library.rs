//! The externals of the string library, `/prism/text/` (D20 of `strings-as-objects`): searches,
//! regions, case mappings, replacement, repetition and parsing, each over `&String` parameters,
//! which are the addresses of the places holding the strings.
//!
//! An entry that can fail takes its caller's location record last (`@TrackCaller`) and has the
//! shape of D9 of `error-unwinding`: an inner function gives a `Result`, holding nothing when it
//! gives the error, and the entry raises it as its last action, or ends the program with errors
//! fatal.

use super::compare::{index_of, index_of_unit, last_index_of, last_index_of_unit, region_matches};
use super::convert::{change_case, repeat, replace, replace_unit, to_double, to_int};
use super::index::substring;
use super::object::StringView;
use crate::errors::ErrorWord;
use crate::panic::{panic_at_caller, CallerLocation, PanicKind};
use crate::unwind::raise_on_error;

/// The string the place `text` holds.
///
/// # Safety
///
/// `text` must hold a reference to a live string, which outlives the view.
unsafe fn held<'a>(text: *const *const u8) -> StringView<'a> {
    StringView::of(*text)
}

/// The error `kind` with `detail`, at `location`: made by `raised` with errors raised, and
/// fatal otherwise.
///
/// # Safety
///
/// `location` must point at a caller location record of generated code.
unsafe fn fail<T>(
    kind: PanicKind,
    detail: impl FnOnce() -> String,
    raised: impl FnOnce() -> ErrorWord,
    location: *const CallerLocation,
) -> Result<T, ErrorWord> {
    if crate::errors::enabled() {
        return Err(raised());
    }
    panic_at_caller(kind, &detail(), location)
}

/// `text.substring(start, end)`: the units from `start` to `end`, or the error `string range
/// <start>..<end> out of range for length <n>` for a range outside `0..length` or reversed.
///
/// # Safety
///
/// `text` must hold a reference to a live string, and `location` point at a caller location
/// record.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_substring(
    text: *const *const u8,
    start: i32,
    end: i32,
    location: *const CallerLocation,
) -> *mut u8 {
    raise_on_error(string_substring(held(text), start, end, location))
}

unsafe fn string_substring(
    view: StringView,
    start: i32,
    end: i32,
    location: *const CallerLocation,
) -> Result<*mut u8, ErrorWord> {
    let length = view.length();
    if start < 0 || end < start || end as usize > length {
        return fail(
            PanicKind::StringRangeOutOfRange,
            || format!("{}..{} out of range for length {}", start, end, length),
            || crate::errors::raise_string_range(start, end, length as i32, location),
            location,
        );
    }
    Ok(substring(view, start as usize, end as usize))
}

/// `text.indexOf(other, start, ignoreCase)`.
///
/// # Safety
///
/// `text` and `other` must hold references to live strings.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_index_of(
    text: *const *const u8,
    other: *const *const u8,
    start: i32,
    ignore_case: u8,
) -> i32 {
    index_of(held(text), held(other), i64::from(start), ignore_case != 0)
}

/// `text.lastIndexOf(other, start, ignoreCase)`.
///
/// # Safety
///
/// As for [`prism_rt_string_index_of`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_last_index_of(
    text: *const *const u8,
    other: *const *const u8,
    start: i32,
    ignore_case: u8,
) -> i32 {
    last_index_of(held(text), held(other), i64::from(start), ignore_case != 0)
}

/// `text.indexOf(unit, start, ignoreCase)` of a `Char`.
///
/// # Safety
///
/// `text` must hold a reference to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_index_of_char(
    text: *const *const u8,
    unit: u32,
    start: i32,
    ignore_case: u8,
) -> i32 {
    index_of_unit(held(text), unit as u16, i64::from(start), ignore_case != 0)
}

/// `text.lastIndexOf(unit, start, ignoreCase)` of a `Char`.
///
/// # Safety
///
/// `text` must hold a reference to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_last_index_of_char(
    text: *const *const u8,
    unit: u32,
    start: i32,
    ignore_case: u8,
) -> i32 {
    last_index_of_unit(held(text), unit as u16, i64::from(start), ignore_case != 0)
}

/// `text.regionMatches(thisOffset, other, otherOffset, length, ignoreCase)`: `false` for a
/// region outside either string.
///
/// # Safety
///
/// `text` and `other` must hold references to live strings.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_region_matches(
    text: *const *const u8,
    this_offset: i32,
    other: *const *const u8,
    other_offset: i32,
    length: i32,
    ignore_case: u8,
) -> u8 {
    u8::from(region_matches(
        held(text),
        i64::from(this_offset),
        held(other),
        i64::from(other_offset),
        i64::from(length),
        ignore_case != 0,
    ))
}

/// `text.lowercase()`: the string itself when nothing changes.
///
/// # Safety
///
/// `text` must hold a reference to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_lowercase(text: *const *const u8) -> *mut u8 {
    change_case(held(text), false)
}

/// `text.uppercase()`: the string itself when nothing changes.
///
/// # Safety
///
/// `text` must hold a reference to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_uppercase(text: *const *const u8) -> *mut u8 {
    change_case(held(text), true)
}

/// `text.replace(old, new, ignoreCase)` of strings.
///
/// # Safety
///
/// `text`, `old` and `new` must hold references to live strings.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_replace(
    text: *const *const u8,
    old: *const *const u8,
    new: *const *const u8,
    ignore_case: u8,
) -> *mut u8 {
    replace(held(text), held(old), held(new), ignore_case != 0)
}

/// `text.replace(old, new, ignoreCase)` of `Char`s.
///
/// # Safety
///
/// `text` must hold a reference to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_replace_char(
    text: *const *const u8,
    old: u32,
    new: u32,
    ignore_case: u8,
) -> *mut u8 {
    replace_unit(held(text), old as u16, new as u16, ignore_case != 0)
}

/// `text.repeat(n)`, or the error `repeat count <n> is less than zero`.
///
/// # Safety
///
/// `text` must hold a reference to a live string, and `location` point at a caller location
/// record.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_repeat(
    text: *const *const u8,
    n: i32,
    location: *const CallerLocation,
) -> *mut u8 {
    raise_on_error(string_repeat(held(text), n, location))
}

unsafe fn string_repeat(
    view: StringView,
    n: i32,
    location: *const CallerLocation,
) -> Result<*mut u8, ErrorWord> {
    if n < 0 {
        return fail(
            PanicKind::IllegalArgument,
            || negative_count_text(i64::from(n), NegativeCount::Repeat),
            || crate::errors::raise_negative_count(n, NegativeCount::Repeat as u64, location),
            location,
        );
    }
    Ok(repeat(view, n as usize))
}

/// What [`prism_rt_string_to_int`] gives for a text that is no `Int`: 2^32, which no `Int` is,
/// and which the library writes as `4294967296L`.
pub const NOT_AN_INT: i64 = 1 << 32;

/// `text.toIntOrNull()` as a `Long`: the value, or [`NOT_AN_INT`].
///
/// # Safety
///
/// `text` must hold a reference to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_to_int(text: *const *const u8) -> i64 {
    to_int(held(text)).map_or(NOT_AN_INT, i64::from)
}

/// Whether `text.toDoubleOrNull()` gives a value.
///
/// # Safety
///
/// `text` must hold a reference to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_is_double(text: *const *const u8) -> u8 {
    u8::from(to_double(held(text)).is_some())
}

/// `text.toDoubleOrNull()`'s value, NaN for a text that has none.
///
/// # Safety
///
/// `text` must hold a reference to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_to_double(text: *const *const u8) -> f64 {
    to_double(held(text)).unwrap_or(f64::NAN)
}

/// The error `number format: "<text>"` of `toInt()` and `toDouble()`; never returns.
///
/// # Safety
///
/// `text` must hold a reference to a live string, and `location` point at a caller location
/// record.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_number_format(
    text: *const *const u8,
    location: *const CallerLocation,
) -> ! {
    let view = held(text);
    match fail::<()>(
        PanicKind::NumberFormat,
        || view.to_text().into_owned(),
        || crate::errors::raise_number_format(view.reference(), location),
        location,
    ) {
        Err(word) => crate::unwind::raise(word),
        Ok(()) => unreachable!("a failure"),
    }
}

/// What a count less than zero was for, which its error's text names.
#[derive(Clone, Copy)]
#[repr(u64)]
pub(crate) enum NegativeCount {
    /// `repeat(n)`: "repeat count <n> is less than zero".
    Repeat = 0,
    /// `take`, `drop` and their `Last` forms: Kotlin's "Requested character count <n> is less
    /// than zero.".
    Requested = 1,
    /// `padStart` and `padEnd`: Kotlin's "Desired length <n> is less than zero.".
    Desired = 2,
}

/// The text of the error of the count `n` less than zero, for `what`.
pub(crate) fn negative_count_text(n: i64, what: NegativeCount) -> String {
    match what {
        NegativeCount::Repeat => format!("repeat count {} is less than zero", n),
        NegativeCount::Requested => format!("Requested character count {} is less than zero.", n),
        NegativeCount::Desired => format!("Desired length {} is less than zero.", n),
    }
}

/// The error of a count `n` less than zero for `take`, `drop`, their `Last` forms (`what` 1)
/// or a padding (`what` 2); never returns.
///
/// # Safety
///
/// `location` must point at a caller location record.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_negative_count(
    n: i32,
    what: i32,
    location: *const CallerLocation,
) -> ! {
    let what = if what == 2 {
        NegativeCount::Desired
    } else {
        NegativeCount::Requested
    };
    match fail::<()>(
        PanicKind::IllegalArgument,
        || negative_count_text(i64::from(n), what),
        || crate::errors::raise_negative_count(n, what as u64, location),
        location,
    ) {
        Err(word) => crate::unwind::raise(word),
        Ok(()) => unreachable!("a failure"),
    }
}

/// The error `Char sequence is empty.` of `first()` and `last()` on an empty string; never
/// returns.
///
/// # Safety
///
/// `location` must point at a caller location record.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_empty(location: *const CallerLocation) -> ! {
    const TEXT: &str = "Char sequence is empty.";
    match fail::<()>(
        PanicKind::NoSuchElement,
        || TEXT.to_string(),
        || crate::errors::error(PanicKind::NoSuchElement, TEXT, location),
        location,
    ) {
        Err(word) => crate::unwind::raise(word),
        Ok(()) => unreachable!("a failure"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::allocation::{allocation_statistics, start_tracking, test_lock};
    use crate::string::create::tests::Texts;
    use crate::string::index::Units;
    use crate::string::object::SharedString;

    /// The units of the string `reference` refers to, which the caller gives up.
    fn units_of(reference: *mut u8) -> Vec<u16> {
        // SAFETY: the reference is owned and live.
        let string = unsafe { SharedString::from_owned(reference) };
        Units::from(string.view(), 0).collect()
    }

    /// The JVM's `indexOf(needle, from)` over units.
    fn index_oracle(text: &[u16], needle: &[u16], from: i64) -> i32 {
        let length = text.len() as i64;
        let from = from.max(0);
        if from >= length {
            return if needle.is_empty() { length as i32 } else { -1 };
        }
        let last = length - needle.len() as i64;
        let mut index = from;
        while index <= last {
            let at = index as usize;
            if text[at..at + needle.len()] == *needle {
                return index as i32;
            }
            index += 1;
        }
        -1
    }

    /// The JVM's `lastIndexOf(needle, from)` over units.
    fn last_index_oracle(text: &[u16], needle: &[u16], from: i64) -> i32 {
        let right = text.len() as i64 - needle.len() as i64;
        let mut index = from.min(right);
        while index >= 0 {
            let at = index as usize;
            if text[at..at + needle.len()] == *needle {
                return index as i32;
            }
            index -= 1;
        }
        -1
    }

    /// Kotlin's `replace(old, new)` over units, as `kotlin.text` writes its loop.
    fn replace_oracle(text: &[u16], old: &[u16], new: &[u16]) -> Vec<u16> {
        let mut occurrence = index_oracle(text, old, 0);
        if occurrence < 0 {
            return text.to_vec();
        }
        let step = old.len().max(1);
        let mut out = Vec::new();
        let mut i = 0usize;
        loop {
            let at = occurrence as usize;
            out.extend_from_slice(&text[i..at]);
            out.extend_from_slice(new);
            i = at + old.len();
            if at >= text.len() {
                break;
            }
            occurrence = index_oracle(text, old, (at + step) as i64);
            if occurrence <= 0 {
                break;
            }
        }
        out.extend_from_slice(&text[i..]);
        out
    }

    /// The unit `unit` mapped to uppercase when its mapping is one unit, else itself.
    fn upper_unit(unit: u16) -> u16 {
        char::from_u32(u32::from(unit))
            .map(|c| {
                let mut mapped = c.to_uppercase();
                match (mapped.next(), mapped.next()) {
                    (Some(m), None) if (m as u32) < 0x10000 => m as u16,
                    _ => unit,
                }
            })
            .unwrap_or(unit)
    }

    /// strings, "Searching a String", "Prefixes, Suffixes and Regions", "Case Conversion" and
    /// "Replacing, Repeating and Padding": every external of the library against Rust's own
    /// operations, or a direct transcription of Kotlin's over units, on generated texts.
    #[test]
    fn the_externals_agree_with_rust() {
        let _lock = test_lock();
        start_tracking(true);
        let mut texts = Texts::new(20261116);
        let rounds = if cfg!(miri) { 20 } else { 3000 };
        for round in 0..rounds {
            let mix = (round % 3) as u32;
            let length = (texts.next() % 90) as usize;
            let text = texts.text(length, mix);
            let length = text.len();
            // A needle cut from the text half the time, so that searches find something.
            let needle = if texts.next().is_multiple_of(2) && !text.is_empty() {
                let start = (texts.next() % length as u64) as usize;
                let end = start + (texts.next() % (length - start + 1) as u64) as usize;
                text[start..end].to_vec()
            } else {
                let count = (texts.next() % 3) as usize;
                texts.text(count, mix)
            };
            let count = (texts.next() % 4) as usize;
            let other = texts.text(count, mix);
            let string = SharedString::from_utf16(&text);
            let needle_string = SharedString::from_utf16(&needle);
            let other_string = SharedString::from_utf16(&other);
            let (place, needle_place, other_place) = (
                string.reference() as *const u8,
                needle_string.reference() as *const u8,
                other_string.reference() as *const u8,
            );
            let start = (texts.next() % (length as u64 + 4)) as i32 - 2;
            // SAFETY: each place holds a live string for the whole round.
            unsafe {
                assert_eq!(
                    prism_rt_string_index_of(&place, &needle_place, start, 0),
                    index_oracle(&text, &needle, i64::from(start)),
                    "indexOf {:?} in {:?} from {}",
                    needle,
                    text,
                    start
                );
                assert_eq!(
                    prism_rt_string_last_index_of(&place, &needle_place, start, 0),
                    last_index_oracle(&text, &needle, i64::from(start)),
                    "lastIndexOf {:?} in {:?} from {}",
                    needle,
                    text,
                    start
                );
                if let Some(&unit) = needle.first() {
                    assert_eq!(
                        prism_rt_string_index_of_char(&place, u32::from(unit), start, 0),
                        index_oracle(&text, &[unit], i64::from(start)),
                    );
                    assert_eq!(
                        prism_rt_string_last_index_of_char(&place, u32::from(unit), start, 0),
                        last_index_oracle(&text, &[unit], i64::from(start)),
                    );
                }
                let offset = (texts.next() % (length as u64 + 2)) as i32 - 1;
                let region = needle.len() as i32;
                let fits = offset >= 0 && offset as usize + needle.len() <= length;
                assert_eq!(
                    prism_rt_string_region_matches(&place, offset, &needle_place, 0, region, 0)
                        != 0,
                    fits && text[offset as usize..offset as usize + needle.len()] == *needle,
                );
                assert_eq!(
                    units_of(prism_rt_string_replace(
                        &place,
                        &needle_place,
                        &other_place,
                        0
                    )),
                    replace_oracle(&text, &needle, &other),
                    "replace {:?} by {:?} in {:?}",
                    needle,
                    other,
                    text
                );
                let n = (texts.next() % 4) as i32;
                assert_eq!(
                    units_of(prism_rt_string_repeat(&place, n, std::ptr::null())),
                    text.repeat(n as usize)
                );
                // With `ignoreCase`, a text matches its units mapped to uppercase.
                let upper_units: Vec<u16> = text.iter().map(|&unit| upper_unit(unit)).collect();
                let upper_string = SharedString::from_utf16(&upper_units);
                let upper_place = upper_string.reference() as *const u8;
                assert_eq!(
                    prism_rt_string_region_matches(&place, 0, &upper_place, 0, length as i32, 1),
                    1,
                    "{:?}",
                    text
                );
                // The case mappings, on text Rust holds: without a lone surrogate.
                if let Ok(rust) = String::from_utf16(&text) {
                    let upper: Vec<u16> = rust.to_uppercase().encode_utf16().collect();
                    let lower: Vec<u16> = rust.to_lowercase().encode_utf16().collect();
                    assert_eq!(units_of(prism_rt_string_uppercase(&place)), upper);
                    assert_eq!(units_of(prism_rt_string_lowercase(&place)), lower);
                }
            }
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }

    /// strings, "Strings Convert to Numbers": `toIntOrNull` and `toDoubleOrNull` against Rust's
    /// parsers on texts both read alike.
    #[test]
    fn numbers_agree_with_rust() {
        let _lock = test_lock();
        start_tracking(true);
        for text in [
            "0",
            "-0",
            "+7",
            "42",
            "2147483647",
            "-2147483648",
            "2147483648",
            "-2147483649",
            "",
            "-",
            "+",
            "1_0",
            "0x10",
            "007",
            "1.5",
            "1e3",
            "-.5",
            ".5",
            "5.",
            "1.5e-3",
            "NaN",
            "-Infinity",
            "Infinity",
            "1e400",
            "abc",
        ] {
            let string = SharedString::new(text);
            let place = string.reference() as *const u8;
            // SAFETY: the place holds a live string.
            let (int, is_double, double) = unsafe {
                (
                    prism_rt_string_to_int(&place),
                    prism_rt_string_is_double(&place) != 0,
                    prism_rt_string_to_double(&place),
                )
            };
            let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
            let expected_int = if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                text.parse::<i32>().ok()
            } else {
                None
            };
            assert_eq!(
                (int != NOT_AN_INT).then_some(int as i32),
                expected_int,
                "{:?}",
                text
            );
            // Rust's parser takes `inf`, `infinity` and `nan`, which Kotlin does not; on these
            // texts the two agree.
            let expected_double = text.parse::<f64>().ok();
            assert_eq!(is_double, expected_double.is_some(), "{:?}", text);
            if let Some(expected) = expected_double {
                assert!(
                    expected == double || (expected.is_nan() && double.is_nan()),
                    "{:?}",
                    text
                );
            }
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }
}
