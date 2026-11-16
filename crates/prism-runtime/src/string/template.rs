//! Templates and concatenation (D15 of `strings-as-objects`): one allocation of exactly the
//! result's size, none when the result is empty or is one of the parts.

use super::create::{encode, join, Piece};
use super::legacy::{
    TemplatePart, TEMPLATE_BOOL, TEMPLATE_CHAR, TEMPLATE_DOUBLE, TEMPLATE_FLOAT, TEMPLATE_INT,
    TEMPLATE_STRING, TEMPLATE_TEXT,
};
use super::object::StringView;
use crate::double::{format_double, format_float};
use crate::output::format_bool;

/// `a + b`.
pub(crate) fn concatenate(a: StringView, b: StringView) -> *mut u8 {
    join(&[Piece::of(a), Piece::of(b)])
}

/// The decimal digits of `value`, with its sign, at the end of `buffer`; where they start.
fn int_digits(value: i64, buffer: &mut [u8; 20]) -> usize {
    let mut magnitude = value.unsigned_abs();
    let mut start = buffer.len();
    loop {
        start -= 1;
        buffer[start] = b'0' + (magnitude % 10) as u8;
        magnitude /= 10;
        if magnitude == 0 {
            break;
        }
    }
    if value < 0 {
        start -= 1;
        buffer[start] = b'-';
    }
    start
}

/// A template's value: the texts of `parts` in order (D15). A text part is the address, byte
/// length and unit length of literal text; a string part a reference; a scalar its value, a
/// `Char` its unit. The scalars are formatted into this call's own memory, which is not a
/// program allocation; the result is made by the one joiner.
///
/// # Safety
///
/// Every part must be what its kind says, its text and strings live for the call.
pub(crate) unsafe fn template(parts: &[TemplatePart]) -> *mut u8 {
    // The formatted scalars, kept until the join: digits and booleans in fixed buffers, the
    // numbers with fractions in strings.
    let mut digits: Vec<([u8; 20], usize)> = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    let mut units: Vec<[u8; 4]> = Vec::new();
    for part in parts {
        let [first, _, _] = part.words;
        match part.kind {
            TEMPLATE_INT => {
                let mut buffer = [0u8; 20];
                let start = int_digits(first as i64, &mut buffer);
                digits.push((buffer, start));
            }
            TEMPLATE_DOUBLE => texts.push(format_double(f64::from_bits(first))),
            TEMPLATE_FLOAT => texts.push(format_float(f32::from_bits(first as u32))),
            TEMPLATE_CHAR => {
                let mut buffer = [0u8; 4];
                encode(first as u16 as u32, &mut buffer);
                units.push(buffer);
            }
            _ => {}
        }
    }
    let (mut next_digits, mut next_text, mut next_unit) = (0, 0, 0);
    let mut pieces: Vec<Piece> = Vec::with_capacity(parts.len());
    for part in parts {
        let [first, second, third] = part.words;
        let piece = match part.kind {
            TEMPLATE_TEXT => Piece::text(
                std::slice::from_raw_parts(first as usize as *const u8, second as usize),
                third as usize,
            ),
            TEMPLATE_STRING => Piece::of(StringView::of(first as usize as *const u8)),
            TEMPLATE_INT => {
                let (buffer, start) = &digits[next_digits];
                next_digits += 1;
                Piece::text(&buffer[*start..], 20 - start)
            }
            TEMPLATE_DOUBLE | TEMPLATE_FLOAT => {
                let text = &texts[next_text];
                next_text += 1;
                Piece::text(text.as_bytes(), text.len())
            }
            TEMPLATE_BOOL => {
                let text = format_bool(first != 0);
                Piece::text(text.as_bytes(), text.len())
            }
            _ => {
                let unit = first as u16;
                let bytes = &units[next_unit];
                next_unit += 1;
                let width = super::create::unit_width(unit);
                Piece::generalized(&bytes[..width], 1, (0xD800..0xE000).contains(&unit))
            }
        };
        pieces.push(piece);
    }
    join(&pieces)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::allocation::{allocation_statistics, start_tracking, test_lock};
    use crate::string::object::SharedString;

    fn part(kind: u64, words: [u64; 3]) -> TemplatePart {
        TemplatePart { kind, words }
    }

    /// The allocations of templates: none for an empty result, none for a result that is one
    /// string part, one for anything else, and a pair from two halves.
    #[test]
    fn templates_allocate_once_or_not_at_all() {
        let _lock = test_lock();
        start_tracking(true);
        let made = SharedString::new("made at run time");
        let empty = SharedString::new("");
        let before = allocation_statistics().allocations_made;
        unsafe {
            let parts = [
                part(TEMPLATE_STRING, [empty.reference() as u64, 0, 0]),
                part(TEMPLATE_TEXT, [b"".as_ptr() as u64, 0, 0]),
            ];
            let result = SharedString::from_owned(template(&parts));
            assert_eq!(result.view().length(), 0);
            assert_eq!(allocation_statistics().allocations_made, before);
            let parts = [
                part(TEMPLATE_STRING, [empty.reference() as u64, 0, 0]),
                part(TEMPLATE_STRING, [made.reference() as u64, 0, 0]),
                part(TEMPLATE_STRING, [empty.reference() as u64, 0, 0]),
            ];
            let same = SharedString::from_owned(template(&parts));
            assert_eq!(same.reference(), made.reference());
            assert_eq!(allocation_statistics().allocations_made, before);
            let text = b"Count: ";
            let parts = [
                part(TEMPLATE_TEXT, [text.as_ptr() as u64, 7, 7]),
                part(TEMPLATE_INT, [7, 0, 0]),
                part(TEMPLATE_CHAR, [0xE9, 0, 0]),
                part(TEMPLATE_DOUBLE, [1.5f64.to_bits(), 0, 0]),
                part(TEMPLATE_BOOL, [1, 0, 0]),
            ];
            let joined = SharedString::from_owned(template(&parts));
            assert_eq!(joined.to_text(), "Count: 7é1.5true");
            assert_eq!(allocation_statistics().allocations_made, before + 1);
            let parts = [
                part(TEMPLATE_CHAR, [0xD83D, 0, 0]),
                part(TEMPLATE_STRING, [empty.reference() as u64, 0, 0]),
                part(TEMPLATE_CHAR, [0xDE80, 0, 0]),
            ];
            let pair = SharedString::from_owned(template(&parts));
            assert_eq!(pair.to_text(), "🚀");
            assert!(!pair.view().has_lone_surrogate());
            assert_eq!(allocation_statistics().allocations_made, before + 2);
        }
        drop(made);
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }
}
