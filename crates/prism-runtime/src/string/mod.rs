//! Strings (D17 of `strings-as-objects`), one concern per file.
//!
//! A string is one word: a reference to an immutable object of the runtime's one `String`
//! descriptor ([`object`]), with Kotlin's UTF-16 semantics over generalized UTF-8 text.
//! [`create`] makes strings and keeps their encoding canonical, [`index`] finds positions,
//! [`compare`] compares and searches, [`convert`] converts, [`template`] joins.
//!
//! Until the backend is moved to the string object (task group 3 of `strings-as-objects`), the
//! four-word `PrismString` of `runtime-strings-and-drops` lives in [`legacy`], and generated
//! code calls its functions.

// Task group 2 builds the string object beside the four-word string, which generated code
// still uses: what group 3 calls is unused until then.
#![allow(dead_code)]

pub(crate) mod compare;
pub(crate) mod convert;
pub(crate) mod create;
pub(crate) mod index;
mod legacy;
pub(crate) mod object;
pub(crate) mod template;

pub use legacy::*;
pub use object::{prism_rt_string_descriptor, SharedString, StringView};

/// The runtime table's `string_from_utf8` (D19): a new string of the `length` bytes at
/// `bytes`, counted once. Text that is not valid UTF-8 has U+FFFD for each invalid sequence.
///
/// # Safety
///
/// `bytes` must point at `length` readable bytes, or `length` must be 0.
pub(crate) unsafe extern "C" fn table_string_from_utf8(bytes: *const u8, length: usize) -> *mut u8 {
    let bytes = if length == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(bytes, length)
    };
    match std::str::from_utf8(bytes) {
        Ok(text) => create::from_utf8(text.as_bytes()),
        Err(_) => create::from_utf8(String::from_utf8_lossy(bytes).as_bytes()),
    }
}

/// The runtime table's `string_from_utf16`: a new string of the `length` units at `units`,
/// pairs joined and lone surrogates kept.
///
/// # Safety
///
/// `units` must point at `length` readable units, or `length` must be 0.
pub(crate) unsafe extern "C" fn table_string_from_utf16(
    units: *const u16,
    length: usize,
) -> *mut u8 {
    let units = if length == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(units, length)
    };
    create::from_utf16(units)
}

/// The runtime table's `string_utf8`: the address of the text of `string` and its byte length
/// through `length`, when it holds no lone surrogate; null, with `length` untouched, otherwise.
/// The text is valid and unchanged for as long as the caller holds a reference to the string.
///
/// # Safety
///
/// `string` must refer to a live string the caller holds, and `length` be writable.
pub(crate) unsafe extern "C" fn table_string_utf8(
    string: *const u8,
    length: *mut usize,
) -> *const u8 {
    let view = StringView::of(string);
    match view.as_str() {
        Some(text) => {
            *length = text.len();
            text.as_ptr()
        }
        None => std::ptr::null(),
    }
}

/// The runtime table's `string_to_utf8`: copies the text of `string`, with U+FFFD for each lone
/// surrogate, which keeps its byte length, into the `capacity` bytes at `buffer`, as much as
/// fits; gives the text's byte length.
///
/// # Safety
///
/// `string` must refer to a live string, and `buffer` point at `capacity` writable bytes.
pub(crate) unsafe extern "C" fn table_string_to_utf8(
    string: *const u8,
    buffer: *mut u8,
    capacity: usize,
) -> usize {
    let view = StringView::of(string);
    let text = view.to_text();
    let copied = text.len().min(capacity);
    std::ptr::copy_nonoverlapping(text.as_ptr(), buffer, copied);
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::allocation::{allocation_statistics, start_tracking, test_lock};

    /// Whether a length of a generated text is kept in a run under Miri, which is some
    /// thousand times slower: the boundaries of the index and a few others.
    pub(crate) fn kept_under_miri(length: usize) -> bool {
        !cfg!(miri) || matches!(length, 0..=3 | 8 | 63..=66 | 70 | 129)
    }

    /// strings: "A string made from UTF-8 and lent back".
    #[test]
    fn a_string_made_from_utf8_and_lent_back() {
        let _lock = test_lock();
        start_tracking(true);
        let table = unsafe { &*crate::object::prism_rt_runtime_table() };
        assert_eq!(table.version, 2);
        let text = "héllo 🚀";
        unsafe {
            let string = (table.string_from_utf8)(text.as_ptr(), text.len());
            let mut length = 0usize;
            let lent = (table.string_utf8)(string, &mut length);
            assert!(!lent.is_null());
            assert_eq!(std::slice::from_raw_parts(lent, length), text.as_bytes());
            assert_eq!(StringView::of(string).length(), 8);
            (table.release)(string);
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }

    /// strings: "A string with a lone surrogate is not lent".
    #[test]
    fn a_string_with_a_lone_surrogate_is_not_lent() {
        let _lock = test_lock();
        start_tracking(true);
        let table = unsafe { &*crate::object::prism_rt_runtime_table() };
        unsafe {
            let lone = (table.string_from_utf16)([0x61u16, 0xD83D].as_ptr(), 2);
            let mut length = 99usize;
            assert!((table.string_utf8)(lone, &mut length).is_null());
            assert_eq!(length, 99);
            let mut buffer = [0u8; 8];
            let written = (table.string_to_utf8)(lone, buffer.as_mut_ptr(), buffer.len());
            assert_eq!(written, 4);
            assert_eq!(&buffer[..4], "a\u{FFFD}".as_bytes());
            let pair = (table.string_from_utf16)([0xD83Du16, 0xDE80].as_ptr(), 2);
            let lent = (table.string_utf8)(pair, &mut length);
            assert_eq!(std::slice::from_raw_parts(lent, length), "🚀".as_bytes());
            (table.release)(lone);
            (table.release)(pair);
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }

    /// code-generation: "Strings of every size are freed with their size": every byte length
    /// from 0 to 300, ASCII and not, with and without a lone surrogate, by each creation path,
    /// made and released under the allocation check with its quarantine.
    #[test]
    fn strings_of_every_size_are_freed_with_their_size() {
        let _lock = test_lock();
        start_tracking(true);
        let mut texts = create::tests::Texts::new(3);
        for length in (0..=300usize).filter(|n| tests::kept_under_miri(*n)) {
            for mix in 0..3 {
                let units = texts.text(length, mix);
                let a = SharedString::from_utf16(&units);
                let lossy = String::from_utf16_lossy(&units);
                let b = SharedString::new(&lossy);
                let c =
                    unsafe { SharedString::from_owned(template::concatenate(a.view(), b.view())) };
                let d = unsafe {
                    SharedString::from_owned(index::substring(
                        c.view(),
                        1.min(c.view().length()),
                        c.view().length(),
                    ))
                };
                let e = unsafe { SharedString::from_owned(convert::repeat(a.view(), 2)) };
                let f = unsafe { SharedString::from_owned(convert::change_case(b.view(), true)) };
                for s in [&a, &b, &c, &d, &e, &f] {
                    let contents = s.view().contents();
                    let size = prism_object::string_contents_size(contents.bytes, contents.length);
                    assert!(size >= 8 + s.view().byte_length());
                }
            }
        }
        assert_eq!(allocation_statistics().live_allocations, 0);
        start_tracking(false);
    }
}
