//! Making strings (D3, D4 and D8 of `strings-as-objects`): the count of units, the index, and
//! the one joiner every operation that puts texts together uses, which keeps the encoding
//! canonical (a high surrogate followed by a low one is written as their four-byte scalar).

use super::index::advance;
use super::object::{allocate, empty, index_of, retain, text_of, StringView};
use prism_object::{STRING_INDEX_LOW_HALF, STRING_STRIDE};

/// The scalar value or lone surrogate whose generalized UTF-8 starts at `at`, and its width in
/// bytes.
#[inline(always)]
pub(crate) fn decode(bytes: &[u8], at: usize) -> (u32, usize) {
    let lead = bytes[at] as u32;
    if lead < 0x80 {
        (lead, 1)
    } else if lead < 0xE0 {
        (((lead & 0x1F) << 6) | (bytes[at + 1] as u32 & 0x3F), 2)
    } else if lead < 0xF0 {
        (
            ((lead & 0x0F) << 12)
                | ((bytes[at + 1] as u32 & 0x3F) << 6)
                | (bytes[at + 2] as u32 & 0x3F),
            3,
        )
    } else {
        (
            ((lead & 0x07) << 18)
                | ((bytes[at + 1] as u32 & 0x3F) << 12)
                | ((bytes[at + 2] as u32 & 0x3F) << 6)
                | (bytes[at + 3] as u32 & 0x3F),
            4,
        )
    }
}

/// Writes the generalized UTF-8 of `code` (a scalar value or a surrogate) to `out`, giving its
/// width.
#[inline(always)]
pub(crate) fn encode(code: u32, out: &mut [u8; 4]) -> usize {
    if code < 0x80 {
        out[0] = code as u8;
        1
    } else if code < 0x800 {
        out[0] = 0xC0 | (code >> 6) as u8;
        out[1] = 0x80 | (code & 0x3F) as u8;
        2
    } else if code < 0x10000 {
        out[0] = 0xE0 | (code >> 12) as u8;
        out[1] = 0x80 | ((code >> 6) & 0x3F) as u8;
        out[2] = 0x80 | (code & 0x3F) as u8;
        3
    } else {
        out[0] = 0xF0 | (code >> 18) as u8;
        out[1] = 0x80 | ((code >> 12) & 0x3F) as u8;
        out[2] = 0x80 | ((code >> 6) & 0x3F) as u8;
        out[3] = 0x80 | (code & 0x3F) as u8;
        4
    }
}

/// The byte length of the generalized UTF-8 of the unit `unit` on its own.
#[inline(always)]
pub(crate) fn unit_width(unit: u16) -> usize {
    match unit {
        0..=0x7F => 1,
        0x80..=0x7FF => 2,
        _ => 3,
    }
}

/// Whether a surrogate's three bytes start at `at`: `ED A0..BF`.
#[inline(always)]
fn surrogate_at(bytes: &[u8], at: usize) -> bool {
    bytes[at] == 0xED && bytes[at + 1] >= 0xA0
}

/// Whether `bytes` ends with a lone high surrogate.
#[inline(always)]
pub(crate) fn ends_with_high(bytes: &[u8]) -> bool {
    let n = bytes.len();
    n >= 3 && bytes[n - 3] == 0xED && (0xA0..=0xAF).contains(&bytes[n - 2])
}

/// Whether `bytes` starts with a lone low surrogate.
#[inline(always)]
pub(crate) fn starts_with_low(bytes: &[u8]) -> bool {
    bytes.len() >= 3 && bytes[0] == 0xED && (0xB0..=0xBF).contains(&bytes[1])
}

/// Whether the generalized UTF-8 `bytes` holds a lone surrogate. The byte `ED` is always the
/// lead of a three-byte sequence, never a continuation.
pub(crate) fn holds_lone_surrogate(bytes: &[u8]) -> bool {
    let mut at = 0;
    while let Some(offset) = memchr(0xED, &bytes[at..]) {
        let position = at + offset;
        if position + 1 < bytes.len() && bytes[position + 1] >= 0xA0 {
            return true;
        }
        at = position + 1;
    }
    false
}

fn memchr(byte: u8, bytes: &[u8]) -> Option<usize> {
    bytes.iter().position(|b| *b == byte)
}

/// The number of UTF-16 units of the canonical generalized UTF-8 `bytes`, and whether it holds
/// a lone surrogate: one unit per lead byte, two for a four-byte lead (D3).
pub(crate) fn count(bytes: &[u8]) -> (usize, bool) {
    let mut units = 0usize;
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for chunk in chunks {
        units += super::index::units_led(u64::from_le_bytes(*chunk));
    }
    for byte in remainder {
        units += usize::from(byte & 0xC0 != 0x80) + usize::from(*byte >= 0xF0);
    }
    let lone = units != bytes.len() && holds_lone_surrogate(bytes);
    (units, lone)
}

/// Writes the index of the string `reference`, whose text is written, when it has one (D4).
///
/// # Safety
///
/// `reference` must be a string being made, its words and text written.
pub(crate) unsafe fn write_index(reference: *mut u8) {
    let view = StringView::of(reference);
    let contents = view.contents();
    let count = prism_object::string_index_count(contents.bytes, contents.length);
    if count == 0 {
        return;
    }
    let bytes = view.bytes();
    let index = index_of(reference);
    let (mut byte, mut unit) = (0usize, 0usize);
    for k in 1..=count {
        let target = k * STRING_STRIDE as usize;
        (byte, unit) = advance(bytes, byte, unit, target);
        let entry = byte as u32
            | if target > unit {
                STRING_INDEX_LOW_HALF
            } else {
                0
            };
        index.add(k - 1).write(entry);
    }
}

/// The contents of the string object of the literal `text`, as the backend lays it out after
/// the header of a static object (D7): the two words, the bytes, zero padding to a multiple of
/// 4, and the index the runtime would write, so that a literal and a string made at run time
/// from the same text cannot differ.
pub fn literal_contents(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let (units, _) = count(bytes);
    assert!(
        bytes.len() <= prism_object::STRING_MAXIMUM_BYTES,
        "a literal of more than 2 GiB"
    );
    let contents = prism_object::StringContents {
        bytes: bytes.len() as u32,
        length: units as u32,
    };
    let size = prism_object::string_contents_size(contents.bytes, contents.length);
    let mut out = vec![0u8; size];
    out[0..4].copy_from_slice(&contents.bytes.to_le_bytes());
    out[4..8].copy_from_slice(&contents.length.to_le_bytes());
    out[8..8 + bytes.len()].copy_from_slice(bytes);
    let count = prism_object::string_index_count(contents.bytes, contents.length);
    let at = prism_object::string_index_offset(contents.bytes);
    let (mut byte, mut unit) = (0usize, 0usize);
    for k in 1..=count {
        let target = k * STRING_STRIDE as usize;
        (byte, unit) = advance(bytes, byte, unit, target);
        let entry = byte as u32
            | if target > unit {
                STRING_INDEX_LOW_HALF
            } else {
                0
            };
        out[at + 4 * (k - 1)..at + 4 * k].copy_from_slice(&entry.to_le_bytes());
    }
    out
}

/// A new string of the canonical generalized UTF-8 `bytes`, of `units` units: the empty
/// string, which allocates nothing, when it is empty.
pub(crate) fn from_canonical(bytes: &[u8], units: usize, lone: bool) -> *mut u8 {
    if bytes.is_empty() {
        return empty();
    }
    if bytes.len() == 1 {
        return super::object::ASCII[bytes[0] as usize].share();
    }
    // SAFETY: the text and the index are written before the reference is given out.
    unsafe {
        let reference = allocate(bytes.len(), units, lone);
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), text_of(reference), bytes.len());
        write_index(reference);
        reference
    }
}

/// A new string from valid UTF-8, counted once.
pub fn from_utf8(bytes: &[u8]) -> *mut u8 {
    debug_assert!(std::str::from_utf8(bytes).is_ok());
    let (units, _) = count(bytes);
    from_canonical(bytes, units, false)
}

/// A new string from UTF-16 units: a high surrogate followed by a low one is the scalar they
/// encode, and any other surrogate is kept as a lone one.
pub fn from_utf16(units: &[u16]) -> *mut u8 {
    let mut text = Vec::with_capacity(units.len());
    let mut lone = false;
    let mut at = 0;
    let mut buffer = [0u8; 4];
    while at < units.len() {
        let unit = units[at] as u32;
        let code = if (0xD800..0xDC00).contains(&unit)
            && at + 1 < units.len()
            && (0xDC00..0xE000).contains(&(units[at + 1] as u32))
        {
            at += 1;
            0x10000 + ((unit - 0xD800) << 10) + (units[at] as u32 - 0xDC00)
        } else {
            lone |= (0xD800..0xE000).contains(&unit);
            unit
        };
        at += 1;
        let width = encode(code, &mut buffer);
        text.extend_from_slice(&buffer[..width]);
    }
    from_canonical(&text, units.len(), lone)
}

/// The text of the generalized UTF-8 `bytes` with U+FFFD for each lone surrogate, which has
/// the same byte length.
pub(crate) fn replace_lone_surrogates(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == 0xED && at + 1 < bytes.len() && surrogate_at(bytes, at) {
            out.extend_from_slice("\u{FFFD}".as_bytes());
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    // SAFETY: every lone surrogate was replaced, and the rest is UTF-8.
    unsafe { String::from_utf8_unchecked(out) }
}

/// One part of a text being joined: canonical generalized UTF-8, its units, whether it may
/// hold a lone surrogate, and the string it is whole, if it is one, which a join of one part
/// shares instead of copying.
#[derive(Clone, Copy)]
pub(crate) struct Piece<'a> {
    pub bytes: &'a [u8],
    pub units: usize,
    pub surrogates: bool,
    pub whole: *mut u8,
}

impl<'a> Piece<'a> {
    /// An empty piece, which a join skips.
    pub(crate) const EMPTY: Piece<'static> = Piece {
        bytes: &[],
        units: 0,
        surrogates: false,
        whole: std::ptr::null_mut(),
    };

    /// The whole of the string `view`.
    pub(crate) fn of(view: StringView<'a>) -> Piece<'a> {
        Piece {
            bytes: view.bytes(),
            units: view.length(),
            surrogates: view.has_lone_surrogate(),
            whole: view.reference(),
        }
    }

    /// Text that holds no lone surrogate (a literal's text run, a number's digits).
    pub(crate) fn text(bytes: &'a [u8], units: usize) -> Piece<'a> {
        Piece {
            bytes,
            units,
            surrogates: false,
            whole: std::ptr::null_mut(),
        }
    }

    /// A part that may hold lone surrogates, which is no whole string.
    pub(crate) fn generalized(bytes: &'a [u8], units: usize, surrogates: bool) -> Piece<'a> {
        Piece {
            bytes,
            units,
            surrogates,
            whole: std::ptr::null_mut(),
        }
    }
}

/// The exact byte length and the unit length of the join of `pieces` (D15): two bytes fewer
/// for each place where a high surrogate meets a low one. A total past what a `usize` holds is
/// `out of memory`.
fn measure(pieces: &[Piece]) -> (usize, usize) {
    let out_of_memory =
        || crate::panic::panic_without_location(crate::panic::PanicKind::OutOfMemory, "");
    let (mut bytes, mut units) = (0usize, 0usize);
    let mut previous: Option<&Piece> = None;
    for piece in pieces {
        if piece.bytes.is_empty() {
            continue;
        }
        if let Some(previous) = previous {
            if previous.surrogates
                && piece.surrogates
                && ends_with_high(previous.bytes)
                && starts_with_low(piece.bytes)
            {
                bytes -= 2;
            }
        }
        bytes = bytes
            .checked_add(piece.bytes.len())
            .unwrap_or_else(out_of_memory);
        units = units.checked_add(piece.units).unwrap_or_else(out_of_memory);
        previous = Some(piece);
    }
    (bytes, units)
}

/// The string of `pieces` joined, in one allocation of exactly its size (D15): the empty
/// string when every piece is empty, the one piece that is not, shared, when it is a whole
/// string, and a high surrogate at the end of a piece joined with a low one at the start of the
/// next into their scalar (D8). A text of more than 2,147,483,647 bytes is `out of memory`.
pub(crate) fn join(pieces: &[Piece]) -> *mut u8 {
    let mut nonempty = pieces.iter().filter(|piece| !piece.bytes.is_empty());
    match (nonempty.next(), nonempty.next()) {
        (None, _) => return empty(),
        (Some(only), None) if !only.whole.is_null() => {
            // SAFETY: a whole piece is a live string its caller holds.
            unsafe { retain(only.whole) };
            return only.whole;
        }
        _ => {}
    }
    let (byte_length, units) = measure(pieces);
    let surrogates = pieces.iter().any(|piece| piece.surrogates);
    if byte_length == 1 {
        let byte = pieces
            .iter()
            .find(|piece| !piece.bytes.is_empty())
            .unwrap()
            .bytes[0];
        return super::object::ASCII[byte as usize].share();
    }
    // SAFETY: the text written below is exactly `byte_length` bytes, as measured; the words
    // are corrected for the surrogate bit before the index and before anyone reads them.
    unsafe {
        let reference = allocate(byte_length, units, false);
        let text = text_of(reference);
        let mut written = 0usize;
        let mut previous: Option<&Piece> = None;
        for piece in pieces {
            if piece.bytes.is_empty() {
                continue;
            }
            let mut bytes = piece.bytes;
            if let Some(previous) = previous {
                if previous.surrogates
                    && piece.surrogates
                    && ends_with_high(previous.bytes)
                    && starts_with_low(bytes)
                {
                    let high = decode(previous.bytes, previous.bytes.len() - 3).0;
                    let low = decode(bytes, 0).0;
                    let scalar = 0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00);
                    let mut buffer = [0u8; 4];
                    encode(scalar, &mut buffer);
                    written -= 3;
                    std::ptr::copy_nonoverlapping(buffer.as_ptr(), text.add(written), 4);
                    written += 4;
                    bytes = &bytes[3..];
                }
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), text.add(written), bytes.len());
            written += bytes.len();
            previous = Some(piece);
        }
        debug_assert_eq!(written, byte_length);
        if surrogates && holds_lone_surrogate(std::slice::from_raw_parts(text, byte_length)) {
            let contents = reference as *mut prism_object::StringContents;
            (*contents).bytes |= prism_object::STRING_SURROGATE_BIT;
        }
        write_index(reference);
        reference
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::string::object::SharedString;

    /// A generator of texts mixing one- to four-byte scalars and lone surrogates, as UTF-16.
    pub(crate) struct Texts(u64);

    impl Texts {
        pub(crate) fn new(seed: u64) -> Texts {
            Texts(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
        }

        pub(crate) fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        /// One unit or pair, of a kind chosen by `mix` (0: ASCII only; 1: Latin; 2: any).
        pub(crate) fn push(&mut self, units: &mut Vec<u16>, mix: u32) {
            let roll = self.next() % 100;
            match (mix, roll) {
                (0, _) | (_, 0..=49) => units.push((0x20 + self.next() % 0x5F) as u16),
                (1, _) | (_, 50..=64) => units.push((0xA0 + self.next() % 0x700) as u16),
                (_, 65..=79) => units.push((0x3040 + self.next() % 0x5000) as u16),
                (_, 80..=93) => {
                    let scalar = 0x10000 + (self.next() % 0xFFFFF) as u32;
                    let mut pair = [0u16; 2];
                    char::from_u32(scalar).unwrap().encode_utf16(&mut pair);
                    units.extend_from_slice(&pair);
                }
                _ => units.push((0xD800 + self.next() % 0x800) as u16),
            }
        }

        pub(crate) fn text(&mut self, length: usize, mix: u32) -> Vec<u16> {
            let mut units = Vec::new();
            while units.len() < length {
                self.push(&mut units, mix);
            }
            units
        }
    }

    /// The canonical generalized UTF-8 of `units`, written scalar by scalar: the reference the
    /// runtime's bytes are compared with.
    pub(crate) fn reference_bytes(units: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();
        for item in char::decode_utf16(units.iter().copied()) {
            let code = match item {
                Ok(c) => c as u32,
                Err(error) => error.unpaired_surrogate() as u32,
            };
            let mut buffer = [0u8; 4];
            let width = encode(code, &mut buffer);
            out.extend_from_slice(&buffer[..width]);
        }
        out
    }

    /// The reference index of `units`: for every 64th unit, the byte offset of its scalar and
    /// whether it is a low half.
    pub(crate) fn reference_index(units: &[u16]) -> Vec<u32> {
        let bytes = reference_bytes(units);
        if bytes.len() == units.len() || units.len() <= 64 {
            return Vec::new();
        }
        let mut starts = Vec::new(); // (unit, byte) of each scalar
        let (mut unit, mut byte) = (0usize, 0usize);
        for item in char::decode_utf16(units.iter().copied()) {
            let (width_units, width_bytes) = match item {
                Ok(c) => (c.len_utf16(), c.len_utf8()),
                Err(_) => (1, 3),
            };
            starts.push((unit, byte, width_units));
            unit += width_units;
            byte += width_bytes;
        }
        let mut index = Vec::new();
        for k in 1..=(units.len() - 1) / 64 {
            let target = 64 * k;
            let (u, b, _) = *starts.iter().rev().find(|(u, _, _)| *u <= target).unwrap();
            index.push(b as u32 | if target > u { STRING_INDEX_LOW_HALF } else { 0 });
        }
        index
    }

    /// Every creation path against the references: length, bytes, surrogate bit and index,
    /// over generated texts and pairs placed at every offset around the strides.
    #[test]
    fn creation_agrees_with_the_references() {
        let _lock = crate::allocation::test_lock();
        let mut texts = Texts::new(7);
        let mut cases: Vec<Vec<u16>> = Vec::new();
        for length in (0..140)
            .chain([200, 300, 1000])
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
            let mut units: Vec<u16> = vec![b'a' as u16; offset];
            units.extend_from_slice(&[0xD83D, 0xDE80]);
            units.extend(std::iter::repeat_n(0xE9, 70));
            cases.push(units.clone());
            units[offset] = 0xD83D; // a lone high surrogate before a letter
            units[offset + 1] = b'x' as u16;
            cases.push(units);
        }
        for units in &cases {
            let made = SharedString::from_utf16(units);
            let view = made.view();
            assert_eq!(view.length(), units.len());
            assert_eq!(view.bytes(), reference_bytes(units).as_slice());
            let lone = char::decode_utf16(units.iter().copied()).any(|item| item.is_err());
            assert_eq!(view.has_lone_surrogate(), lone, "{:?}", units);
            assert_eq!(
                view.index(),
                reference_index(units).as_slice(),
                "{:?}",
                units
            );
            if !lone {
                let text = String::from_utf16(units).unwrap();
                let again = SharedString::new(&text);
                assert_eq!(again.view().bytes(), text.as_bytes());
                assert_eq!(again.view().length(), units.len());
                assert_eq!(again.view().index(), view.index());
            } else {
                assert_eq!(
                    view.to_text(),
                    String::from_utf16_lossy(units),
                    "{:?}",
                    units
                );
            }
        }
    }

    /// A literal's contents are the bytes of the same string made at run time.
    #[test]
    fn a_literal_is_laid_out_as_the_runtime_makes_it() {
        let _lock = crate::allocation::test_lock();
        let texts = [
            String::new(),
            "hi".to_string(),
            "\u{e9}".repeat(200),
            "a\u{1F680}".repeat(70),
            "\u{65E5}".repeat(65),
        ];
        for text in &texts {
            let made = SharedString::new(text);
            let contents = literal_contents(text);
            let view = made.view();
            let words = view.contents();
            let size = prism_object::string_contents_size(words.bytes, words.length);
            // SAFETY: the string's contents span `size` bytes from its reference.
            let runtime = unsafe { std::slice::from_raw_parts(view.reference(), size) };
            assert_eq!(contents, runtime, "{}", text);
        }
    }

    /// Two halves of a pair joined, across empty pieces, give the one scalar.
    #[test]
    fn halves_that_meet_become_a_pair() {
        let _lock = crate::allocation::test_lock();
        let high = SharedString::from_utf16(&[0xD83D]);
        let low = SharedString::from_utf16(&[0xDE80]);
        let none = SharedString::new("");
        let joined = unsafe {
            SharedString::from_owned(join(&[
                Piece::of(high.view()),
                Piece::of(none.view()),
                Piece::of(low.view()),
            ]))
        };
        assert_eq!(joined.view().bytes(), "🚀".as_bytes());
        assert!(!joined.view().has_lone_surrogate());
        assert_eq!(joined.view().length(), 2);
        // Low then high stay two lone surrogates.
        let other = unsafe {
            SharedString::from_owned(join(&[Piece::of(low.view()), Piece::of(high.view())]))
        };
        assert_eq!(other.view().byte_length(), 6);
        assert!(other.view().has_lone_surrogate());
    }
}
