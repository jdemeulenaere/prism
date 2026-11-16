//! Enum classes (D9 of `data-enum-sealed`): what the runtime answers from an enum class's
//! static table (`prism_object::enum_table`), which follows its descriptor.
//!
//! An entry's value is its ordinal in typed code and, in a word, the narrow immediate of its
//! enum class's type id with the ordinal as payload, so no entry is ever allocated. Generated
//! code reads an entry's name and hash from the table itself; the runtime reads them for an
//! immediate held in a word (`hashCode()` and `toString()` of an `Any`), and looks a name up for
//! `valueOf`, raising Kotlin's `IllegalArgumentException` for an unknown one.

use crate::string::object::StringView;
use prism_object::{enum_table, Location, TypeDescriptor};

/// The number of entries of the enum class whose descriptor is `descriptor`.
///
/// # Safety
///
/// `descriptor` must be an enum class's, followed by its table.
unsafe fn count(descriptor: *const TypeDescriptor) -> u32 {
    let table = descriptor.cast::<u8>().add(enum_table::OFFSET);
    table.add(enum_table::COUNT).cast::<u32>().read()
}

/// The word at `offset` of the table of `descriptor`.
unsafe fn table_word(descriptor: *const TypeDescriptor, offset: usize) -> *mut u8 {
    let table = descriptor.cast::<u8>().add(enum_table::OFFSET);
    table.add(offset).cast::<*mut u8>().read()
}

/// The name of the entry `ordinal`: a reference to a static string, which counts nothing.
///
/// # Safety
///
/// As for [`count`], and `ordinal` must be less than the count.
pub(crate) unsafe fn name(descriptor: *const TypeDescriptor, ordinal: u32) -> *mut u8 {
    table_word(descriptor, enum_table::NAMES + 8 * ordinal as usize)
}

/// The hash of the entry `ordinal`: the hash of its qualified name.
///
/// # Safety
///
/// As for [`name`].
pub(crate) unsafe fn hash(descriptor: *const TypeDescriptor, ordinal: u32) -> i32 {
    let entries = count(descriptor) as usize;
    let table = descriptor.cast::<u8>().add(enum_table::OFFSET);
    table
        .add(enum_table::hashes(entries) + 4 * ordinal as usize)
        .cast::<i32>()
        .read()
}

/// `E.valueOf(name)`: the ordinal of the entry of the enum class of `descriptor` named by the
/// string `name` refers to, or the run-time error `IllegalArgumentException: No enum constant
/// <qualified name>.<name>` at `location`, Kotlin's message.
///
/// # Safety
///
/// `descriptor` must be an enum class's, followed by its table; `name` must hold a reference to
/// a live string; `location` must be a location record.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_enum_value_of(
    descriptor: *const TypeDescriptor,
    name: *const *const u8,
    location: *const Location,
) -> i32 {
    let wanted = StringView::of(*name);
    for ordinal in 0..count(descriptor) {
        let entry = StringView::of(self::name(descriptor, ordinal));
        if entry.bytes() == wanted.bytes() {
            return ordinal as i32;
        }
    }
    let qualified = StringView::of(table_word(descriptor, enum_table::QUALIFIED_NAME));
    let message = format!(
        "No enum constant {}.{}",
        qualified.to_text(),
        wanted.to_text()
    );
    crate::errors::raise_illegal_argument(&message, location)
}
