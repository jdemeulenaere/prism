//! Strings to and from other values (D17 of `strings-as-objects`): the texts of the scalars,
//! `toIntOrNull` and `toDoubleOrNull`, the case mappings, `repeat` and `replace`.

use super::compare::{index_of, units_match};
use super::create::{
    decode, encode, ends_with_high, from_canonical, from_utf16, from_utf8, starts_with_low,
    write_index,
};
use super::index::Units;
use super::object::{allocate, empty, retain, text_of, StringView, ASCII, FALSE, TRUE};
use crate::double::{format_double, format_float};
use crate::panic::{panic_without_location, PanicKind};

/// The text of an `Int` or a `Long`, formatted on the stack: one allocation, the string, or
/// none for a single digit, whose string is static.
pub(crate) fn int_text(value: i64) -> *mut u8 {
    let mut buffer = [0u8; 20];
    let start = super::template::int_digits(value, &mut buffer);
    from_canonical(&buffer[start..], 20 - start, false)
}

/// The text of a `Double`.
pub(crate) fn double_text(value: f64) -> *mut u8 {
    let text = format_double(value);
    from_canonical(text.as_bytes(), text.len(), false)
}

/// The text of a `Float`.
pub(crate) fn float_text(value: f32) -> *mut u8 {
    let text = format_float(value);
    from_canonical(text.as_bytes(), text.len(), false)
}

/// The text of a `Boolean`: a static string.
pub(crate) fn bool_text(value: bool) -> *mut u8 {
    if value {
        TRUE.share()
    } else {
        FALSE.share()
    }
}

/// The text of a `Char`, one UTF-16 unit: a static string for ASCII, a lone surrogate kept as
/// one.
pub(crate) fn char_text(unit: u16) -> *mut u8 {
    if unit < 0x80 {
        return ASCII[unit as usize].share();
    }
    from_utf16(&[unit])
}

/// Kotlin's `toIntOrNull()`: an optional `+` or `-`, then decimal digits, within `Int`. A digit
/// is any unit the JVM's `Character.digit(c, 10)` reads, as Kotlin's `digitOf` does: the ASCII
/// digits and the other decimal digits of the Basic Multilingual Plane (U+0663, Arabic-Indic
/// three, is 3).
pub(crate) fn to_int(view: StringView) -> Option<i32> {
    let mut units = Units::from(view, 0);
    let first = units.next()?;
    let (negative, first_digit) = match first {
        0x2D => (true, None),
        0x2B => (false, None),
        _ => (false, Some(first)),
    };
    let mut value: i64 = 0;
    let mut digits = 0;
    for unit in first_digit.into_iter().chain(units) {
        value = value * 10 + i64::from(decimal_digit(unit)?);
        digits += 1;
        if value > 1 << 31 {
            return None;
        }
    }
    if digits == 0 {
        return None;
    }
    let value = if negative { -value } else { value };
    i32::try_from(value).ok()
}

/// The first unit of each run of ten decimal digits of the Basic Multilingual Plane (Unicode's
/// `Nd` category, as the JVM's `Character.digit(c, 10)` reads them on JDK 21), ASCII first.
const DIGIT_ZEROS: [u16; 37] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10,
];

/// The value of the decimal digit `unit`, or `None` when it is no digit.
fn decimal_digit(unit: u16) -> Option<u8> {
    let zero = match DIGIT_ZEROS.binary_search(&unit) {
        Ok(index) => DIGIT_ZEROS[index],
        Err(0) => return None,
        Err(index) => DIGIT_ZEROS[index - 1],
    };
    let digit = unit - zero;
    (digit < 10).then_some(digit as u8)
}

/// Kotlin's `toDoubleOrNull()` on the JVM: the grammar of `java.lang.Double.valueOf`, with
/// leading and trailing characters up to U+0020, a sign, `NaN`, `Infinity`, decimal and
/// hexadecimal notation and a `f`, `F`, `d` or `D` suffix.
pub(crate) fn to_double(view: StringView) -> Option<f64> {
    let text = view.as_str()?;
    let text = text.trim_matches(|c: char| c <= '\u{20}');
    let (negative, body) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    let sign = if negative { -1.0 } else { 1.0 };
    match body {
        "NaN" => return Some(f64::NAN),
        "Infinity" => return Some(sign * f64::INFINITY),
        _ => {}
    }
    let body = body.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(body);
    let value = if body.starts_with("0x") || body.starts_with("0X") {
        parse_hexadecimal(&body[2..])?
    } else {
        parse_decimal(body)?
    };
    Some(sign * value)
}

/// `Digits [. [Digits]] [Exponent]` or `. Digits [Exponent]`, parsed by Rust once checked.
fn parse_decimal(body: &str) -> Option<f64> {
    let bytes = body.as_bytes();
    let mut at = 0;
    let integer = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    at += integer;
    let mut fraction = 0;
    if bytes.get(at) == Some(&b'.') {
        at += 1;
        fraction = bytes[at..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        at += fraction;
    }
    if integer + fraction == 0 {
        return None;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        let exponent = bytes[at..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if exponent == 0 {
            return None;
        }
        at += exponent;
    }
    if at != bytes.len() {
        return None;
    }
    body.parse::<f64>().ok()
}

/// `HexDigits [.] p Exponent` or `[HexDigits] . HexDigits p Exponent`, after `0x`, correctly
/// rounded.
fn parse_hexadecimal(body: &str) -> Option<f64> {
    let bytes = body.as_bytes();
    let mut at = 0;
    let mut mantissa: u64 = 0;
    let mut exponent: i64 = 0;
    let mut sticky = false;
    let mut digits = 0;
    let mut seen_point = false;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b'.' && !seen_point {
            seen_point = true;
            at += 1;
            continue;
        }
        let Some(digit) = (byte as char).to_digit(16) else {
            break;
        };
        digits += 1;
        if mantissa >> 60 == 0 {
            mantissa = mantissa << 4 | digit as u64;
            if seen_point {
                exponent -= 4;
            }
        } else {
            sticky |= digit != 0;
            if !seen_point {
                exponent += 4;
            }
        }
        at += 1;
    }
    if digits == 0 || !matches!(bytes.get(at), Some(b'p' | b'P')) {
        return None;
    }
    at += 1;
    let negative = match bytes.get(at) {
        Some(b'-') => {
            at += 1;
            true
        }
        Some(b'+') => {
            at += 1;
            false
        }
        _ => false,
    };
    let start = at;
    let mut binary: i64 = 0;
    while at < bytes.len() && bytes[at].is_ascii_digit() {
        binary = (binary * 10 + (bytes[at] - b'0') as i64).min(1 << 40);
        at += 1;
    }
    if at == start || at != bytes.len() {
        return None;
    }
    let exponent = exponent + if negative { -binary } else { binary };
    Some(scale_binary(mantissa, sticky, exponent))
}

/// `mantissa * 2^exponent`, rounded to nearest, ties to even, `sticky` saying that bits below
/// the mantissa were not zero.
fn scale_binary(mantissa: u64, sticky: bool, exponent: i64) -> f64 {
    if mantissa == 0 {
        return 0.0;
    }
    let leading = mantissa.leading_zeros() as i64;
    // The value is 1.f * 2^(top) with `top` the position of the highest bit.
    let top = 63 - leading + exponent;
    if top > 1023 {
        return f64::INFINITY;
    }
    // The number of mantissa bits kept: 53 for a normal result, fewer for a subnormal one.
    let kept = if top >= -1022 { 53 } else { 53 - (-1022 - top) };
    let normalized = mantissa << leading; // highest bit at 63
    if kept <= 0 {
        if kept < 0 {
            return 0.0;
        }
        // Half the smallest subnormal or more: above half rounds up, exactly half to even (0).
        let above_half = normalized << 1 != 0 || sticky;
        return if above_half { f64::from_bits(1) } else { 0.0 };
    }
    let shift = 64 - kept;
    let mut kept_bits = normalized >> shift;
    let rest = normalized & ((1u64 << shift) - 1);
    let half = 1u64 << (shift - 1);
    if rest > half || (rest == half && (sticky || kept_bits & 1 == 1)) {
        kept_bits += 1;
    }
    // kept_bits * 2^(top - kept + 1), in two exact steps that each stay a normal power of two.
    let power = top - kept + 1;
    let first = power / 2;
    let two_to = |p: i64| f64::from_bits(((p + 1023) as u64) << 52);
    let value = kept_bits as f64 * two_to(first) * two_to(power - first);
    if value.is_finite() {
        value
    } else {
        f64::INFINITY
    }
}

/// `lowercase()` or `uppercase()`: Unicode's full case mappings without a locale, the string
/// itself when nothing changes, and a lone surrogate unchanged.
pub(crate) fn change_case(view: StringView, upper: bool) -> *mut u8 {
    let bytes = view.bytes();
    let same = || {
        // SAFETY: the caller holds the string.
        unsafe { retain(view.reference()) };
        view.reference()
    };
    if view.is_ascii() {
        let changes = bytes.iter().any(|b| {
            if upper {
                b.is_ascii_lowercase()
            } else {
                b.is_ascii_uppercase()
            }
        });
        if !changes {
            return same();
        }
        let mapped: Vec<u8> = bytes
            .iter()
            .map(|b| {
                if upper {
                    b.to_ascii_uppercase()
                } else {
                    b.to_ascii_lowercase()
                }
            })
            .collect();
        return from_canonical(&mapped, mapped.len(), false);
    }
    let mapped: Vec<u8> = match view.as_str() {
        Some(text) => {
            let mapped = if upper {
                text.to_uppercase()
            } else {
                text.to_lowercase()
            };
            if mapped == text {
                return same();
            }
            return from_utf8(mapped.as_bytes());
        }
        None => {
            // Each run of valid text mapped, each lone surrogate kept.
            let mut out = Vec::with_capacity(bytes.len());
            let mut run_start = 0;
            let mut at = 0;
            while at <= bytes.len() {
                let lone = at < bytes.len() && bytes[at] == 0xED && bytes[at + 1] >= 0xA0;
                if at == bytes.len() || lone {
                    // SAFETY: a run between lone surrogates is valid UTF-8.
                    let run = unsafe { std::str::from_utf8_unchecked(&bytes[run_start..at]) };
                    let run = if upper {
                        run.to_uppercase()
                    } else {
                        run.to_lowercase()
                    };
                    out.extend_from_slice(run.as_bytes());
                    if lone {
                        out.extend_from_slice(&bytes[at..at + 3]);
                        at += 3;
                        run_start = at;
                        continue;
                    }
                    break;
                }
                at += 1;
            }
            out
        }
    };
    if mapped == bytes {
        return same();
    }
    let (units, lone) = super::create::count(&mapped);
    from_canonical(&mapped, units, lone)
}

/// `repeat(n)` for `n >= 0`: `n` copies in one allocation, a high surrogate at the end of one
/// copy joined with a low one at the start of the next; the empty string for 0 or an empty
/// string, the string itself for 1. A result past 2,147,483,647 bytes is `out of memory`,
/// before anything is allocated.
pub(crate) fn repeat(view: StringView, n: usize) -> *mut u8 {
    if n == 0 || view.length() == 0 {
        return empty();
    }
    if n == 1 {
        // SAFETY: the caller holds the string.
        unsafe { retain(view.reference()) };
        return view.reference();
    }
    let bytes = view.bytes();
    let merges = view.has_lone_surrogate() && ends_with_high(bytes) && starts_with_low(bytes);
    let out_of_memory = || panic_without_location(PanicKind::OutOfMemory, "");
    let total = bytes
        .len()
        .checked_mul(n)
        .and_then(|total| total.checked_sub(if merges { 2 * (n - 1) } else { 0 }))
        .unwrap_or_else(out_of_memory);
    if total > prism_object::STRING_MAXIMUM_BYTES {
        out_of_memory();
    }
    let units = view.length() * n;
    // SAFETY: the copies written are exactly `total` bytes.
    unsafe {
        let reference = allocate(total, units, false);
        let text = text_of(reference);
        let mut written = 0;
        let mut pair = [0u8; 4];
        if merges {
            let high = decode(bytes, bytes.len() - 3).0;
            let low = decode(bytes, 0).0;
            encode(
                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00),
                &mut pair,
            );
        }
        for copy in 0..n {
            let mut part = bytes;
            if merges && copy > 0 {
                written -= 3;
                std::ptr::copy_nonoverlapping(pair.as_ptr(), text.add(written), 4);
                written += 4;
                part = &bytes[3..];
            }
            std::ptr::copy_nonoverlapping(part.as_ptr(), text.add(written), part.len());
            written += part.len();
        }
        debug_assert_eq!(written, total);
        if view.has_lone_surrogate()
            && super::create::holds_lone_surrogate(std::slice::from_raw_parts(text, total))
        {
            (*(reference as *mut prism_object::StringContents)).bytes |=
                prism_object::STRING_SURROGATE_BIT;
        }
        write_index(reference);
        reference
    }
}

/// Kotlin's `replace(oldValue, newValue, ignoreCase)`: every occurrence from the start, without
/// overlap, an empty `oldValue` matching before each unit and at the end; the string itself
/// when nothing occurs.
pub(crate) fn replace(
    view: StringView,
    old: StringView,
    new: StringView,
    ignore_case: bool,
) -> *mut u8 {
    let mut occurrence = index_of(view, old, 0, ignore_case);
    if occurrence < 0 {
        // SAFETY: the caller holds the string.
        unsafe { retain(view.reference()) };
        return view.reference();
    }
    let units: Vec<u16> = Units::at_byte(view.bytes(), 0).collect();
    let new_units: Vec<u16> = Units::at_byte(new.bytes(), 0).collect();
    let old_length = old.length();
    let step = old_length.max(1) as i64;
    let mut out: Vec<u16> = Vec::with_capacity(units.len() + new_units.len());
    let mut i = 0usize;
    loop {
        let at = occurrence as usize;
        out.extend_from_slice(&units[i..at]);
        out.extend_from_slice(&new_units);
        i = at + old_length;
        if at >= units.len() {
            break;
        }
        occurrence = index_of(view, old, occurrence as i64 + step, ignore_case);
        if occurrence <= 0 {
            break;
        }
    }
    out.extend_from_slice(&units[i.min(units.len())..]);
    if out.len() > prism_object::STRING_MAXIMUM_BYTES {
        panic_without_location(PanicKind::OutOfMemory, "");
    }
    from_utf16(&out)
}

/// Kotlin's `replace(oldChar, newChar, ignoreCase)`: every unit that matches; the string itself
/// when none does.
pub(crate) fn replace_unit(view: StringView, old: u16, new: u16, ignore_case: bool) -> *mut u8 {
    let units: Vec<u16> = Units::at_byte(view.bytes(), 0).collect();
    if old == new && !ignore_case || !units.iter().any(|u| units_match(*u, old, ignore_case)) {
        // SAFETY: the caller holds the string.
        unsafe { retain(view.reference()) };
        return view.reference();
    }
    let out: Vec<u16> = units
        .iter()
        .map(|u| {
            if units_match(*u, old, ignore_case) {
                new
            } else {
                *u
            }
        })
        .collect();
    from_utf16(&out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::string::object::SharedString;

    fn owned(reference: *mut u8) -> SharedString {
        // SAFETY: every function here gives an owned reference.
        unsafe { SharedString::from_owned(reference) }
    }

    #[test]
    fn numbers_from_text() {
        let _lock = crate::allocation::test_lock();
        for (text, expected) in [
            ("42", Some(42)),
            ("-7", Some(-7)),
            ("+5", Some(5)),
            ("", None),
            ("+", None),
            ("-", None),
            ("4x", None),
            (" 1", None),
            ("2147483647", Some(i32::MAX)),
            ("-2147483648", Some(i32::MIN)),
            ("2147483648", None),
            ("99999999999999999999", None),
            ("٣", Some(3)),
            ("-١٢", Some(-12)),
            ("９٩۹", Some(999)),
            ("٩٪", None),
            ("༩༪", None),
            ("+", None),
            ("-", None),
        ] {
            assert_eq!(to_int(SharedString::new(text).view()), expected, "{}", text);
        }
        for (text, expected) in [
            ("1.5e2", Some(150.0)),
            (" 1 ", Some(1.0)),
            ("1.", Some(1.0)),
            (".5", Some(0.5)),
            ("1e", None),
            ("e1", None),
            (".", None),
            ("-Infinity", Some(f64::NEG_INFINITY)),
            ("inf", None),
            ("nan", None),
            ("2f", Some(2.0)),
            ("0x1p3", Some(8.0)),
            ("0x.8p1", Some(1.0)),
            ("0x1.8p1d", Some(3.0)),
            ("0x1", None),
            ("1_0", None),
        ] {
            assert_eq!(
                to_double(SharedString::new(text).view()),
                expected,
                "{}",
                text
            );
        }
        assert!(to_double(SharedString::new("NaN").view()).unwrap().is_nan());
    }

    #[test]
    fn cases_repeats_and_replacements() {
        let _lock = crate::allocation::test_lock();
        let text = |reference: *mut u8| owned(reference).to_text().into_owned();
        let s = SharedString::new("straße ÉCOLE");
        assert_eq!(text(change_case(s.view(), true)), "STRASSE ÉCOLE");
        assert_eq!(text(change_case(s.view(), false)), "straße école");
        let same = SharedString::new("abc");
        let lowered = owned(change_case(same.view(), false));
        assert_eq!(lowered.reference(), same.reference());
        assert_eq!(text(repeat(SharedString::new("ab").view(), 3)), "ababab");
        let ab = SharedString::new("ab");
        assert_eq!(
            text(replace(
                ab.view(),
                SharedString::new("").view(),
                SharedString::new("-").view(),
                false
            )),
            "-a-b-"
        );
        let aaa = SharedString::new("aaa");
        assert_eq!(
            text(replace(
                aaa.view(),
                SharedString::new("aa").view(),
                SharedString::new("b").view(),
                false
            )),
            "ba"
        );
        assert_eq!(
            text(replace_unit(
                SharedString::new("Tea").view(),
                'T' as u16,
                's' as u16,
                true
            )),
            "sea"
        );
        // A copy that ends high and starts low: the copies meet as pairs.
        let halves = SharedString::from_utf16(&[0xDE80, b'x' as u16, 0xD83D]);
        let repeated = owned(repeat(halves.view(), 3));
        let expected = SharedString::from_utf16(&[
            0xDE80,
            b'x' as u16,
            0xD83D,
            0xDE80,
            b'x' as u16,
            0xD83D,
            0xDE80,
            b'x' as u16,
            0xD83D,
        ]);
        assert_eq!(repeated.view().bytes(), expected.view().bytes());
        assert_eq!(repeated.view().contents(), expected.view().contents());
    }
}
