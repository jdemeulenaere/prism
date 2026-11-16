//! The string entry points generated code calls (D17 of `strings-as-objects`).
//!
//! A string is passed and returned as its reference, in a register. A string an entry is given
//! is borrowed for the call, the caller keeping its reference; a string an entry returns is
//! owned by the caller, counted once. `Int`s are 32 bits; an index arrives as the 64-bit
//! word generated code sign-extends it to.

use super::object::StringView;
use crate::panic::PanicKind;

/// One part of a string template, as generated code lays out the table it passes to
/// [`prism_rt_string_template`]: a kind word and three payload words, 32 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TemplatePart {
    /// One of the `TEMPLATE_*` kinds.
    pub kind: u64,
    /// For [`TEMPLATE_TEXT`], the address, byte length and UTF-16 length of literal text; for
    /// [`TEMPLATE_STRING`], a string reference; for a scalar, its value in the first word (an
    /// integer sign-extended, the bits of a `Double` or a `Float`, 0 or 1 for a `Bool`, a
    /// `Char`'s unit).
    pub words: [u64; 3],
}

/// Literal text: address, byte length, UTF-16 length.
pub const TEMPLATE_TEXT: u64 = 0;
/// A string, by its reference.
pub const TEMPLATE_STRING: u64 = 1;
/// An integer: `Byte`, `Short`, `Int` or `Long`.
pub const TEMPLATE_INT: u64 = 2;
/// A `Double`, by its bits.
pub const TEMPLATE_DOUBLE: u64 = 3;
/// A `Bool`, 0 or 1.
pub const TEMPLATE_BOOL: u64 = 4;
/// A `Char`, by its unit.
pub const TEMPLATE_CHAR: u64 = 5;
/// A `Float`, by its bits in the low half of the word.
pub const TEMPLATE_FLOAT: u64 = 6;

/// `left + right`: the other operand, shared, when one is empty; else one new string.
///
/// # Safety
///
/// `left` and `right` must refer to live strings.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_concatenate(left: *const u8, right: *const u8) -> *mut u8 {
    super::template::concatenate(StringView::of(left), StringView::of(right))
}

/// `left == right`: 1 when the two strings hold the same units.
///
/// # Safety
///
/// `left` and `right` must refer to live strings.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_equals(left: *const u8, right: *const u8) -> u8 {
    u8::from(super::compare::equals(
        StringView::of(left),
        StringView::of(right),
    ))
}

/// [`prism_rt_string_equals`] of the strings two places hold: the equality glue of `String`,
/// and the equality entry of a slot that keeps a string.
///
/// # Safety
///
/// `left` and `right` must hold references to live strings.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_equals_at(left: *const u8, right: *const u8) -> u8 {
    prism_rt_string_equals(*(left as *const *const u8), *(right as *const *const u8))
}

/// `left.compareTo(right)` of the strings two places hold (the library's `&String` parameters,
/// D17): the difference of the first two units that differ, else of the lengths.
///
/// # Safety
///
/// `left` and `right` must hold references to live strings.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_compare(
    left: *const *const u8,
    right: *const *const u8,
) -> i32 {
    super::compare::compare(StringView::of(*left), StringView::of(*right))
}

/// `text.hashCode()` of the string a place holds: Kotlin's hash over the units.
///
/// # Safety
///
/// `text` must hold a reference to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_hash(text: *const *const u8) -> i32 {
    super::compare::hash(StringView::of(*text))
}

/// `string[index]`: the UTF-16 unit at `index`, read in O(1) from ASCII text and through the
/// index otherwise (D4). An index outside `0..<length` is the runtime error "string index <i>
/// out of range for length <n>" at the location record `location`, the indexing expression's:
/// raised as the entry's last action with errors raised (D9 of `error-unwinding`), fatal
/// otherwise.
///
/// # Safety
///
/// `string` must refer to a live string, and `location` point at a location record of
/// generated code.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_character(
    string: *const u8,
    index: i64,
    location: *const prism_object::Location,
) -> u32 {
    crate::unwind::raise_on_error(string_character(string, index, location))
}

/// The unit of [`prism_rt_string_character`], or the error of an index out of range; it holds
/// nothing when it returns the error.
///
/// # Safety
///
/// As for [`prism_rt_string_character`].
unsafe fn string_character(
    string: *const u8,
    index: i64,
    location: *const prism_object::Location,
) -> Result<u32, crate::errors::ErrorWord> {
    let view = StringView::of(string);
    let length = view.length();
    match usize::try_from(index).ok().filter(|index| *index < length) {
        Some(index) => Ok(u32::from(super::index::unit_at(view, index))),
        None if crate::errors::enabled() => Err(crate::errors::raise_string_index(
            index,
            length as i64,
            location,
        )),
        None => crate::panic::panic_at_caller(
            PanicKind::StringIndexOutOfRange,
            &format!("{} out of range for length {}", index, length),
            location,
        ),
    }
}

/// `print` of a `String`: its text, with U+FFFD for each lone surrogate.
///
/// # Safety
///
/// `string` must refer to a live string.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_print_string(string: *const u8) {
    crate::output::append(StringView::of(string).to_text().as_bytes());
}

/// `toString()` of an `Int`.
#[no_mangle]
pub extern "C" fn prism_rt_int_to_string(value: i32) -> *mut u8 {
    super::convert::int_text(i64::from(value))
}

/// `toString()` of a `Long`.
#[no_mangle]
pub extern "C" fn prism_rt_long_to_string(value: i64) -> *mut u8 {
    super::convert::int_text(value)
}

/// `toString()` of a `Float`.
#[no_mangle]
pub extern "C" fn prism_rt_float_to_string(value: f32) -> *mut u8 {
    super::convert::float_text(value)
}

/// `toString()` of a `Double`.
#[no_mangle]
pub extern "C" fn prism_rt_double_to_string(value: f64) -> *mut u8 {
    super::convert::double_text(value)
}

/// `toString()` of a `Bool`, a byte holding 0 or 1: a static string.
#[no_mangle]
pub extern "C" fn prism_rt_bool_to_string(value: u8) -> *mut u8 {
    super::convert::bool_text(value != 0)
}

/// `toString()` of a `Char`: the string of its one unit.
#[no_mangle]
pub extern "C" fn prism_rt_char_to_string(value: u32) -> *mut u8 {
    char_string(value)
}

/// The string of a `Char` word: one unit, or, for a scalar above U+FFFF that a character
/// literal still writes until the lexer takes one unit (task group 6), its two units.
pub(crate) fn char_string(value: u32) -> *mut u8 {
    match u16::try_from(value) {
        Ok(unit) => super::convert::char_text(unit),
        Err(_) => {
            let character = char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER);
            let mut buffer = [0u8; 4];
            super::create::from_utf8(character.encode_utf8(&mut buffer).as_bytes())
        }
    }
}

/// A string template's value (D15): the texts of the `count` parts at `parts`, in one string
/// of exactly their size; none allocated when it is empty or one string part is all of it.
///
/// # Safety
///
/// `parts` must point at `count` parts whose text parts point at their bytes and whose string
/// parts refer to live strings.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_string_template(
    parts: *const TemplatePart,
    count: usize,
) -> *mut u8 {
    let parts = if count == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(parts, count)
    };
    super::template::template(parts)
}

/// The generalized UTF-8 of a template's `Char` part: its bytes, their number, its units and
/// whether it is a lone surrogate. A scalar above U+FFFF, which a character literal still
/// writes until task group 6, is its four bytes and two units.
pub(crate) fn char_encoding(value: u32) -> ([u8; 4], usize, usize, bool) {
    let mut buffer = [0u8; 4];
    if value > 0xFFFF {
        let character = char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER);
        let width = character.encode_utf8(&mut buffer).len();
        return (buffer, width, character.len_utf16(), false);
    }
    let width = super::create::encode(value, &mut buffer);
    (buffer, width, 1, (0xD800..0xE000).contains(&value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::allocation::{allocation_statistics, start_tracking, test_lock};
    use crate::string::object::SharedString;

    /// execution: "Characters beyond ASCII", in units, and the text of every kind of scalar.
    #[test]
    fn characters_and_texts() {
        let _lock = test_lock();
        start_tracking(true);
        let text = SharedString::new("aé🚀b");
        static SITE: prism_object::Location = prism_object::Location::new("main.prism", 1, 1);
        // SAFETY: the string is live and the location a static record.
        let at = |i| unsafe { prism_rt_string_character(text.reference(), i, &SITE) };
        assert_eq!(
            (at(0), at(1), at(2), at(3), at(4)),
            (97, 0xE9, 0xD83D, 0xDE80, 98)
        );
        let owned = |reference| unsafe { SharedString::from_owned(reference) };
        assert_eq!(owned(prism_rt_int_to_string(-12)).to_text(), "-12");
        assert_eq!(
            owned(prism_rt_long_to_string(1 << 40)).to_text(),
            "1099511627776"
        );
        assert_eq!(owned(prism_rt_double_to_string(1.5)).to_text(), "1.5");
        assert_eq!(owned(prism_rt_bool_to_string(1)).to_text(), "true");
        assert_eq!(owned(prism_rt_char_to_string(0xE9)).to_text(), "é");
        assert_eq!(owned(prism_rt_char_to_string(0xD800)).to_text(), "\u{FFFD}");
        // An ASCII character's string and a boolean's are static: nothing allocated.
        let before = allocation_statistics().allocations_made;
        drop(owned(prism_rt_char_to_string(b'x' as u32)));
        drop(owned(prism_rt_bool_to_string(0)));
        assert_eq!(allocation_statistics().allocations_made, before);
        drop(text);
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }
}
