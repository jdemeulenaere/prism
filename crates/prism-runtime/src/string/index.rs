//! Positions in a string (D4 and D8 of `strings-as-objects`): from a UTF-16 unit to the byte
//! of the scalar that holds it and back, `s[i]` and `substring`.
//!
//! A position in ASCII text is its byte offset. In other text the walk starts from the index
//! entry at or before the unit (or from the start, for text of at most 64 units) and goes
//! forward at most 63 units, eight bytes at a time: a word's units are its lead bytes plus its
//! four-byte leads. The last bytes of the text are read one at a time, so the walk never reads
//! past the text.

use super::create::{decode, encode, holds_lone_surrogate, Piece};
use super::object::{empty, retain, StringView};
use prism_object::{STRING_INDEX_LOW_HALF, STRING_STRIDE};

const HIGH_BITS: u64 = 0x8080_8080_8080_8080;

/// The number of UTF-16 units whose lead byte is in the eight bytes of `word`: one per byte
/// that is not a continuation (`10xxxxxx`), and one more per four-byte lead (`11110xxx`).
#[inline(always)]
pub(crate) fn units_led(word: u64) -> usize {
    if word & HIGH_BITS == 0 {
        return 8;
    }
    let continuation = word & HIGH_BITS & !(word << 1);
    let four = word & (word << 1) & (word << 2) & (word << 3) & HIGH_BITS;
    8 - continuation.count_ones() as usize + four.count_ones() as usize
}

/// The byte offset and the first unit of the scalar that holds unit `target`, walking forward
/// from the scalar at byte `byte`, which starts at unit `unit` <= `target`. `target` must be
/// below the text's length.
#[inline]
pub(crate) fn advance(
    bytes: &[u8],
    mut byte: usize,
    mut unit: usize,
    target: usize,
) -> (usize, usize) {
    // Whole words whose units all come before the target. After one, `byte` may be inside a
    // scalar whose lead was counted; the byte walk below skips its continuation bytes.
    while byte + 8 <= bytes.len() {
        let word = u64::from_le_bytes(bytes[byte..byte + 8].try_into().unwrap());
        let units = units_led(word);
        if unit + units > target {
            break;
        }
        byte += 8;
        unit += units;
    }
    loop {
        let lead = bytes[byte];
        if lead & 0xC0 == 0x80 {
            byte += 1;
            continue;
        }
        let width = 1 + usize::from(lead >= 0xF0);
        if unit + width > target {
            return (byte, unit);
        }
        unit += width;
        byte += 1;
    }
}

/// Where unit `unit` of `view` is: the byte offset of the scalar that holds it, and whether the
/// unit is that scalar's low half. Unit `length` is the end of the text.
#[inline]
pub(crate) fn locate(view: StringView, unit: usize) -> (usize, bool) {
    if view.is_ascii() {
        return (unit, false);
    }
    if unit >= view.length() {
        return (view.byte_length(), false);
    }
    let bytes = view.bytes();
    let index = view.index();
    let stride = STRING_STRIDE as usize;
    let (start_byte, start_unit) = match unit / stride {
        0 => (0, 0),
        k => {
            // `unit < length`, so `k <= (length - 1) / 64`, the number of entries.
            let entry = index[k - 1];
            let low = entry & STRING_INDEX_LOW_HALF != 0;
            (
                (entry & !STRING_INDEX_LOW_HALF) as usize,
                k * stride - usize::from(low),
            )
        }
    };
    let (byte, first) = advance(bytes, start_byte, start_unit, unit);
    (byte, unit > first)
}

/// The unit at `unit` of `view`, which must be below its length.
#[inline]
pub(crate) fn unit_at(view: StringView, unit: usize) -> u16 {
    if view.is_ascii() {
        return view.bytes()[unit] as u16;
    }
    let (byte, low) = locate(view, unit);
    let (code, _) = decode(view.bytes(), byte);
    if code < 0x10000 {
        code as u16
    } else if low {
        (0xDC00 + ((code - 0x10000) & 0x3FF)) as u16
    } else {
        (0xD800 + ((code - 0x10000) >> 10)) as u16
    }
}

/// The UTF-16 units of `view` from unit `start`, one at a time.
pub(crate) struct Units<'a> {
    bytes: &'a [u8],
    byte: usize,
    pending_low: Option<u16>,
}

impl<'a> Units<'a> {
    /// The units of `view` from unit `start`, which must be at most its length.
    pub(crate) fn from(view: StringView<'a>, start: usize) -> Units<'a> {
        let (byte, low) = locate(view, start);
        let mut units = Units {
            bytes: view.bytes(),
            byte,
            pending_low: None,
        };
        if low {
            let (code, width) = decode(units.bytes, byte);
            units.pending_low = Some((0xDC00 + ((code - 0x10000) & 0x3FF)) as u16);
            units.byte += width;
        }
        units
    }

    /// The units from the scalar at byte `byte`.
    pub(crate) fn at_byte(bytes: &'a [u8], byte: usize) -> Units<'a> {
        Units {
            bytes,
            byte,
            pending_low: None,
        }
    }
}

impl Iterator for Units<'_> {
    type Item = u16;

    #[inline]
    fn next(&mut self) -> Option<u16> {
        if let Some(low) = self.pending_low.take() {
            return Some(low);
        }
        if self.byte >= self.bytes.len() {
            return None;
        }
        let (code, width) = decode(self.bytes, self.byte);
        self.byte += width;
        if code < 0x10000 {
            Some(code as u16)
        } else {
            self.pending_low = Some((0xDC00 + ((code - 0x10000) & 0x3FF)) as u16);
            Some((0xD800 + ((code - 0x10000) >> 10)) as u16)
        }
    }
}

/// The three bytes of the lone surrogate `unit`.
fn surrogate_bytes(unit: u16) -> [u8; 3] {
    let mut buffer = [0u8; 4];
    encode(unit as u32, &mut buffer);
    [buffer[0], buffer[1], buffer[2]]
}

/// `view.substring(start, end)`, for `0 <= start <= end <= length`: the units from `start` to
/// `end`, the string itself when that is all of it, the empty string when it is empty, and
/// otherwise one new object. A cut through a pair leaves a lone surrogate on that side.
pub(crate) fn substring(view: StringView, start: usize, end: usize) -> *mut u8 {
    debug_assert!(start <= end && end <= view.length());
    if start == end {
        return empty();
    }
    if start == 0 && end == view.length() {
        // SAFETY: the caller holds the string.
        unsafe { retain(view.reference()) };
        return view.reference();
    }
    let bytes = view.bytes();
    if view.is_ascii() {
        return super::create::from_canonical(&bytes[start..end], end - start, false);
    }
    let (start_byte, start_low) = locate(view, start);
    let (end_byte, end_low) = locate(view, end);
    // A start on a low half: the low surrogate alone, then the text after its scalar.
    let (prefix, middle_start) = if start_low {
        let (code, width) = decode(bytes, start_byte);
        (
            Some(surrogate_bytes(
                (0xDC00 + ((code - 0x10000) & 0x3FF)) as u16,
            )),
            start_byte + width,
        )
    } else {
        (None, start_byte)
    };
    // An end on a low half: the text up to its scalar, then the high surrogate alone.
    let suffix = if end_low {
        let (code, _) = decode(bytes, end_byte);
        Some(surrogate_bytes((0xD800 + ((code - 0x10000) >> 10)) as u16))
    } else {
        None
    };
    let middle_end = end_byte.max(middle_start);
    let middle = &bytes[middle_start..middle_end];
    let middle_lone = view.has_lone_surrogate() && holds_lone_surrogate(middle);
    let units = end - start;
    let pieces = [
        Piece::generalized(
            prefix.as_ref().map_or(&[][..], |p| &p[..]),
            usize::from(start_low),
            start_low,
        ),
        Piece::generalized(
            middle,
            units - usize::from(start_low) - usize::from(end_low),
            middle_lone,
        ),
        Piece::generalized(
            suffix.as_ref().map_or(&[][..], |s| &s[..]),
            usize::from(end_low),
            end_low,
        ),
    ];
    // The pieces cannot merge: a prefix is a low surrogate, a suffix a high one, and the
    // middle is canonical text of the string. (Two lone halves of different pairs, the end of
    // one and the start of the next, are a low then a high surrogate, which stay apart.)
    super::create::join(&pieces)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::string::create::tests::Texts;
    use crate::string::object::SharedString;

    fn view(string: &SharedString) -> StringView<'_> {
        string.view()
    }

    /// Every index of generated texts, forward, backward and at random, against the units, and
    /// every range of the texts up to 140 units.
    #[test]
    fn every_position_agrees_with_the_units() {
        let _lock = crate::allocation::test_lock();
        let mut texts = Texts::new(11);
        let mut cases: Vec<Vec<u16>> = Vec::new();
        for length in (0..=140)
            .chain([191, 192, 193, 255, 256, 257, 700])
            .filter(|n| crate::string::tests::kept_under_miri(*n))
        {
            for mix in 0..3 {
                cases.push(texts.text(length, mix));
            }
        }
        for offset in (60..=68)
            .chain(124..=132)
            .filter(|n| !cfg!(miri) || [63, 64, 128].contains(n))
        {
            let mut units: Vec<u16> = vec![0xE9; offset];
            units.extend_from_slice(&[0xD83D, 0xDE80, 0xD83D]);
            units.extend(std::iter::repeat_n(b'z' as u16, 80));
            cases.push(units);
        }
        for units in &cases {
            let string = SharedString::from_utf16(units);
            let v = view(&string);
            for (i, unit) in units.iter().enumerate() {
                assert_eq!(unit_at(v, i), *unit, "{} of {:?}", i, units);
            }
            for i in (0..units.len()).rev() {
                assert_eq!(unit_at(v, i), units[i]);
            }
            for _ in 0..units.len() {
                let i = (texts.next() as usize) % units.len().max(1);
                if i < units.len() {
                    assert_eq!(unit_at(v, i), units[i]);
                }
            }
            for start in 0..=units.len() {
                let collected: Vec<u16> = Units::from(v, start).collect();
                assert_eq!(collected, &units[start..]);
            }
            if units.len() <= 140 {
                for start in 0..=units.len() {
                    for end in start..=units.len() {
                        let part = unsafe { SharedString::from_owned(substring(v, start, end)) };
                        let expected = SharedString::from_utf16(&units[start..end]);
                        assert_eq!(part.view().bytes(), expected.view().bytes());
                        assert_eq!(part.view().contents(), expected.view().contents());
                        assert_eq!(part.view().index(), expected.view().index());
                    }
                }
            }
        }
    }

    /// The word count of units agrees with the byte count.
    #[test]
    fn units_led_counts_leads() {
        let _lock = crate::allocation::test_lock();
        let text = "aé日🚀b".as_bytes();
        let mut padded = [b'x'; 16];
        padded[..text.len()].copy_from_slice(text);
        let word = u64::from_le_bytes(padded[..8].try_into().unwrap());
        // a, é, 日 (bytes 3..6), and the first two bytes of 🚀 (a four-byte lead: two units).
        assert_eq!(units_led(word), 1 + 1 + 1 + 2);
    }
}
