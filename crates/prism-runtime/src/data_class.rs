//! `equals`, `hashCode()` and `toString()` of data classes (D2 and D4 of `data-enum-sealed`),
//! from the class's table (`prism_object::data_class`): one loop over the properties for
//! every data class, so that a data class's unit compiles only a call of these for each member
//! and the table, static data.
//!
//! Each property follows Kotlin's rule of its type (D4): integers, `Char` and `Boolean` by
//! value, `Float` and `Double` by their bits with every NaN one value, strings by content,
//! and words (objects, interface values, `Any`, type parameters' values, nullables of them)
//! by the word's operations, which reach their descriptors' entries.
//!
//! An entry may be the adapter of an override that raised: it leaves its error pending
//! (`crate::pending`). The walk then stops, as Kotlin's member stops at the exception, the
//! entry releases what it owns, and raises the error as its last action, holding nothing.

use crate::string::entries::{
    TemplatePart, TEMPLATE_BOOL, TEMPLATE_CHAR, TEMPLATE_DOUBLE, TEMPLATE_FLOAT, TEMPLATE_INT,
    TEMPLATE_STRING, TEMPLATE_TEXT,
};
use crate::string::object::StringView;
use crate::word::prism_rt_word_release;
use prism_object::data_class::{
    DataClassTable, DATA_BITS, DATA_BOOLEAN, DATA_BYTE, DATA_CHAR, DATA_DOUBLE, DATA_FLOAT,
    DATA_INT, DATA_LONG, DATA_NULLABLE, DATA_SHORT, DATA_STRING, DATA_UNIT, DATA_WORD,
};
use prism_object::ObjectHeader;

/// The bits of a `Float` with every NaN one value (Kotlin's `floatToIntBits`).
fn float_bits(value: f32) -> u32 {
    if value.is_nan() {
        f32::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

/// The bits of a `Double` with every NaN one value (Kotlin's `doubleToLongBits`).
fn double_bits(value: f64) -> u64 {
    if value.is_nan() {
        f64::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

/// Kotlin's hash of 64 bits: the two halves folded.
fn fold(bits: u64) -> i32 {
    (bits ^ (bits >> 32)) as i32
}

/// Whether the scalars of kind `kind` at `left` and `right` are equal, by Kotlin's rule.
unsafe fn scalar_equal(kind: u32, left: *const u8, right: *const u8) -> bool {
    match kind {
        DATA_BYTE | DATA_BOOLEAN => *left == *right,
        DATA_SHORT => *(left as *const u16) == *(right as *const u16),
        DATA_INT | DATA_CHAR => *(left as *const u32) == *(right as *const u32),
        DATA_LONG => *(left as *const u64) == *(right as *const u64),
        DATA_FLOAT => float_bits(*(left as *const f32)) == float_bits(*(right as *const f32)),
        DATA_DOUBLE => double_bits(*(left as *const f64)) == double_bits(*(right as *const f64)),
        DATA_STRING => {
            let (left, right) = (*(left as *const *const u8), *(right as *const *const u8));
            left == right
                || (!left.is_null()
                    && !right.is_null()
                    && crate::string::compare::equals(StringView::of(left), StringView::of(right)))
        }
        DATA_WORD => {
            let (left, right) = (*(left as *const u64), *(right as *const u64));
            left == right || crate::word::different_words_equal(left, right)
        }
        _ => true,
    }
}

/// Kotlin's hash of the scalar of kind `kind` at `value`.
unsafe fn scalar_hash(kind: u32, value: *const u8) -> i32 {
    match kind {
        DATA_BYTE => i32::from(*(value as *const i8)),
        DATA_SHORT => i32::from(*(value as *const i16)),
        DATA_INT | DATA_CHAR => *(value as *const i32),
        DATA_BOOLEAN => {
            if *value != 0 {
                1231
            } else {
                1237
            }
        }
        DATA_LONG => fold(*(value as *const u64)),
        DATA_FLOAT => float_bits(*(value as *const f32)) as i32,
        DATA_DOUBLE => fold(double_bits(*(value as *const f64))),
        DATA_STRING => {
            let string = *(value as *const *const u8);
            if string.is_null() {
                0
            } else {
                crate::string::compare::hash(StringView::of(string))
            }
        }
        DATA_WORD => crate::word::hash_of(*(value as *const u64)),
        _ => 0,
    }
}

/// Whether the `length` bytes at `left` and `right` are the same, compared a word at a time:
/// a range of a few properties, which a call of `memcmp` would cost more than it compares.
#[inline]
unsafe fn same_bytes(left: *const u8, right: *const u8, length: usize) -> bool {
    let mut at = 0;
    while at + 8 <= length {
        if (left.add(at) as *const u64).read_unaligned()
            != (right.add(at) as *const u64).read_unaligned()
        {
            return false;
        }
        at += 8;
    }
    if at + 4 <= length {
        if (left.add(at) as *const u32).read_unaligned()
            != (right.add(at) as *const u32).read_unaligned()
        {
            return false;
        }
        at += 4;
    }
    if at + 2 <= length {
        if (left.add(at) as *const u16).read_unaligned()
            != (right.add(at) as *const u16).read_unaligned()
        {
            return false;
        }
        at += 2;
    }
    at == length || *left.add(at) == *right.add(at)
}

/// `equals` of the data class of `table` on the object `this` and the word `other`: `true`
/// for the same object; `false` unless `other` is an object of the same class; otherwise each
/// property by its type's rule, in order, stopping at the first that differs. Takes no share
/// of either. An error an override raised is left pending, for the caller to raise.
///
/// # Safety
///
/// `table` must be a data class's table and `this` a live object of that class; `other` a
/// word whose reference, if it is one, is to a live object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_data_equals(
    table: *const DataClassTable,
    this: u64,
    other: u64,
) -> u8 {
    if this == other {
        return 1;
    }
    // A reference is a non-null word whose low bits are clear (D4 of `uniform-words`).
    if other == 0 || other & 3 != 0 {
        return 0;
    }
    let (left, right) = (this as *const u8, other as *const u8);
    let own = (*ObjectHeader::of(left as *mut u8)).descriptor;
    let theirs = (*ObjectHeader::of(right as *mut u8)).descriptor;
    if own != theirs && !(*own).matches(&*theirs) {
        return 0;
    }
    for step in (*table).steps() {
        let offset = step.offset as usize;
        let (left, right) = (left.add(offset), right.add(offset));
        let equal = if step.kind == DATA_BITS {
            same_bytes(left, right, step.length as usize)
        } else if step.kind & DATA_NULLABLE != 0 {
            let payload = step.payload as usize;
            *left == *right
                && (*left == 0
                    || scalar_equal(
                        step.kind & !DATA_NULLABLE,
                        left.add(payload),
                        right.add(payload),
                    ))
        } else {
            scalar_equal(step.kind, left, right)
        };
        if !equal || crate::pending::is_pending() {
            return 0;
        }
    }
    1
}

/// [`prism_rt_data_equals`] as the member `equals` takes its operands: owned, and released.
///
/// # Safety
///
/// As for [`prism_rt_data_equals`], each word a share the call owns.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_data_equals_owned(
    table: *const DataClassTable,
    this: u64,
    other: u64,
) -> u8 {
    let equal = prism_rt_data_equals(table, this, other);
    prism_rt_word_release(this);
    prism_rt_word_release(other);
    crate::pending::raise_pending();
    equal
}

/// `hashCode()` of the data class of `table` on the object `this`, which the call owns and
/// releases: `h = hash(p1)`, then `h = 31 * h + hash(pk)`.
///
/// # Safety
///
/// `table` must be a data class's table and `this` a share of a live object of that class.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_data_hash_owned(table: *const DataClassTable, this: u64) -> i32 {
    let object = this as *const u8;
    let mut hash: i32 = 0;
    // `h = hash(p1)` is `31 * 0 + hash(p1)`: every property is folded in the same way.
    for property in (*table).properties() {
        let value = object.add(property.offset as usize);
        // An `Int`, the most common property, is its own hash: tested first, it is folded
        // without the dispatch over kinds (D20 of `data-enum-sealed`).
        if property.kind == DATA_INT {
            hash = hash.wrapping_mul(31).wrapping_add(*(value as *const i32));
            continue;
        }
        let property_hash = if property.kind & DATA_NULLABLE != 0 {
            if *value == 0 {
                0
            } else {
                scalar_hash(
                    property.kind & !DATA_NULLABLE,
                    value.add(property.payload as usize),
                )
            }
        } else {
            scalar_hash(property.kind, value)
        };
        hash = hash.wrapping_mul(31).wrapping_add(property_hash);
        if crate::pending::is_pending() {
            break;
        }
    }
    prism_rt_word_release(this);
    crate::pending::raise_pending();
    hash
}

/// A template part of literal text, UTF-8.
fn text_part(text: &[u8]) -> TemplatePart {
    let units = if text.is_ascii() {
        text.len()
    } else {
        core::str::from_utf8(text).map_or(text.len(), |text| text.encode_utf16().count())
    };
    TemplatePart {
        kind: TEMPLATE_TEXT,
        words: [text.as_ptr() as u64, text.len() as u64, units as u64],
    }
}

/// The template part of the scalar of kind `kind` at `value`, and the string it made, which
/// the caller releases after the template.
unsafe fn value_part(kind: u32, value: *const u8) -> (TemplatePart, Option<*mut u8>) {
    let scalar = |kind: u64, word: u64| TemplatePart {
        kind,
        words: [word, 0, 0],
    };
    let part = match kind {
        DATA_BYTE => scalar(TEMPLATE_INT, i64::from(*(value as *const i8)) as u64),
        DATA_SHORT => scalar(TEMPLATE_INT, i64::from(*(value as *const i16)) as u64),
        DATA_INT => scalar(TEMPLATE_INT, i64::from(*(value as *const i32)) as u64),
        DATA_LONG => scalar(TEMPLATE_INT, *(value as *const u64)),
        DATA_CHAR => scalar(TEMPLATE_CHAR, u64::from(*(value as *const u32))),
        DATA_BOOLEAN => scalar(TEMPLATE_BOOL, u64::from(*value != 0)),
        DATA_FLOAT => scalar(TEMPLATE_FLOAT, u64::from(*(value as *const u32))),
        DATA_DOUBLE => scalar(TEMPLATE_DOUBLE, *(value as *const u64)),
        DATA_STRING => {
            let string = *(value as *const *const u8);
            if string.is_null() {
                text_part(b"null")
            } else {
                scalar(TEMPLATE_STRING, string as u64)
            }
        }
        // A null text: an override raised, its error pending.
        DATA_WORD => {
            let text = crate::word::word_text(*(value as *const u64));
            return (scalar(TEMPLATE_STRING, text as u64), Some(text));
        }
        DATA_UNIT => text_part(b"kotlin.Unit"),
        _ => text_part(b""),
    };
    (part, None)
}

/// `toString()` of the data class of `table` on the object `this`, which the call owns and
/// releases: `Name(p1=text1, p2=text2)`, each property's text as its `toString()` gives it,
/// `null` for `null`. A string the caller owns.
///
/// # Safety
///
/// `table` must be a data class's table, with its names, and `this` a share of a live object
/// of that class.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_data_text_owned(
    table: *const DataClassTable,
    this: u64,
) -> *mut u8 {
    let table = &*table;
    let object = this as *const u8;
    let properties = table.properties();
    let mut parts = Vec::with_capacity(2 + 4 * properties.len());
    let mut made = Vec::new();
    parts.push(text_part(core::slice::from_raw_parts(
        table.name,
        table.name_length as usize,
    )));
    parts.push(text_part(b"("));
    for (index, property) in properties.iter().enumerate() {
        if index > 0 {
            parts.push(text_part(b", "));
        }
        parts.push(text_part(core::slice::from_raw_parts(
            property.name,
            property.name_length as usize,
        )));
        parts.push(text_part(b"="));
        let value = object.add(property.offset as usize);
        let (part, string) = if property.kind & DATA_NULLABLE != 0 {
            if *value == 0 {
                (text_part(b"null"), None)
            } else {
                value_part(
                    property.kind & !DATA_NULLABLE,
                    value.add(property.payload as usize),
                )
            }
        } else {
            value_part(property.kind, value)
        };
        parts.push(part);
        made.extend(string);
        if crate::pending::is_pending() {
            break;
        }
    }
    let text = if crate::pending::is_pending() {
        std::ptr::null_mut()
    } else {
        parts.push(text_part(b")"));
        crate::string::template::template(&parts)
    };
    for string in made.into_iter().filter(|string| !string.is_null()) {
        prism_rt_word_release(string as u64);
    }
    prism_rt_word_release(this);
    // The Rust values go before the raise, which does not run their destructors.
    drop(parts);
    crate::pending::raise_pending();
    text
}
