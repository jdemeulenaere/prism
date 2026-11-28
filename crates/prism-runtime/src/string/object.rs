//! The string object (D2, D7 and D19 of `strings-as-objects`): its view, its descriptor, its
//! allocation and the runtime's static strings.
//!
//! A string is a reference to an immutable object of the runtime's one `String` descriptor,
//! whose contents are a [`StringContents`] (the byte length with the surrogate bit, and the
//! length in UTF-16 units), the text in generalized UTF-8, and the index of long text that is
//! not ASCII. Nothing in an object changes after it is made, its count word aside. Its size is
//! a function of its two words ([`string_contents_size`]), which the allocation here and the
//! free in `crate::object` both call.

use crate::comparable::STRING_COMPARABLE_TABLE;
use crate::panic::{panic_without_location, PanicKind};
use prism_object::{
    string_byte_length, string_contents_size, string_index_count, string_index_offset,
    ObjectHeader, SingleInterfaceDescriptor, StringContents, TypeDescriptor,
    COMPARABLE_INTERFACE_ID, NO_CYCLE_FLAG, ONE_REFERENCE, STATIC_COUNT_WORD, STRING_MAXIMUM_BYTES,
    STRING_SURROGATE_BIT, STRING_TEXT_OFFSET, VALUE_FLAG, VARIABLE_KIND_STRING, VARIABLE_SIZE_FLAG,
};
use std::marker::PhantomData;

/// The fingerprint of the runtime's `String` descriptor: a constant, since there is one such
/// descriptor in every process and a string's type never changes.
const STRING_FINGERPRINT: [u8; 32] = {
    let name = b"prism::String";
    let mut fingerprint = [0u8; 32];
    let mut index = 0;
    while index < name.len() {
        fingerprint[index] = name[index];
        index += 1;
    }
    fingerprint
};

/// The symbol of [`string_descriptor`], which a literal's header names.
pub const STRING_DESCRIPTOR_SYMBOL: &str = "prism_rt_string_descriptor";

/// The one descriptor of every string, literals of every unit included (D19), wrapped with a
/// one-entry `Comparable` directory (D17 of `kotlin-collections`): no drop entry and no trace
/// entry, so a string is freed by the release of its last reference and never visited by the
/// collector; variable-size, its allocation computed from its contents; a value without
/// identity. Its equality, hash and text entries are the string's `==`, `hashCode()` and
/// `toString()`, the last another reference to the string itself.
static STRING_DESCRIPTOR_RECORD: SingleInterfaceDescriptor = SingleInterfaceDescriptor::new(
    COMPARABLE_INTERFACE_ID,
    &STRING_COMPARABLE_TABLE,
    TypeDescriptor {
        flags: NO_CYCLE_FLAG | VARIABLE_SIZE_FLAG | VALUE_FLAG,
        equals: Some(super::compare::equals_entry),
        hash: Some(super::compare::hash_entry),
        text: Some(text_entry),
        variable_kind: VARIABLE_KIND_STRING,
        ..TypeDescriptor::new("String", 0, 8, STRING_FINGERPRINT)
    },
);

/// The runtime's descriptor of every `String`, laid out inside its [`SingleInterfaceDescriptor`]
/// so that `descriptor - 16` holds its `Comparable` directory.
pub const fn string_descriptor() -> &'static TypeDescriptor {
    &STRING_DESCRIPTOR_RECORD.descriptor
}

/// The descriptor's text entry: the string `reference` refers to, another reference to it for
/// the caller to own.
unsafe extern "C" fn text_entry(reference: *const u8) -> *mut u8 {
    retain(reference.cast_mut());
    reference.cast_mut()
}

/// A string reference that the holder of the view keeps alive: the contents of a live string
/// object, read for as long as `'a`.
#[derive(Clone, Copy, Debug)]
pub struct StringView<'a> {
    reference: *const u8,
    lifetime: PhantomData<&'a [u8]>,
}

impl<'a> StringView<'a> {
    /// The view of the string `reference` refers to.
    ///
    /// # Safety
    ///
    /// `reference` must refer to a live string object for as long as `'a`.
    #[inline(always)]
    pub unsafe fn of(reference: *const u8) -> StringView<'a> {
        StringView {
            reference,
            lifetime: PhantomData,
        }
    }

    /// The reference.
    #[inline(always)]
    pub fn reference(self) -> *mut u8 {
        self.reference as *mut u8
    }

    /// The two words.
    #[inline(always)]
    pub fn contents(self) -> StringContents {
        // SAFETY: a live string's contents start with its two words.
        unsafe { *(self.reference as *const StringContents) }
    }

    /// The byte length of the text.
    #[inline(always)]
    pub fn byte_length(self) -> usize {
        string_byte_length(self.contents().bytes)
    }

    /// The length in UTF-16 units.
    #[inline(always)]
    pub fn length(self) -> usize {
        self.contents().length as usize
    }

    /// Whether the text is ASCII: one byte per unit.
    #[inline(always)]
    pub fn is_ascii(self) -> bool {
        let contents = self.contents();
        contents.bytes == contents.length
    }

    /// Whether the text holds a lone surrogate, so that its bytes are not valid UTF-8.
    #[inline(always)]
    pub fn has_lone_surrogate(self) -> bool {
        self.contents().bytes & STRING_SURROGATE_BIT != 0
    }

    /// The text, in generalized UTF-8.
    #[inline(always)]
    pub fn bytes(self) -> &'a [u8] {
        // SAFETY: a live string holds `byte_length` bytes after its two words.
        unsafe {
            std::slice::from_raw_parts(self.reference.add(STRING_TEXT_OFFSET), self.byte_length())
        }
    }

    /// The text as Rust text, when it holds no lone surrogate.
    #[inline(always)]
    pub fn as_str(self) -> Option<&'a str> {
        if self.has_lone_surrogate() {
            return None;
        }
        // SAFETY: a string without the surrogate bit holds valid UTF-8 (D2).
        Some(unsafe { std::str::from_utf8_unchecked(self.bytes()) })
    }

    /// The text, with U+FFFD for each lone surrogate: borrowed when there is none.
    pub fn to_text(self) -> std::borrow::Cow<'a, str> {
        match self.as_str() {
            Some(text) => std::borrow::Cow::Borrowed(text),
            None => std::borrow::Cow::Owned(super::create::replace_lone_surrogates(self.bytes())),
        }
    }

    /// The index: the byte offset of every 64th unit, for long text that is not ASCII.
    #[inline(always)]
    pub fn index(self) -> &'a [u32] {
        let contents = self.contents();
        let count = string_index_count(contents.bytes, contents.length);
        if count == 0 {
            return &[];
        }
        // SAFETY: a string with index entries holds them, aligned to 4, at their offset.
        unsafe {
            std::slice::from_raw_parts(
                self.reference.add(string_index_offset(contents.bytes)) as *const u32,
                count,
            )
        }
    }

    /// Whether the string is a static object, which is never freed.
    pub fn is_static(self) -> bool {
        // SAFETY: a live object has a header.
        unsafe {
            (*ObjectHeader::of(self.reference as *mut u8)).count & prism_object::STATIC_BIT != 0
        }
    }
}

/// A counted reference to a string, for Rust code that holds one (a text node, a test): a
/// clone takes another reference, and a drop gives one up.
#[derive(Debug)]
pub struct SharedString {
    reference: *mut u8,
}

impl SharedString {
    /// A new string holding `text`, counted once.
    pub fn new(text: &str) -> SharedString {
        SharedString {
            reference: super::create::from_utf8(text.as_bytes()),
        }
    }

    /// A new string of the UTF-16 units `units`, counted once: pairs joined, lone surrogates
    /// kept.
    pub fn from_utf16(units: &[u16]) -> SharedString {
        SharedString {
            reference: super::create::from_utf16(units),
        }
    }

    /// Takes over the reference `reference`, which the caller owned.
    ///
    /// # Safety
    ///
    /// `reference` must be a string reference the caller owns, given up to the result.
    pub unsafe fn from_owned(reference: *mut u8) -> SharedString {
        SharedString { reference }
    }

    /// Another reference to the string `reference` refers to, which the caller keeps.
    ///
    /// # Safety
    ///
    /// `reference` must refer to a live string.
    pub unsafe fn from_borrowed(reference: *const u8) -> SharedString {
        retain(reference as *mut u8);
        SharedString {
            reference: reference as *mut u8,
        }
    }

    /// The view of the string, for as long as this reference is held.
    pub fn view(&self) -> StringView<'_> {
        // SAFETY: this holds a reference to the string.
        unsafe { StringView::of(self.reference) }
    }

    /// The reference, which this still owns.
    pub fn reference(&self) -> *mut u8 {
        self.reference
    }

    /// Gives up the reference to the caller, who then owns it.
    pub fn into_owned(self) -> *mut u8 {
        let reference = self.reference;
        std::mem::forget(self);
        reference
    }

    /// The text, with U+FFFD for each lone surrogate.
    pub fn to_text(&self) -> std::borrow::Cow<'_, str> {
        self.view().to_text()
    }
}

impl Clone for SharedString {
    fn clone(&self) -> SharedString {
        // SAFETY: this holds a reference to a live string.
        unsafe { SharedString::from_borrowed(self.reference) }
    }
}

impl Drop for SharedString {
    fn drop(&mut self) {
        // SAFETY: this owns one reference.
        unsafe { crate::object::release(self.reference) }
    }
}

impl PartialEq for SharedString {
    fn eq(&self, other: &SharedString) -> bool {
        super::compare::equals(self.view(), other.view())
    }
}

/// Takes one more reference to the string `reference` refers to, in place.
///
/// # Safety
///
/// `reference` must refer to a live string, on its thread.
#[inline(always)]
pub(crate) unsafe fn retain(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    (*header).count = (*header).count.wrapping_add(ONE_REFERENCE);
}

/// A new string object for a text of `bytes` (the byte length with the surrogate bit) and
/// `length` units, counted once, its two words written, the padding after its text zeroed, and
/// its text and index for the caller to write. A text of more than 2,147,483,647 bytes is
/// `out of memory`, raised before anything is allocated.
///
/// # Safety
///
/// The caller must write the text and the index the two words describe before the reference
/// is read.
pub(crate) unsafe fn allocate(byte_length: usize, length: usize, lone_surrogate: bool) -> *mut u8 {
    if byte_length > STRING_MAXIMUM_BYTES {
        panic_without_location(PanicKind::OutOfMemory, "");
    }
    debug_assert!(length <= byte_length && length > 0);
    let bytes = byte_length as u32
        | if lone_surrogate {
            STRING_SURROGATE_BIT
        } else {
            0
        };
    let length = length as u32;
    let size = string_contents_size(bytes, length);
    let reference = crate::object::allocate_variable(string_descriptor(), size);
    (reference as *mut StringContents).write(StringContents { bytes, length });
    // The padding after the text, so that the index starts on its own bytes.
    let text_end = STRING_TEXT_OFFSET + byte_length;
    std::ptr::write_bytes(
        reference.add(text_end),
        0,
        string_index_offset(bytes) - text_end,
    );
    reference
}

/// The address of the text of the string `reference`, for the creator writing it.
#[inline(always)]
pub(crate) unsafe fn text_of(reference: *mut u8) -> *mut u8 {
    reference.add(STRING_TEXT_OFFSET)
}

/// The address of the index of the string `reference`, for the creator writing it.
#[inline(always)]
pub(crate) unsafe fn index_of(reference: *mut u8) -> *mut u32 {
    let contents = *(reference as *const StringContents);
    reference.add(string_index_offset(contents.bytes)) as *mut u32
}

/// A static string object of the runtime: a header with the static count word, the two words
/// and the text of `N` ASCII bytes, aligned as every object is.
#[repr(C, align(16))]
pub(crate) struct StaticString<const N: usize> {
    // In a cell, so that the static is writable memory: counting a static string writes its
    // count word, which the static bit keeps from ever reaching destruction.
    count: std::cell::UnsafeCell<u64>,
    descriptor: *const TypeDescriptor,
    contents: StringContents,
    text: [u8; N],
}

// SAFETY: a static string is read-only data, never freed; its count word is only ever
// changed by counting on the program thread, where the static bit keeps it alive.
unsafe impl<const N: usize> Sync for StaticString<N> {}

impl<const N: usize> StaticString<N> {
    /// The static string of the ASCII text `text`.
    const fn of(text: [u8; N]) -> StaticString<N> {
        StaticString {
            count: std::cell::UnsafeCell::new(STATIC_COUNT_WORD),
            descriptor: string_descriptor(),
            contents: StringContents {
                bytes: N as u32,
                length: N as u32,
            },
            text,
        }
    }

    /// Its reference, which the caller owns: a count is taken, as for any owned reference.
    pub(crate) fn share(&'static self) -> *mut u8 {
        let reference = self.reference() as *mut u8;
        // SAFETY: a static string is a live object, never freed whatever its count.
        unsafe { retain(reference) };
        reference
    }

    /// Its reference, with no count taken: for comparing and reading.
    pub(crate) fn reference(&'static self) -> *const u8 {
        // From the whole object, so that the reference may reach the header before it.
        // SAFETY: the contents are 16 bytes after the start, past the header.
        unsafe { (self as *const StaticString<N> as *const u8).add(prism_object::HEADER_SIZE) }
    }
}

/// The empty string: every operation whose result is empty gives it.
pub(crate) static EMPTY: StaticString<0> = StaticString::of([]);
/// `true.toString()`.
pub(crate) static TRUE: StaticString<4> = StaticString::of(*b"true");
/// `false.toString()`.
pub(crate) static FALSE: StaticString<5> = StaticString::of(*b"false");
/// The text of `null`.
pub(crate) static NULL: StaticString<4> = StaticString::of(*b"null");

/// The 128 strings of one ASCII character: `Char.toString()` of one allocates nothing.
pub(crate) static ASCII: [StaticString<1>; 128] = {
    // A const loop: arrays of a type that is not `Copy` are built element by element.
    let mut table = [const { StaticString::of([0]) }; 128];
    let mut index = 0;
    while index < 128 {
        table[index] = StaticString::of([index as u8]);
        index += 1;
    }
    table
};

/// The empty string, owned by the caller.
#[inline(always)]
pub(crate) fn empty() -> *mut u8 {
    EMPTY.share()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The static strings are objects of the string descriptor, laid out as `prism-object`
    /// says, and a static string survives any number of releases.
    #[test]
    fn a_static_string_survives_every_release() {
        let _lock = crate::allocation::test_lock();
        let reference = TRUE.share();
        // SAFETY: a static string is always live.
        let view = unsafe { StringView::of(reference) };
        assert_eq!(view.as_str(), Some("true"));
        assert!(view.is_ascii() && view.is_static());
        assert_eq!(reference as usize % 16, 0);
        // SAFETY: the header precedes the contents.
        let header = unsafe { &*ObjectHeader::of(reference) };
        assert!(std::ptr::eq(header.descriptor, string_descriptor()));
        for _ in 0..100_000 {
            // SAFETY: the static bit keeps the object from being destroyed.
            unsafe { crate::object::release(reference) };
        }
        assert_eq!(view.as_str(), Some("true"));
        for (code, string) in ASCII.iter().enumerate() {
            // SAFETY: as above.
            let view = unsafe { StringView::of(string.reference()) };
            assert_eq!(view.bytes(), &[code as u8]);
            assert_eq!(view.length(), 1);
        }
        // SAFETY: as above.
        assert_eq!(unsafe { StringView::of(EMPTY.reference()) }.length(), 0);
    }
}
