//! What the code `#[prism::export]` generates calls: the conversion of each supported type
//! with the constant its record carries, the catching of panics and the record's assembly
//! (D2, D12 and D13 of `rust-packages`). Not an API: only the macro's expansion names it.

use crate::library::{in_shim, table};
use prism_object::foreign::{ForeignType, RECORD_HEADER_SIZE, RECORD_MAGIC, RECORD_VERSION};

pub use prism_object::Location;

/// A type a Prism caller can pass to an exported function.
///
/// The macro names each parameter's type with its lifetimes made `'static`, so that a `&str`
/// parameter is `<&'static str as Parameter>`; [`Parameter::lend`] gives the function the
/// value for the call alone.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a parameter of a function exported to Prism",
    label = "not supported by `#[prism::export]`",
    note = "an exported function takes i8, i16, i32, i64, isize, usize, f32, f64, bool, &str or String"
)]
pub trait Parameter {
    /// Its type in the record.
    const TYPE: u8;
    /// What the shim receives from Prism's external convention.
    type Raw: Copy;
    /// What the shim holds for the call.
    type Holder;
    /// What the function receives, borrowed from the holder for a `&str`.
    type Lent<'a>
    where
        Self: 'a;

    /// The holder of what Prism passed.
    ///
    /// # Safety
    ///
    /// `raw` must be what Prism's convention passes for this type: for a string, the address of
    /// a place holding a reference to a live string that the caller holds for the whole call
    /// (the external takes `&String`, so that the caller lends the string without a count).
    unsafe fn hold(raw: Self::Raw) -> Self::Holder;

    /// The value the function is called with.
    fn lend(holder: &mut Self::Holder) -> Self::Lent<'_>;
}

/// A type an exported function can return to Prism.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be returned to Prism by an exported function",
    label = "not supported by `#[prism::export]`",
    note = "an exported function returns i8, i16, i32, i64, isize, usize, f32, f64, bool, String or ()"
)]
pub trait Return {
    /// Its type in the record.
    const TYPE: u8;
    /// What the shim returns in Prism's external convention.
    type Raw;
    /// The value as Prism receives it.
    fn into_raw(self) -> Self::Raw;
}

macro_rules! number {
    ($rust:ty, $raw:ty, $type:expr) => {
        impl Parameter for $rust {
            const TYPE: u8 = $type as u8;
            type Raw = $raw;
            type Holder = $rust;
            type Lent<'a> = $rust;
            #[inline(always)]
            unsafe fn hold(raw: $raw) -> $rust {
                raw
            }
            #[inline(always)]
            fn lend(holder: &mut $rust) -> $rust {
                *holder
            }
        }
        impl Return for $rust {
            const TYPE: u8 = $type as u8;
            type Raw = $raw;
            #[inline(always)]
            fn into_raw(self) -> $raw {
                self
            }
        }
    };
}

number!(i8, i8, ForeignType::Byte);
number!(i16, i16, ForeignType::Short);
number!(i32, i32, ForeignType::Int);
number!(i64, i64, ForeignType::Long);
number!(f32, f32, ForeignType::Float);
number!(f64, f64, ForeignType::Double);

/// `isize` and `usize` are Prism's `Long`; a value out of their range is a panic, which the shim
/// catches like any other.
macro_rules! size {
    ($rust:ty) => {
        impl Parameter for $rust {
            const TYPE: u8 = ForeignType::Long as u8;
            type Raw = i64;
            type Holder = $rust;
            type Lent<'a> = $rust;
            #[inline(always)]
            unsafe fn hold(raw: i64) -> $rust {
                <$rust>::try_from(raw)
                    .unwrap_or_else(|_| panic!("{} is not a {}", raw, stringify!($rust)))
            }
            #[inline(always)]
            fn lend(holder: &mut $rust) -> $rust {
                *holder
            }
        }
        impl Return for $rust {
            const TYPE: u8 = ForeignType::Long as u8;
            type Raw = i64;
            #[inline(always)]
            fn into_raw(self) -> i64 {
                i64::try_from(self).unwrap_or_else(|_| panic!("{} is not a Long", self))
            }
        }
    };
}

size!(isize);
size!(usize);

/// A `Boolean` crosses as a byte, 0 or 1.
impl Parameter for bool {
    const TYPE: u8 = ForeignType::Boolean as u8;
    type Raw = u8;
    type Holder = bool;
    type Lent<'a> = bool;
    #[inline(always)]
    unsafe fn hold(raw: u8) -> bool {
        raw != 0
    }
    #[inline(always)]
    fn lend(holder: &mut bool) -> bool {
        *holder
    }
}

impl Return for bool {
    const TYPE: u8 = ForeignType::Boolean as u8;
    type Raw = u8;
    #[inline(always)]
    fn into_raw(self) -> u8 {
        u8::from(self)
    }
}

impl Return for () {
    const TYPE: u8 = ForeignType::Unit as u8;
    type Raw = ();
    #[inline(always)]
    fn into_raw(self) {}
}

/// The text of a Prism string for a `&str` parameter: lent from the string when its bytes are
/// UTF-8 as stored, else a copy with U+FFFD for each lone surrogate.
pub enum StrHolder {
    Lent(*const u8, usize),
    Copied(String),
}

/// The text of the string `string` refers to, lent when it can be.
///
/// # Safety
///
/// `string` must refer to a live string held for as long as the holder is used.
unsafe fn hold_text(string: *const u8) -> StrHolder {
    let table = table();
    let mut length = 0usize;
    // SAFETY: the caller holds `string`; `length` is writable.
    let bytes = unsafe { (table.string_utf8)(string, &mut length) };
    if !bytes.is_null() {
        return StrHolder::Lent(bytes, length);
    }
    // A lone surrogate: the copy has as many bytes as the text (U+FFFD keeps its length).
    // SAFETY: a zero capacity writes nothing.
    let length = unsafe { (table.string_to_utf8)(string, std::ptr::null_mut(), 0) };
    let mut buffer = vec![0u8; length];
    // SAFETY: `buffer` has `length` writable bytes.
    unsafe { (table.string_to_utf8)(string, buffer.as_mut_ptr(), length) };
    StrHolder::Copied(
        String::from_utf8(buffer)
            .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()),
    )
}

impl StrHolder {
    fn as_str(&self) -> &str {
        match self {
            // SAFETY: the runtime lent `length` bytes of valid UTF-8 that stay unchanged while
            // the caller holds the string, which it does for the whole call; the holder lives
            // inside the call.
            StrHolder::Lent(bytes, length) => unsafe {
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(*bytes, *length))
            },
            StrHolder::Copied(text) => text,
        }
    }
}

impl Parameter for &'static str {
    const TYPE: u8 = ForeignType::String as u8;
    type Raw = *const *const u8;
    type Holder = StrHolder;
    type Lent<'a> = &'a str;
    #[inline(always)]
    unsafe fn hold(raw: *const *const u8) -> StrHolder {
        // SAFETY: as the caller promises.
        unsafe { hold_text(*raw) }
    }
    #[inline(always)]
    fn lend(holder: &mut StrHolder) -> &str {
        holder.as_str()
    }
}

impl Parameter for String {
    const TYPE: u8 = ForeignType::String as u8;
    type Raw = *const *const u8;
    type Holder = String;
    type Lent<'a> = String;
    #[inline(always)]
    unsafe fn hold(raw: *const *const u8) -> String {
        // SAFETY: as the caller promises.
        match unsafe { hold_text(*raw) } {
            StrHolder::Copied(text) => text,
            lent => lent.as_str().to_owned(),
        }
    }
    #[inline(always)]
    fn lend(holder: &mut String) -> String {
        std::mem::take(holder)
    }
}

impl Return for String {
    const TYPE: u8 = ForeignType::String as u8;
    type Raw = *mut u8;
    #[inline(always)]
    fn into_raw(self) -> *mut u8 {
        // SAFETY: the bytes are valid UTF-8 for the call; the runtime copies them.
        unsafe { (table().string_from_utf8)(self.as_ptr(), self.len()) }
    }
}

/// Runs an exported function's call: its value, or the reference to a new Prism string holding
/// its panic's message. Everything the call made is dropped before this returns, so the shim
/// holds nothing when it raises. Inlined into the shim, with the panic's path out of line, so
/// that a call that returns costs the catch and two counts (D21).
#[inline(always)]
pub fn catch<R>(call: impl FnOnce() -> R) -> Result<R, *mut u8> {
    match in_shim(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))) {
        Ok(value) => Ok(value),
        Err(payload) => Err(panic_message(payload)),
    }
}

/// The new Prism string of a caught panic's message.
#[cold]
#[inline(never)]
fn panic_message(payload: Box<dyn std::any::Any + Send>) -> *mut u8 {
    let message = if let Some(text) = payload.downcast_ref::<&'static str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "Box<dyn Any>".to_string()
    };
    // A payload whose drop panics in turn is forgotten, not dropped twice.
    if let Err(second) =
        in_shim(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(payload))))
    {
        std::mem::forget(second);
    }
    // SAFETY: the bytes are valid UTF-8 for the call; the runtime copies them.
    unsafe { (table().string_from_utf8)(message.as_ptr(), message.len()) }
}

/// The shim's last step: the call's value, or its panic raised at the Prism call.
///
/// # Safety
///
/// `location` must be the location Prism passed to the shim, and the shim's frame must hold
/// nothing that needs a drop: the raise leaves it without running destructors.
#[inline(always)]
pub unsafe fn finish<R>(outcome: Result<R, *mut u8>, location: *const Location) -> R {
    match outcome {
        Ok(value) => value,
        // SAFETY: `message` is a new string this frame gives up; the caller holds nothing.
        Err(message) => unsafe { (table().raise_foreign_panic)(message, location) },
    }
}

/// The binding record of an item (D13 of `rust-packages`), `LENGTH` bytes long, which the macro
/// computes; a wrong length fails the build.
pub const fn record<const LENGTH: usize>(
    rust_name: &str,
    prism_name: &str,
    symbol: &str,
    parameters: &[(&str, u8)],
    result: u8,
) -> [u8; LENGTH] {
    let mut bytes = [0u8; LENGTH];
    bytes[0] = RECORD_MAGIC[0];
    bytes[1] = RECORD_MAGIC[1];
    bytes[2] = RECORD_MAGIC[2];
    bytes[3] = RECORD_VERSION;
    let body = LENGTH - RECORD_HEADER_SIZE;
    assert!(body <= u16::MAX as usize, "a binding record is too long");
    bytes[4] = body as u8;
    bytes[5] = (body >> 8) as u8;
    let mut at = RECORD_HEADER_SIZE;
    at = write_text(&mut bytes, at, rust_name);
    at = write_text(&mut bytes, at, prism_name);
    at = write_text(&mut bytes, at, symbol);
    assert!(parameters.len() <= 255, "too many parameters");
    bytes[at] = parameters.len() as u8;
    at += 1;
    let mut index = 0;
    while index < parameters.len() {
        at = write_text(&mut bytes, at, parameters[index].0);
        bytes[at] = parameters[index].1;
        at += 1;
        index += 1;
    }
    bytes[at] = result;
    at += 1;
    assert!(at == LENGTH, "the macro computed another record length");
    bytes
}

const fn write_text<const LENGTH: usize>(bytes: &mut [u8; LENGTH], at: usize, text: &str) -> usize {
    let text = text.as_bytes();
    assert!(text.len() <= 255, "a name in a binding record is too long");
    bytes[at] = text.len() as u8;
    let mut index = 0;
    while index < text.len() {
        bytes[at + 1 + index] = text[index];
        index += 1;
    }
    at + 1 + text.len()
}
