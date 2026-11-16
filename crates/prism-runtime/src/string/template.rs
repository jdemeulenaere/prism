//! Templates and concatenation (D15 of `strings-as-objects`): one allocation of exactly the
//! result's size, none when the result is empty or is one of the parts.

use super::create::{join, Piece};
use super::entries::{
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
pub(crate) fn int_digits(value: i64, buffer: &mut [u8; 20]) -> usize {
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

/// The text of one scalar part, formatted into the template's own memory: up to 24 bytes, its
/// units, and whether it is a lone surrogate.
#[derive(Clone, Copy)]
struct Scalar {
    bytes: [u8; 24],
    start: usize,
    end: usize,
    units: usize,
    surrogate: bool,
}

impl Scalar {
    const EMPTY: Scalar = Scalar {
        bytes: [0; 24],
        start: 0,
        end: 0,
        units: 0,
        surrogate: false,
    };
}

/// How many parts a template formats on the stack, with no allocation of the runtime's own.
const INLINE_PARTS: usize = 16;

/// A template's value: the texts of `parts` in order (D15). A text part is the address, byte
/// length and unit length of literal text; a string part a reference; a scalar its value, a
/// `Char` its unit. The scalars are formatted into this call's own memory, on the stack for up
/// to 16 parts, so that a template makes one allocation, the result, or none; the result is
/// made by the one joiner.
///
/// # Safety
///
/// Every part must be what its kind says, its text and strings live for the call.
pub(crate) unsafe fn template(parts: &[TemplatePart]) -> *mut u8 {
    if parts.len() <= INLINE_PARTS {
        // Neither array is cleared: each part writes its scalar before it is read, and its
        // piece before the join reads it.
        let mut scalars = [const { std::mem::MaybeUninit::<Scalar>::uninit() }; INLINE_PARTS];
        let mut pieces = [const { std::mem::MaybeUninit::<Piece>::uninit() }; INLINE_PARTS];
        for scalar in &mut scalars[..parts.len()] {
            scalar.write(Scalar::EMPTY);
        }
        for piece in &mut pieces[..parts.len()] {
            piece.write(Piece::EMPTY);
        }
        // SAFETY: the first `parts.len()` elements of each are initialized.
        let scalars = &mut *(&mut scalars[..parts.len()] as *mut [_] as *mut [Scalar]);
        let pieces = &mut *(&mut pieces[..parts.len()] as *mut [_] as *mut [Piece]);
        join_parts(parts, scalars, pieces)
    } else {
        let mut scalars = vec![Scalar::EMPTY; parts.len()];
        let mut pieces = vec![Piece::EMPTY; parts.len()];
        join_parts(parts, &mut scalars, &mut pieces)
    }
}

/// [`template`] over storage of one scalar and one piece per part.
unsafe fn join_parts<'a>(
    parts: &'a [TemplatePart],
    scalars: &'a mut [Scalar],
    pieces: &mut [Piece<'a>],
) -> *mut u8 {
    // A `Double` or `Float` whose text does not fit 24 bytes (none does today) is kept here.
    let mut long: Vec<String> = Vec::new();
    for (part, scalar) in parts.iter().zip(scalars.iter_mut()) {
        let first = part.words[0];
        match part.kind {
            TEMPLATE_INT => {
                let mut buffer = [0u8; 20];
                let start = int_digits(first as i64, &mut buffer);
                let length = 20 - start;
                scalar.bytes[..length].copy_from_slice(&buffer[start..]);
                (scalar.end, scalar.units) = (length, length);
            }
            TEMPLATE_DOUBLE | TEMPLATE_FLOAT => {
                let text = if part.kind == TEMPLATE_DOUBLE {
                    format_double(f64::from_bits(first))
                } else {
                    format_float(f32::from_bits(first as u32))
                };
                if text.len() <= scalar.bytes.len() {
                    scalar.bytes[..text.len()].copy_from_slice(text.as_bytes());
                    (scalar.end, scalar.units) = (text.len(), text.len());
                } else {
                    // Marked by an end past the buffer: the text is the next of `long`.
                    scalar.end = usize::MAX;
                    long.push(text);
                }
            }
            TEMPLATE_CHAR => {
                let (bytes, width, units, surrogate) = super::entries::char_encoding(first as u32);
                scalar.bytes[..4].copy_from_slice(&bytes);
                (scalar.end, scalar.units, scalar.surrogate) = (width, units, surrogate);
            }
            _ => {}
        }
    }
    let scalars: &'a [Scalar] = scalars;
    let mut long = long.iter();
    for ((part, scalar), piece) in parts.iter().zip(scalars).zip(pieces.iter_mut()) {
        let [first, second, third] = part.words;
        *piece = match part.kind {
            TEMPLATE_TEXT => Piece::text(
                std::slice::from_raw_parts(first as usize as *const u8, second as usize),
                third as usize,
            ),
            TEMPLATE_STRING => Piece::of(StringView::of(first as usize as *const u8)),
            TEMPLATE_BOOL => {
                let text = format_bool(first != 0);
                Piece::text(text.as_bytes(), text.len())
            }
            _ if scalar.end == usize::MAX => {
                let text = long.next().expect("a long scalar's text");
                // SAFETY: `long` outlives the join below, which is the pieces' only reader.
                let text: &'a str = &*(text.as_str() as *const str);
                Piece::text(text.as_bytes(), text.len())
            }
            _ => Piece::generalized(
                &scalar.bytes[scalar.start..scalar.end],
                scalar.units,
                scalar.surrogate,
            ),
        };
    }
    join(pieces)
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
