//! Comparing and searching strings (D5 and D8 of `strings-as-objects`), with Kotlin's results
//! on the JVM: `==` over the units (the bytes, the encoding being canonical), `compareTo` by
//! unit, `hashCode()` over the units, `regionMatches`, `indexOf` and `lastIndexOf`.

use super::index::{locate, Units};
use super::object::StringView;
use prism_object::{STRING_INDEX_LOW_HALF, STRING_STRIDE};

/// `a == b`: the same object, or the same two words and the same bytes.
#[inline]
pub(crate) fn equals(a: StringView, b: StringView) -> bool {
    a.reference() == b.reference() || (a.contents() == b.contents() && a.bytes() == b.bytes())
}

/// The descriptor's equality entry: `==` of the strings `left` and `right` refer to.
pub(crate) unsafe extern "C" fn equals_entry(left: *const u8, right: *const u8) -> u8 {
    u8::from(equals(StringView::of(left), StringView::of(right)))
}

/// Kotlin's `hashCode()`: `h = 31 * h + unit` over the units, wrapping at 32 bits.
pub(crate) fn hash(view: StringView) -> i32 {
    let mut h = 0i32;
    if view.is_ascii() {
        for byte in view.bytes() {
            h = h.wrapping_mul(31).wrapping_add(*byte as i32);
        }
    } else {
        for unit in Units::at_byte(view.bytes(), 0) {
            h = h.wrapping_mul(31).wrapping_add(unit as i32);
        }
    }
    h
}

/// The descriptor's hash entry.
pub(crate) unsafe extern "C" fn hash_entry(value: *const u8) -> i32 {
    hash(StringView::of(value))
}

/// `a.compareTo(b)`, the JVM's: the difference of the first two units that differ, else of the
/// lengths. Byte order is scalar order, which is not unit order between a scalar above U+FFFF
/// and one from U+E000 to U+FFFF, so at the first byte that differs the walk steps back to the
/// scalar that holds it and compares units from there.
pub(crate) fn compare(a: StringView, b: StringView) -> i32 {
    if a.reference() == b.reference() {
        return 0;
    }
    let (x, y) = (a.bytes(), b.bytes());
    let common = x.len().min(y.len());
    let Some(first) = (0..common).find(|&i| x[i] != y[i]) else {
        return a.length() as i32 - b.length() as i32;
    };
    // The bytes before `first` are equal, so a scalar starts at the same place in both.
    let mut start = first;
    while start > 0 && x[start] & 0xC0 == 0x80 {
        start -= 1;
    }
    let mut left = Units::at_byte(x, start);
    let mut right = Units::at_byte(y, start);
    loop {
        match (left.next(), right.next()) {
            (Some(l), Some(r)) if l == r => continue,
            (Some(l), Some(r)) => return l as i32 - r as i32,
            _ => return a.length() as i32 - b.length() as i32,
        }
    }
}

/// The one-unit case mappings of Kotlin's `Char.uppercaseChar()` and `lowercaseChar()`: the
/// mapping of the scalar when it is one unit, else the unit itself. A surrogate maps to itself.
fn upper_unit(unit: u16) -> u16 {
    one_unit(unit, char::to_uppercase)
}

fn lower_unit(unit: u16) -> u16 {
    one_unit(unit, char::to_lowercase)
}

fn one_unit<I: Iterator<Item = char>>(unit: u16, map: fn(char) -> I) -> u16 {
    let Some(c) = char::from_u32(unit as u32) else {
        return unit;
    };
    let mut mapped = map(c);
    match (mapped.next(), mapped.next()) {
        (Some(m), None) if (m as u32) < 0x10000 => m as u16,
        _ => unit,
    }
}

/// Kotlin's `Char.equals(other, ignoreCase = true)`.
#[inline]
pub(crate) fn units_match(a: u16, b: u16, ignore_case: bool) -> bool {
    if a == b {
        return true;
    }
    if !ignore_case {
        return false;
    }
    let (ua, ub) = (upper_unit(a), upper_unit(b));
    ua == ub || lower_unit(ua) == lower_unit(ub)
}

/// The JVM's `regionMatches(ignoreCase, thisOffset, other, otherOffset, length)`: `false` when
/// either region is outside its string, else whether their units match.
pub(crate) fn region_matches(
    a: StringView,
    a_offset: i64,
    b: StringView,
    b_offset: i64,
    length: i64,
    ignore_case: bool,
) -> bool {
    if a_offset < 0
        || b_offset < 0
        || a_offset > a.length() as i64 - length
        || b_offset > b.length() as i64 - length
    {
        return false;
    }
    if length <= 0 {
        return true;
    }
    let length = length as usize;
    let (a_offset, b_offset) = (a_offset as usize, b_offset as usize);
    if a.is_ascii() && b.is_ascii() && !ignore_case {
        return a.bytes()[a_offset..a_offset + length] == b.bytes()[b_offset..b_offset + length];
    }
    if !ignore_case {
        return Units::from(a, a_offset)
            .zip(Units::from(b, b_offset))
            .take(length)
            .all(|(x, y)| x == y);
    }
    regions_match_ignoring_case(
        Units::from(a, a_offset).take(length),
        Units::from(b, b_offset).take(length),
    )
}

/// The JVM's `regionMatches(true, ...)` over two regions of equal length (`StringUTF16`'s
/// `compareToCIImpl`): units that match ignoring case match; two units that do not are compared
/// again as the scalars they belong to, a surrogate joined with the unit before it or after it
/// inside its region, so that `"𐐨"` matches `"𐐀"` although their high halves are equal and
/// their low halves are no letters.
fn regions_match_ignoring_case(a: impl Iterator<Item = u16>, b: impl Iterator<Item = u16>) -> bool {
    let (mut a, mut b) = (a.peekable(), b.peekable());
    let (mut before_a, mut before_b) = (None, None);
    while let (Some(x), Some(y)) = (a.next(), b.next()) {
        if units_match(x, y, true) {
            before_a = Some(x);
            before_b = Some(y);
            continue;
        }
        let (scalar_x, pair_x) = scalar_including(x, before_a, a.peek().copied());
        let (scalar_y, pair_y) = scalar_including(y, before_b, b.peek().copied());
        if !scalars_match_ignoring_case(scalar_x, scalar_y) {
            return false;
        }
        before_a = if pair_x { a.next() } else { Some(x) };
        before_b = if pair_y { b.next() } else { Some(y) };
    }
    true
}

/// The JVM's `codePointIncluding`: the scalar `unit` belongs to, joined with `before` when it
/// is a low surrogate after a high one, or with `after` when it is a high surrogate before a
/// low one (then also `true`, the unit after it taken); else the unit itself.
fn scalar_including(unit: u16, before: Option<u16>, after: Option<u16>) -> (u32, bool) {
    let join = |high: u16, low: u16| {
        0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(low) - 0xDC00)
    };
    match unit {
        0xDC00..=0xDFFF => match before {
            Some(high @ 0xD800..=0xDBFF) => (join(high, unit), false),
            _ => (u32::from(unit), false),
        },
        0xD800..=0xDBFF => match after {
            Some(low @ 0xDC00..=0xDFFF) => (join(unit, low), true),
            _ => (u32::from(unit), false),
        },
        _ => (u32::from(unit), false),
    }
}

/// The JVM's `compareCodePointCI(a, b) == 0`: equal upper cases, or equal lower cases of the
/// upper cases, each mapping kept only when it is one scalar.
fn scalars_match_ignoring_case(a: u32, b: u32) -> bool {
    fn one_scalar<I: Iterator<Item = char>>(code: u32, map: fn(char) -> I) -> u32 {
        let Some(c) = char::from_u32(code) else {
            return code;
        };
        let mut mapped = map(c);
        match (mapped.next(), mapped.next()) {
            (Some(m), None) => m as u32,
            _ => code,
        }
    }
    if a == b {
        return true;
    }
    let (upper_a, upper_b) = (
        one_scalar(a, char::to_uppercase),
        one_scalar(b, char::to_uppercase),
    );
    upper_a == upper_b
        || one_scalar(upper_a, char::to_lowercase) == one_scalar(upper_b, char::to_lowercase)
}

/// The unit offset of the scalar starting at byte `byte` of `view`, through its index.
pub(crate) fn unit_of_byte(view: StringView, byte: usize) -> usize {
    if view.is_ascii() {
        return byte;
    }
    let index = view.index();
    // The last entry at or before `byte`.
    let k = index.partition_point(|entry| ((entry & !STRING_INDEX_LOW_HALF) as usize) <= byte);
    let (mut at, mut unit) = match k {
        0 => (0usize, 0usize),
        k => {
            let entry = index[k - 1];
            let low = entry & STRING_INDEX_LOW_HALF != 0;
            (
                (entry & !STRING_INDEX_LOW_HALF) as usize,
                k * STRING_STRIDE as usize - usize::from(low),
            )
        }
    };
    let bytes = view.bytes();
    while at < byte {
        let lead = bytes[at];
        if lead & 0xC0 != 0x80 {
            unit += 1 + usize::from(lead >= 0xF0);
        }
        at += 1;
    }
    unit
}

/// Whether a byte search finds exactly the unit matches of `needle`: unless it starts with a
/// low surrogate or ends with a high one, which can match half of a pair of the text.
fn byte_search_is_exact(needle: StringView) -> bool {
    let bytes = needle.bytes();
    !(needle.has_lone_surrogate()
        && (super::create::starts_with_low(bytes) || super::create::ends_with_high(bytes)))
}

/// The JVM's `indexOf(needle, start)` (Kotlin's `indexOf` without `ignoreCase`): `start` below
/// 0 is 0; at or past the length, the length for an empty needle and -1 otherwise.
pub(crate) fn index_of(text: StringView, needle: StringView, start: i64, ignore_case: bool) -> i32 {
    let length = text.length() as i64;
    if ignore_case {
        // Kotlin's own loop: every index from `start` (at least 0) to the length, inclusive.
        let mut index = start.max(0);
        while index <= length {
            if region_matches(needle, 0, text, index, needle.length() as i64, true) {
                return index as i32;
            }
            index += 1;
        }
        return -1;
    }
    if start >= length {
        return if needle.length() == 0 {
            length as i32
        } else {
            -1
        };
    }
    let start = start.max(0) as usize;
    if needle.length() == 0 {
        return start as i32;
    }
    if !byte_search_is_exact(needle) {
        return unit_search(text, needle, start, false);
    }
    let (from, low) = locate(text, start);
    // A start on a low half: the pair's scalar cannot begin a match, which starts at a lead.
    let from = if low { from + 4 } else { from };
    let haystack = &text.bytes()[from..];
    let pattern = needle.bytes();
    match find(haystack, pattern) {
        Some(offset) => unit_of_byte(text, from + offset) as i32,
        None => -1,
    }
}

/// The JVM's `lastIndexOf(needle, start)`: from `start` capped at `length - needle.length`,
/// backwards; -1 below 0; an empty needle is found at the start.
pub(crate) fn last_index_of(
    text: StringView,
    needle: StringView,
    start: i64,
    ignore_case: bool,
) -> i32 {
    let length = text.length() as i64;
    let needle_length = needle.length() as i64;
    let mut index = if ignore_case {
        // Kotlin's own loop: from `start` capped at the last index, down to 0.
        start.min(length - 1)
    } else {
        start.min(length - needle_length)
    };
    while index >= 0 {
        if region_matches(text, index, needle, 0, needle_length, ignore_case) {
            return index as i32;
        }
        index -= 1;
    }
    -1
}

/// A search over units, for needles a byte search cannot find exactly.
fn unit_search(text: StringView, needle: StringView, start: usize, ignore_case: bool) -> i32 {
    let length = text.length();
    let needle_length = needle.length();
    let mut index = start;
    while index + needle_length <= length {
        if region_matches(
            text,
            index as i64,
            needle,
            0,
            needle_length as i64,
            ignore_case,
        ) {
            return index as i32;
        }
        index += 1;
    }
    -1
}

/// The first offset of `pattern` in `haystack`, which is not empty.
fn find(haystack: &[u8], pattern: &[u8]) -> Option<usize> {
    let first = pattern[0];
    let last_start = haystack.len().checked_sub(pattern.len())?;
    let mut at = 0;
    while at <= last_start {
        let offset = haystack[at..=last_start].iter().position(|b| *b == first)?;
        at += offset;
        if &haystack[at..at + pattern.len()] == pattern {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// The JVM's `indexOf(unit, start)`, and Kotlin's `indexOfAny` with `ignoreCase`: the first
/// index at or after `start` (at least 0) whose unit matches, or -1.
pub(crate) fn index_of_unit(text: StringView, unit: u16, start: i64, ignore_case: bool) -> i32 {
    let length = text.length() as i64;
    if start >= length {
        return -1;
    }
    let start = start.max(0) as usize;
    if !ignore_case && !(0xD800..0xE000).contains(&unit) {
        let mut buffer = [0u8; 4];
        let width = super::create::encode(unit as u32, &mut buffer);
        let (from, low) = locate(text, start);
        let from = if low { from + 4 } else { from };
        return match find(&text.bytes()[from..], &buffer[..width]) {
            Some(offset) => unit_of_byte(text, from + offset) as i32,
            None => -1,
        };
    }
    Units::from(text, start)
        .position(|u| units_match(u, unit, ignore_case))
        .map_or(-1, |offset| (start + offset) as i32)
}

/// The JVM's `lastIndexOf(unit, start)`: the last index at or before `start` (at most the
/// last index) whose unit matches, or -1.
pub(crate) fn last_index_of_unit(
    text: StringView,
    unit: u16,
    start: i64,
    ignore_case: bool,
) -> i32 {
    let mut index = start.min(text.length() as i64 - 1);
    while index >= 0 {
        if units_match(
            super::index::unit_at(text, index as usize),
            unit,
            ignore_case,
        ) {
            return index as i32;
        }
        index -= 1;
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::string::create::tests::Texts;
    use crate::string::object::SharedString;

    /// The references, over `Vec<u16>`, written apart from the runtime.
    fn reference_compare(a: &[u16], b: &[u16]) -> i32 {
        for (x, y) in a.iter().zip(b) {
            if x != y {
                return *x as i32 - *y as i32;
            }
        }
        a.len() as i32 - b.len() as i32
    }

    fn reference_index_of(a: &[u16], b: &[u16], start: i64) -> i32 {
        let length = a.len() as i64;
        if start >= length {
            return if b.is_empty() { length as i32 } else { -1 };
        }
        let start = start.max(0) as usize;
        (start..=a.len().saturating_sub(b.len()))
            .find(|&i| i + b.len() <= a.len() && a[i..i + b.len()] == *b)
            .map_or(-1, |i| i as i32)
    }

    fn reference_last_index_of(a: &[u16], b: &[u16], start: i64) -> i32 {
        let mut index = start.min(a.len() as i64 - b.len() as i64);
        while index >= 0 {
            let i = index as usize;
            if a[i..i + b.len()] == *b {
                return i as i32;
            }
            index -= 1;
        }
        -1
    }

    /// Order, hash, search and regions against the references, over generated texts and the
    /// cases where byte order is not unit order.
    #[test]
    fn comparisons_agree_with_the_units() {
        let _lock = crate::allocation::test_lock();
        let mut texts = Texts::new(5);
        let mut cases: Vec<Vec<u16>> = vec![
            vec![0xD83D, 0xDE80],
            vec![0xFFFF],
            vec![0xE000],
            vec![0xD83D],
            vec![0xD83D, b'x' as u16],
            vec![0xDE80],
        ];
        for length in [0, 1, 2, 3, 5, 8, 20, 70, 130]
            .into_iter()
            .filter(|n| crate::string::tests::kept_under_miri(*n))
        {
            for mix in 0..3 {
                cases.push(texts.text(length, mix));
            }
        }
        // Prefixes and near copies, so that searches find something.
        for i in 0..cases.len() {
            let c = cases[i].clone();
            if c.len() > 2 {
                cases.push(c[1..c.len() - 1].to_vec());
                cases.push(c[..c.len() / 2].to_vec());
            }
        }
        let strings: Vec<SharedString> =
            cases.iter().map(|u| SharedString::from_utf16(u)).collect();
        for (a, sa) in cases.iter().zip(&strings) {
            let h = a
                .iter()
                .fold(0i32, |h, u| h.wrapping_mul(31).wrapping_add(*u as i32));
            assert_eq!(hash(sa.view()), h);
            for (b, sb) in cases.iter().zip(&strings) {
                let (va, vb) = (sa.view(), sb.view());
                assert_eq!(compare(va, vb), reference_compare(a, b), "{:?} {:?}", a, b);
                assert_eq!(equals(va, vb), a == b);
                for start in [-1, 0, 1, 2, 63, 64, 65, 200] {
                    assert_eq!(
                        index_of(va, vb, start, false),
                        reference_index_of(a, b, start),
                        "{:?} in {:?} from {}",
                        b,
                        a,
                        start
                    );
                    assert_eq!(
                        last_index_of(va, vb, start, false),
                        reference_last_index_of(a, b, start),
                        "{:?} in {:?} from {}",
                        b,
                        a,
                        start
                    );
                }
                if let Some(unit) = b.first() {
                    for start in [-1, 0, 1, 3, 64, 130] {
                        let expected = if start >= a.len() as i64 {
                            -1
                        } else {
                            let s = start.max(0) as usize;
                            a[s..]
                                .iter()
                                .position(|u| u == unit)
                                .map_or(-1, |p| (s + p) as i32)
                        };
                        assert_eq!(index_of_unit(va, *unit, start, false), expected);
                        let mut last = start.min(a.len() as i64 - 1);
                        while last >= 0 && a[last as usize] != *unit {
                            last -= 1;
                        }
                        assert_eq!(
                            last_index_of_unit(va, *unit, start, false),
                            last.max(-1) as i32
                        );
                    }
                }
                for (ao, bo, n) in [(0, 0, 1), (1, 0, 2), (0, 1, 3), (2, 2, 0), (0, 0, 70)] {
                    let expected =
                        ao + n <= a.len() && bo + n <= b.len() && a[ao..ao + n] == b[bo..bo + n];
                    assert_eq!(
                        region_matches(va, ao as i64, vb, bo as i64, n as i64, false),
                        expected
                    );
                }
            }
        }
    }

    #[test]
    fn ignoring_case() {
        let _lock = crate::allocation::test_lock();
        let a = SharedString::new("Hello.KT straße");
        let b = SharedString::new("hello.kt STRASSE");
        assert!(region_matches(a.view(), 0, b.view(), 0, 8, true));
        assert!(!region_matches(a.view(), 0, b.view(), 0, 8, false));
        assert_eq!(
            index_of(a.view(), SharedString::new("kt").view(), 0, true),
            6
        );
        assert_eq!(index_of_unit(a.view(), 'K' as u16, 0, true), 6);
        assert_eq!(
            index_of(a.view(), SharedString::new("").view(), 99, true),
            -1
        );
        assert_eq!(
            index_of(a.view(), SharedString::new("").view(), 99, false),
            15
        );
        // Scalars outside the basic plane, as the JVM compares them (the high halves of DESERET
        // SMALL LETTER LONG I and its capital are equal; the low halves are no letters).
        let small = SharedString::new("x\u{10428}y");
        let capital = SharedString::new("X\u{10400}Y");
        assert!(region_matches(small.view(), 0, capital.view(), 0, 4, true));
        assert!(region_matches(small.view(), 1, capital.view(), 1, 2, true));
        // A region that holds only the low halves, or only the high ones, compares units.
        assert!(!region_matches(small.view(), 2, capital.view(), 2, 1, true));
        assert!(region_matches(small.view(), 1, capital.view(), 1, 1, true));
        assert_eq!(index_of(small.view(), capital.view(), 0, true), 0);
        assert_eq!(
            index_of(small.view(), SharedString::new("\u{10400}").view(), 0, true),
            1
        );
        assert_eq!(
            last_index_of(
                small.view(),
                SharedString::new("\u{10400}y").view(),
                9,
                true
            ),
            1
        );
        // A pair against a lone high half followed by another unit does not match.
        let lone = SharedString::from_utf16(&[0x58, 0xD801, 0x59, 0x59]);
        assert!(!region_matches(small.view(), 0, lone.view(), 0, 4, true));
    }
}
