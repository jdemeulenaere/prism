//! Words: values whose type the code that holds them does not know (`uniform-words`).
//!
//! A word is 64 bits ([`prism_object::word`]): 0 for `null`, a reference to an object, or a
//! narrow immediate, a 32-bit value with the id of its type. This module is what the runtime
//! does with a word without being told its type:
//!
//! - **Boxes** (D3). A 64-bit number has no room in a word beside a type id, so it is an
//!   object: its 8 bytes behind a header that names one of two descriptors this module owns,
//!   [`LONG_DESCRIPTOR`] and [`DOUBLE_DESCRIPTOR`]. Only [`prism_rt_box_long`] and
//!   [`prism_rt_box_double`] allocate with them, so "is this word a `Double`" is: a reference
//!   whose header holds the address of [`DOUBLE_DESCRIPTOR`]. Generated code tests that in
//!   place.
//! - **Counts** (D10). [`prism_rt_word_retain`] and [`prism_rt_word_release`] count a word as
//!   a reference when it is one, and do nothing for `null` and for an immediate, testing the
//!   word before they load anything through it.
//! - **`==`, `hashCode()` and `toString()`** (D11), answered from the word alone for the
//!   immediates the runtime knows, through the descriptor in the header for an object, and
//!   through the registry's descriptor ([`crate::type_registry`]) for an immediate of an
//!   assigned id.
//! - **Type tests** that generated code cannot decide by comparing two addresses
//!   ([`prism_rt_word_is`]); the error of a failed cast is raised by
//!   [`crate::errors::prism_rt_raise_class_cast`].
//! - **Box counts** (D16): while allocations are instrumented, how many boxes of each
//!   descriptor the calling thread made ([`box_counts`]).
//!
//! No function here trusts a word: each tests for 0 and for bit 0 before it reads a header.

use crate::comparable::{
    BOOLEAN_COMPARABLE_TABLE, BYTE_COMPARABLE_TABLE, CHAR_COMPARABLE_TABLE,
    DOUBLE_COMPARABLE_TABLE, FLOAT_COMPARABLE_TABLE, INT_COMPARABLE_TABLE, LONG_COMPARABLE_TABLE,
    SHORT_COMPARABLE_TABLE,
};
use crate::object;
use crate::type_registry;
use prism_object::word::{
    id_of, is_narrow, is_reference, payload, tag, tag_of, BOOLEAN, BYTE, CHAR, FIRST_ASSIGNED_ID,
    FLOAT, INT, SHORT,
};
use prism_object::{
    Location, ObjectHeader, SingleInterfaceDescriptor, SingleSlotInterfaceTable, TypeDescriptor,
    VisitFunction, BOX_FLAG, CLASS_FLAG, COMPARABLE_INTERFACE_ID, EQUALS_TAKES_WORD_FLAG,
    NO_CYCLE_FLAG, PART_FLAG,
};
use std::cell::Cell;

/// The fingerprint of a type the runtime defines: the text `prism-runtime:` and the type's
/// name, zero padded. No type fingerprint of a compiled type has this form, since those are
/// hashes.
const fn runtime_fingerprint(name: &str) -> [u8; 32] {
    let prefix = b"prism-runtime:";
    let name = name.as_bytes();
    assert!(prefix.len() + name.len() <= 32);
    let mut bytes = [0u8; 32];
    let mut index = 0;
    while index < prefix.len() {
        bytes[index] = prefix[index];
        index += 1;
    }
    let mut offset = 0;
    while offset < name.len() {
        bytes[index + offset] = name[offset];
        offset += 1;
    }
    bytes
}

/// The name of the box of 64-bit integers in reports and cast errors: the name of the 64-bit
/// integer type (item 3 of `uniform-words`' landing orders with `numeric-tower`).
const LONG_NAME: &str = "Long";

/// The descriptor of every box of a 64-bit integer, with a one-entry directory for
/// `Comparable` (D17 of `kotlin-collections`): 8 bytes, no drop and no trace entry, a leaf and
/// a box. One per process; its address is what tells such a box from any other object.
static LONG_DESCRIPTOR_RECORD: SingleInterfaceDescriptor = SingleInterfaceDescriptor::new(
    COMPARABLE_INTERFACE_ID,
    &LONG_COMPARABLE_TABLE,
    TypeDescriptor {
        flags: NO_CYCLE_FLAG | BOX_FLAG,
        equals: Some(long_equals),
        hash: Some(long_hash),
        text: Some(long_text),
        ..TypeDescriptor::new(LONG_NAME, 8, 8, runtime_fingerprint(LONG_NAME))
    },
);

/// The descriptor of every box of a `Double`, as [`LONG_DESCRIPTOR_RECORD`] is of an integer's.
static DOUBLE_DESCRIPTOR_RECORD: SingleInterfaceDescriptor = SingleInterfaceDescriptor::new(
    COMPARABLE_INTERFACE_ID,
    &DOUBLE_COMPARABLE_TABLE,
    TypeDescriptor {
        flags: NO_CYCLE_FLAG | BOX_FLAG,
        equals: Some(double_equals),
        hash: Some(double_hash),
        text: Some(double_text),
        ..TypeDescriptor::new("Double", 8, 8, runtime_fingerprint("Double"))
    },
);

/// The runtime's descriptor of every box of a `Long`, laid out inside its
/// [`SingleInterfaceDescriptor`] so that `descriptor - 16` holds its `Comparable` directory.
pub const fn long_descriptor() -> &'static TypeDescriptor {
    &LONG_DESCRIPTOR_RECORD.descriptor
}

/// The runtime's descriptor of every box of a `Double`, laid out inside its
/// [`SingleInterfaceDescriptor`] so that `descriptor - 16` holds its `Comparable` directory.
pub const fn double_descriptor() -> &'static TypeDescriptor {
    &DOUBLE_DESCRIPTOR_RECORD.descriptor
}

/// The symbol under which generated code imports [`long_descriptor`].
pub const LONG_DESCRIPTOR_SYMBOL: &str = "prism_rt_long_descriptor";

/// The symbol under which generated code imports [`double_descriptor`].
pub const DOUBLE_DESCRIPTOR_SYMBOL: &str = "prism_rt_double_descriptor";

/// Releases the word stored in a counted cell's 8-byte slot when the cell's last reference ends
/// (D6 of `shared-function-values`).
unsafe extern "C" fn cell_word_drop(contents: *mut u8) {
    let word = *contents.cast::<u64>();
    if is_reference(word) {
        object::release(word as *mut u8);
    }
}

/// Traces the word stored in a counted cell's 8-byte slot so cycle detection follows captured
/// mutable variables (D6 of `shared-function-values`).
unsafe extern "C" fn cell_word_trace(
    contents: *const u8,
    visit: prism_object::VisitFunction,
    context: *mut u8,
) {
    prism_rt_word_trace(*contents.cast::<u64>(), visit, context);
}

/// The descriptor of a 24-byte cell (16-byte header + 8-byte slot) holding a non-counted scalar
/// value for a captured reassigned `var` (D6 of `shared-function-values`).
static SCALAR_CELL_DESCRIPTOR: TypeDescriptor = TypeDescriptor {
    flags: NO_CYCLE_FLAG,
    ..TypeDescriptor::new("Cell<scalar>", 8, 8, runtime_fingerprint("Cell<scalar>"))
};

/// The descriptor of a 24-byte cell (16-byte header + 8-byte slot) holding a counted reference or
/// uniform word for a captured reassigned `var` (D6 of `shared-function-values`).
static WORD_CELL_DESCRIPTOR: TypeDescriptor = TypeDescriptor {
    drop: Some(cell_word_drop),
    trace: Some(cell_word_trace),
    ..TypeDescriptor::new("Cell<word>", 8, 8, runtime_fingerprint("Cell<word>"))
};

/// The runtime's descriptor of every scalar cell (`Cell<scalar>`).
pub const fn scalar_cell_descriptor() -> &'static TypeDescriptor {
    &SCALAR_CELL_DESCRIPTOR
}

/// The runtime's descriptor of every counted word/reference cell (`Cell<word>`).
pub const fn word_cell_descriptor() -> &'static TypeDescriptor {
    &WORD_CELL_DESCRIPTOR
}

/// The symbol under which generated code imports [`scalar_cell_descriptor`].
pub const SCALAR_CELL_DESCRIPTOR_SYMBOL: &str = "prism_rt_scalar_cell_descriptor";

/// The symbol under which generated code imports [`word_cell_descriptor`].
pub const WORD_CELL_DESCRIPTOR_SYMBOL: &str = "prism_rt_word_cell_descriptor";

/// The descriptor of the immediates of id [`BOOLEAN`]: one byte, 0 or 1, with `Comparable`.
static BOOLEAN_DESCRIPTOR: SingleInterfaceDescriptor = SingleInterfaceDescriptor::new(
    COMPARABLE_INTERFACE_ID,
    &BOOLEAN_COMPARABLE_TABLE,
    TypeDescriptor {
        flags: NO_CYCLE_FLAG,
        equals: Some(boolean_equals),
        hash: Some(boolean_hash),
        text: Some(boolean_text),
        tag: tag(BOOLEAN),
        ..TypeDescriptor::new("Boolean", 1, 1, runtime_fingerprint("Boolean"))
    },
);

/// The descriptor of the immediates of id [`CHAR`]: a UTF-16 unit in four bytes, with `Comparable`.
static CHAR_DESCRIPTOR: SingleInterfaceDescriptor = SingleInterfaceDescriptor::new(
    COMPARABLE_INTERFACE_ID,
    &CHAR_COMPARABLE_TABLE,
    TypeDescriptor {
        flags: NO_CYCLE_FLAG,
        equals: Some(char_equals),
        hash: Some(char_hash),
        text: Some(char_text),
        tag: tag(CHAR),
        ..TypeDescriptor::new("Char", 4, 4, runtime_fingerprint("Char"))
    },
);

/// The descriptors of the immediates of ids [`BYTE`], [`SHORT`] and [`INT`]: an integer
/// sign-extended to the payload's 32 bits (D2 of `uniform-words`, item 2 of its landing orders
/// with `numeric-tower`), each with its `Comparable` directory.
static BYTE_DESCRIPTOR: SingleInterfaceDescriptor =
    integer_descriptor("Byte", 1, BYTE, &BYTE_COMPARABLE_TABLE);
static SHORT_DESCRIPTOR: SingleInterfaceDescriptor =
    integer_descriptor("Short", 2, SHORT, &SHORT_COMPARABLE_TABLE);
static INT_DESCRIPTOR: SingleInterfaceDescriptor =
    integer_descriptor("Int", 4, INT, &INT_COMPARABLE_TABLE);

const fn integer_descriptor(
    name: &'static str,
    size: u32,
    id: u32,
    table: &'static SingleSlotInterfaceTable,
) -> SingleInterfaceDescriptor {
    SingleInterfaceDescriptor::new(
        COMPARABLE_INTERFACE_ID,
        table,
        TypeDescriptor {
            flags: NO_CYCLE_FLAG,
            equals: Some(char_equals),
            hash: Some(char_hash),
            text: Some(integer_text),
            tag: tag(id),
            ..TypeDescriptor::new(name, size as usize, size, runtime_fingerprint(name))
        },
    )
}

/// The descriptor of the immediates of id [`FLOAT`]: a `Float` by its bits, with `Comparable`.
static FLOAT_DESCRIPTOR: SingleInterfaceDescriptor = SingleInterfaceDescriptor::new(
    COMPARABLE_INTERFACE_ID,
    &FLOAT_COMPARABLE_TABLE,
    TypeDescriptor {
        flags: NO_CYCLE_FLAG,
        equals: Some(float_equals),
        hash: Some(float_hash),
        text: Some(float_text),
        tag: tag(FLOAT),
        ..TypeDescriptor::new("Float", 4, 4, runtime_fingerprint("Float"))
    },
);

/// The descriptor of the runtime's one `REMOVED` object (D3 of `kotlin-collections`): no
/// entry, no identity but its address.
static REMOVED_DESCRIPTOR: TypeDescriptor = TypeDescriptor {
    flags: NO_CYCLE_FLAG,
    ..TypeDescriptor::new(
        "prism::Removed",
        0,
        8,
        runtime_fingerprint("prism::Removed"),
    )
};

/// The `REMOVED` object: a static object, never freed whatever its count, whose word marks a
/// removed entry of a hash table, the hole that iteration skips and growth compacts (D3 of
/// `kotlin-collections`). No program value is ever this word: no Prism code can make it but
/// the map and set classes, through their private external.
#[repr(C, align(16))]
struct RemovedObject {
    // In a cell, so that the static is writable memory: counting it writes its count word.
    count: std::cell::UnsafeCell<u64>,
    descriptor: *const TypeDescriptor,
}

// SAFETY: never freed; its count word is only changed by counting on the program thread, where
// the static bit keeps it alive.
unsafe impl Sync for RemovedObject {}

static REMOVED: RemovedObject = RemovedObject {
    count: std::cell::UnsafeCell::new(prism_object::STATIC_COUNT_WORD),
    descriptor: &REMOVED_DESCRIPTOR,
};

/// The `REMOVED` word, which the caller owns: a share of the static object, so that a table
/// that stores it releases it like any word.
#[no_mangle]
pub extern "C" fn prism_rt_removed_word() -> u64 {
    // SAFETY: the contents start 16 bytes after the start, past the header; the object is
    // static and live.
    unsafe {
        let reference =
            (&REMOVED as *const RemovedObject as *mut u8).add(prism_object::HEADER_SIZE);
        object::prism_rt_object_retain(reference);
        reference as u64
    }
}

/// The runtime's own descriptor of the immediates of `id`, for the ids below
/// [`FIRST_ASSIGNED_ID`] whose kinds exist: what the registry publishes for them from the
/// start.
pub(crate) fn built_in_descriptor(id: u32) -> Option<&'static TypeDescriptor> {
    match id {
        BOOLEAN => Some(&BOOLEAN_DESCRIPTOR.descriptor),
        BYTE => Some(&BYTE_DESCRIPTOR.descriptor),
        SHORT => Some(&SHORT_DESCRIPTOR.descriptor),
        CHAR => Some(&CHAR_DESCRIPTOR.descriptor),
        INT => Some(&INT_DESCRIPTOR.descriptor),
        FLOAT => Some(&FLOAT_DESCRIPTOR.descriptor),
        _ => None,
    }
}

/// The text of an integer immediate's payload, sign-extended from its 32 bits.
unsafe extern "C" fn integer_text(value: *const u8) -> *mut u8 {
    owned_text(&crate::output::format_int(i64::from(
        *(value as *const i32),
    )))
}

/// The bits of a `Float` as Kotlin's `equals` and `hashCode()` see them
/// (`floatToIntBits`): every NaN is one value, and the two zeros are two.
pub(crate) fn float_bits(bits: u32) -> u32 {
    if f32::from_bits(bits).is_nan() {
        f32::NAN.to_bits()
    } else {
        bits
    }
}

unsafe extern "C" fn float_equals(left: *const u8, right: *const u8) -> u8 {
    u8::from(float_bits(*(left as *const u32)) == float_bits(*(right as *const u32)))
}

unsafe extern "C" fn float_hash(value: *const u8) -> i32 {
    float_bits(*(value as *const u32)) as i32
}

unsafe extern "C" fn float_text(value: *const u8) -> *mut u8 {
    owned_text(&crate::double::format_float(f32::from_bits(
        *(value as *const u32),
    )))
}

// The entries of the runtime's descriptors. Each takes the address of a value of its type: of
// a box's 8 bytes, or of an immediate's payload.

unsafe extern "C" fn long_equals(left: *const u8, right: *const u8) -> u8 {
    u8::from(*(left as *const i64) == *(right as *const i64))
}

/// Kotlin's `Long.hashCode()`: the two halves folded.
fn fold(bits: u64) -> i32 {
    (bits ^ (bits >> 32)) as i32
}

unsafe extern "C" fn long_hash(value: *const u8) -> i32 {
    fold(*(value as *const u64))
}

unsafe extern "C" fn long_text(value: *const u8) -> *mut u8 {
    owned_text(&crate::output::format_int(*(value as *const i64)))
}

/// The bits of `value` as Kotlin's boxed `equals` and `hashCode()` see them: every NaN is one
/// value, and the two zeros are two.
pub(crate) fn double_bits(value: f64) -> u64 {
    if value.is_nan() {
        f64::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

/// Kotlin's `Double.equals`: the same bits, every NaN counting as one value, so a NaN equals
/// itself and `0.0` differs from `-0.0`, unlike `==` on two typed `Double`s.
unsafe extern "C" fn double_equals(left: *const u8, right: *const u8) -> u8 {
    u8::from(double_bits(*(left as *const f64)) == double_bits(*(right as *const f64)))
}

unsafe extern "C" fn double_hash(value: *const u8) -> i32 {
    fold(double_bits(*(value as *const f64)))
}

/// `hashCode()` of a typed `Long` (`standard-library`, D4 of `data-enum-sealed`): Kotlin's
/// `(v xor (v ushr 32)).toInt()`, as of its box.
#[no_mangle]
pub extern "C" fn prism_rt_long_hash(value: i64) -> i32 {
    fold(value as u64)
}

/// `hashCode()` of a typed `Float`: its bits, every NaN given one form, as of its immediate.
#[no_mangle]
pub extern "C" fn prism_rt_float_hash(value: f32) -> i32 {
    float_bits(value.to_bits()) as i32
}

/// `hashCode()` of a typed `Double`: its bits, every NaN given one form, folded, as of its
/// box.
#[no_mangle]
pub extern "C" fn prism_rt_double_hash(value: f64) -> i32 {
    fold(double_bits(value))
}

unsafe extern "C" fn double_text(value: *const u8) -> *mut u8 {
    owned_text(&crate::double::format_double(*(value as *const f64)))
}

unsafe extern "C" fn boolean_equals(left: *const u8, right: *const u8) -> u8 {
    u8::from((*left != 0) == (*right != 0))
}

/// Kotlin's `Boolean.hashCode()`.
fn hash_of_boolean(value: bool) -> i32 {
    if value {
        1231
    } else {
        1237
    }
}

unsafe extern "C" fn boolean_hash(value: *const u8) -> i32 {
    hash_of_boolean(*value != 0)
}

unsafe extern "C" fn boolean_text(value: *const u8) -> *mut u8 {
    crate::string::convert::bool_text(*value != 0)
}

unsafe extern "C" fn char_equals(left: *const u8, right: *const u8) -> u8 {
    u8::from(*(left as *const u32) == *(right as *const u32))
}

unsafe extern "C" fn char_hash(value: *const u8) -> i32 {
    *(value as *const u32) as i32
}

unsafe extern "C" fn char_text(value: *const u8) -> *mut u8 {
    crate::string::entries::char_string(*(value as *const u32))
}

/// A new string holding `text`, which the caller owns.
fn owned_text(text: &str) -> *mut u8 {
    crate::string::create::from_utf8(text.as_bytes())
}

// Boxes.

/// A box of the 64-bit integer `value`: a new object of [`LONG_DESCRIPTOR`], counted once,
/// whose reference is the word. `site` is where the program converts the number, a caller
/// location record or null, for the report of the objects still live when `main` returns.
///
/// # Safety
///
/// `site` must point at a location record that stays valid for the run, or be null.
///
/// The path every run without the allocation check takes on the program thread makes no
/// call: a block popped from the thread's list of 32 bytes, the header and the number. Every
/// other case is a function this one jumps to, so the entry keeps no frame.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_box_long(value: i64, site: *const Location) -> u64 {
    let reference = object::allocate_quickly(long_descriptor());
    if reference.is_null() {
        return box_long_slowly(value, site);
    }
    (reference as *mut i64).write(value);
    reference as u64
}

/// [`prism_rt_box_long`] without its fast path.
#[cold]
#[inline(never)]
unsafe extern "C" fn box_long_slowly(value: i64, site: *const Location) -> u64 {
    let reference = object::allocate_slowly(long_descriptor(), site);
    (reference as *mut i64).write(value);
    reference as u64
}

/// A box of the `Double` `value`, as [`prism_rt_box_long`] makes one of an integer.
///
/// # Safety
///
/// As [`prism_rt_box_long`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_box_double(value: f64, site: *const Location) -> u64 {
    let reference = object::allocate_quickly(double_descriptor());
    if reference.is_null() {
        return box_double_slowly(value, site);
    }
    (reference as *mut f64).write(value);
    reference as u64
}

/// [`prism_rt_box_double`] without its fast path.
#[cold]
#[inline(never)]
unsafe extern "C" fn box_double_slowly(value: f64, site: *const Location) -> u64 {
    let reference = object::allocate_slowly(double_descriptor(), site);
    (reference as *mut f64).write(value);
    reference as u64
}

// Counts.

/// Takes one more reference to the object `word` refers to, if it refers to one: nothing for
/// `null` and for an immediate.
///
/// # Safety
///
/// `word` must be a word: 0, an immediate, or a reference to a live object, on the thread that
/// allocated it.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_retain(word: u64) {
    if is_reference(word) {
        object::prism_rt_object_retain(word as *mut u8)
    }
}

/// Gives up the reference `word` holds, if it holds one: the drop of an `Any` or an `Any?`
/// held in a variable. Nothing for `null` and for an immediate; for a reference, what
/// [`object::prism_rt_object_release`] does.
///
/// # Safety
///
/// `word` must be a word whose reference, if it is one, the caller holds, on the thread that
/// allocated its object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_release(word: u64) {
    // The word is tested before anything is loaded through it.
    if is_reference(word) {
        object::release(word as *mut u8)
    }
}

/// [`prism_rt_word_release`] of the word the place at `place` holds: the drop glue of the
/// types `Any` and `Any?`.
///
/// # Safety
///
/// `place` must hold a word [`prism_rt_word_release`] accepts.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_release_at(place: *mut u64) {
    prism_rt_word_release(*place)
}

/// Traces the uniform word `word`: if it is an object reference, visits it, and if that
/// object is a part closure, also visits its owner so self-cycles through `Any` / `Any?`
/// properties (such as `m.any = m.bump`) are reported (D11 of `shared-function-values`).
///
/// # Safety
///
/// `word` must be 0, an immediate, or a reference to a live object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_trace(word: u64, visit: VisitFunction, context: *mut u8) {
    if is_reference(word) {
        let reference = word as *mut u8;
        visit(context, reference);
        if (*ObjectHeader::of(reference)).count & PART_FLAG != 0 {
            let owner = *reference.cast::<*mut u8>();
            if crate::object::should_visit_part_owner(owner as usize) {
                visit(context, owner);
            }
        }
    }
}

/// Writes to `destination` a copy of the word at `source` that owns what it holds: the clone
/// glue of the types `Any` and `Any?`. A reference is counted once more; `null` and an
/// immediate are copied.
///
/// # Safety
///
/// `source` must hold a word [`prism_rt_word_retain`] accepts, and `destination` must be valid
/// for a write of a word.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_clone_at(destination: *mut u64, source: *const u64) {
    let word = *source;
    prism_rt_word_retain(word);
    destination.write(word)
}

// Equality, hash and text.

/// `==` on two words (D11): Kotlin's `equals` on the values they hold. 1 when they are equal,
/// else 0.
///
/// 1. Identical words are equal: two `null`s, an immediate and itself, an object and itself.
/// 2. Otherwise `null` equals nothing, an immediate never equals an object, and two
///    immediates of different types differ. Two immediates of one type differ too, their
///    payloads being different, unless their type's equality says otherwise (a NaN and
///    another NaN of a type over `Float`).
/// 3. Two objects are equal when their descriptors match and the equality entry of the left
///    one says so: a box compares its number, an integer by value and a `Double` by its bits
///    with every NaN one value; a share compares its contents. So a box never equals a share,
///    nor a box of the other number type.
/// 4. An object whose descriptor has no equality entry equals only itself.
/// 5. An object of a class that overrides `equals` (bit 2 of its flags) is equal to what its
///    override says, whatever the right word holds (D15 of `interfaces-and-inheritance`).
///
/// # Safety
///
/// Both must be words whose references, if they are references, are to live objects.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_equals(left: u64, right: u64) -> u8 {
    if left == right {
        return 1;
    }
    let equal = crate::pending::nested(|| different_words_equal(left, right));
    if reaches_no_entry(left) {
        return u8::from(equal);
    }
    // An override that raised left its error: raised here, as the last action (D9 of
    // `kotlin-collections`).
    crate::pending::raise_pending();
    u8::from(equal)
}

/// `===` on two words (D16 of `classes`, D15 of `interfaces-and-inheritance`): 1 when they
/// hold one object, else 0. Two boxes of one number are one value, as for `==`; an object of
/// a class is only itself, whatever its `equals` says.
///
/// # Safety
///
/// As for [`prism_rt_word_equals`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_identical(left: u64, right: u64) -> u8 {
    if left == right {
        return 1;
    }
    if is_reference(left) {
        let descriptor = &*(*ObjectHeader::of(left as *mut u8)).descriptor;
        if descriptor.flags & (CLASS_FLAG | prism_object::CLOSURE_FLAG) != 0 {
            return 0;
        }
    }
    u8::from(different_words_equal(left, right))
}

/// [`prism_rt_word_equals`] of two words that are not identical.
pub(crate) unsafe fn different_words_equal(left: u64, right: u64) -> bool {
    if is_reference(left) {
        let descriptor = &*(*ObjectHeader::of(left as *mut u8)).descriptor;
        if descriptor.flags & EQUALS_TAKES_WORD_FLAG != 0 {
            if let Some(equals) = descriptor.equals {
                return equals(left as *const u8, right as *const u8) != 0;
            }
        }
    }
    if is_reference(left) && is_reference(right) {
        let left_descriptor = &*(*ObjectHeader::of(left as *mut u8)).descriptor;
        let right_descriptor = &*(*ObjectHeader::of(right as *mut u8)).descriptor;
        if !left_descriptor.matches(right_descriptor) {
            return false;
        }
        return match left_descriptor.equals {
            Some(equals) => equals(left as *const u8, right as *const u8) != 0,
            // Identity, and the two are not identical.
            None => false,
        };
    }
    if is_narrow(left) && is_narrow(right) && tag_of(left) == tag_of(right) {
        let id = id_of(tag_of(left));
        // The runtime's own kinds are compared by value: two different payloads differ, but
        // for two `Float` NaNs, which are one value.
        if id == FLOAT {
            return float_bits(payload(left)) == float_bits(payload(right));
        }
        if id < FIRST_ASSIGNED_ID {
            return false;
        }
        // An assigned type says itself whether two different payloads are one value.
        if let Some(equals) = type_registry::descriptor(id).and_then(|record| (*record).equals) {
            let (left, right) = (payload(left), payload(right));
            return equals(
                (&left as *const u32).cast::<u8>(),
                (&right as *const u32).cast::<u8>(),
            ) != 0;
        }
    }
    false
}

/// [`prism_rt_word_equals`] of the words at `left` and `right`: the equality glue of the types
/// `Any` and `Any?`.
///
/// # Safety
///
/// Both must hold words [`prism_rt_word_equals`] accepts.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_equals_at(left: *const u64, right: *const u64) -> u8 {
    prism_rt_word_equals(*left, *right)
}

/// [`prism_rt_word_identical`] of the words at `left` and `right`: how a composition compares
/// a kept value of an interface type, `Any` or `Any?` with the one it holds, as Compose's
/// strong skipping compares a value of an unstable type, by identity, except that a string and
/// a box of a number compare by value (`compose`, "Parameters That Can Be Kept").
///
/// # Safety
///
/// Both must hold words [`prism_rt_word_equals`] accepts.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_identical_at(left: *const u64, right: *const u64) -> u8 {
    prism_rt_word_identical(*left, *right)
}

/// `hashCode()` of the word at `value` (D11), an `Int`:
///
/// - 1231 or 1237 for a `Boolean` and the code for a `Char`, as Kotlin; the payload for the
///   other kinds of the runtime; through the hash entry of the registry's descriptor for an
///   immediate of an assigned id;
/// - through the hash entry of its descriptor for an object, which for a box is Kotlin's hash
///   of the number;
/// - for an object without a hash entry: a hash of its type's fingerprint when the descriptor
///   has an equality entry, so that two equal values have the same hash whatever the entry
///   compares, and otherwise a hash of its address, the identity hash;
/// - 0 for `null`.
///
/// # Safety
///
/// `value` must hold a word whose reference, if it is one, is to a live object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_hash(value: *const u64) -> i32 {
    let word = *value;
    let hash = crate::pending::nested(|| hash_of(word));
    if reaches_no_entry(word) {
        return hash;
    }
    crate::pending::raise_pending();
    hash
}

/// [`prism_rt_word_hash`] that leaves an error an override raised pending, for glue that owns
/// shares: it releases them and then raises with
/// [`crate::pending::prism_rt_raise_pending_releasing`] (D4 of `data-enum-sealed`).
///
/// # Safety
///
/// As for [`prism_rt_word_hash`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_hash_pending(value: *const u64) -> i32 {
    hash_of(*value)
}

/// [`prism_rt_word_to_string`] that leaves an error an override raised pending, as
/// [`prism_rt_word_hash_pending`]: the text `null` then, so that a template still reads a
/// string.
///
/// # Safety
///
/// As for [`prism_rt_word_to_string`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_to_string_pending(value: *const u64) -> *mut u8 {
    let text = word_text(*value);
    if text.is_null() {
        crate::string::object::NULL.share()
    } else {
        text
    }
}

/// Whether the equality and the hash of `word`, compared with any word, run no entry of a
/// type: `null`, and an immediate of one of the runtime's own kinds, compared and hashed by
/// value. Only an entry, which may be an override's adapter, leaves an error pending, so an
/// operation on such a word has none to raise and skips the thread's pending slot.
fn reaches_no_entry(word: u64) -> bool {
    !is_reference(word) && (!is_narrow(word) || id_of(tag_of(word)) < FIRST_ASSIGNED_ID)
}

pub(crate) unsafe fn hash_of(word: u64) -> i32 {
    if is_reference(word) {
        let descriptor = &*(*ObjectHeader::of(word as *mut u8)).descriptor;
        return match descriptor.hash {
            Some(hash) => hash(word as *const u8),
            // A class's default is the identity hash, as Kotlin's, even when it overrides
            // `equals` alone.
            None if descriptor.flags & CLASS_FLAG != 0 => fold(word),
            None if descriptor.equals.is_some() => hash_of_fingerprint(&descriptor.fingerprint),
            None => fold(word),
        };
    }
    if word == 0 {
        return 0;
    }
    if !is_narrow(word) {
        return fold(word);
    }
    let value = payload(word);
    match id_of(tag_of(word)) {
        BOOLEAN => hash_of_boolean(value != 0),
        FLOAT => float_bits(value) as i32,
        id if id < FIRST_ASSIGNED_ID => value as i32,
        // An entry of an enum class hashes as its table says (D9 of `data-enum-sealed`).
        id => match type_registry::descriptor(id) {
            Some(record) if (*record).flags & prism_object::ENUM_FLAG != 0 => {
                crate::enum_class::hash(record, value)
            }
            Some(record) => match (*record).hash {
                Some(hash) => hash((&value as *const u32).cast::<u8>()),
                None => value as i32,
            },
            None => value as i32,
        },
    }
}

/// A hash of a type's fingerprint: its first four bytes, which are as good as any four of a
/// cryptographic hash.
fn hash_of_fingerprint(fingerprint: &[u8; 32]) -> i32 {
    i32::from_le_bytes([
        fingerprint[0],
        fingerprint[1],
        fingerprint[2],
        fingerprint[3],
    ])
}

/// The text of the word at `value` (D11), `toString()`: a string the caller owns (D19 of
/// `strings-as-objects`):
///
/// - the text `print` writes for a `Boolean`, a `Char` and a boxed number;
/// - through the text entry of its descriptor for an object, and of the registry's descriptor
///   for an immediate of an assigned id;
/// - without a text entry, the descriptor's name, `@` and the hash in hexadecimal, Kotlin's
///   default;
/// - `null` for `null`.
///
/// # Safety
///
/// `value` must hold a word whose reference, if it is one, is to a live object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_to_string(value: *const u64) -> *mut u8 {
    // An override that raised returned no string and left its error, raised here as the last
    // action (D9 of `kotlin-collections`).
    let text = word_text(*value);
    crate::pending::raise_pending();
    text
}

/// [`prism_rt_word_to_string`] of `word`, before a pending error is raised.
pub(crate) unsafe fn word_text(word: u64) -> *mut u8 {
    if is_reference(word) {
        let descriptor = &*(*ObjectHeader::of(word as *mut u8)).descriptor;
        return match descriptor.text {
            Some(text) => text(word as *const u8),
            None => default_text_of(descriptor.name(), word),
        };
    }
    if word == 0 {
        return crate::string::object::NULL.share();
    }
    if !is_narrow(word) {
        return default_text("?", fold(word));
    }
    let value = payload(word);
    let id = id_of(tag_of(word));
    match id {
        BOOLEAN => crate::string::convert::bool_text(value != 0),
        CHAR => crate::string::entries::char_string(value),
        BYTE | SHORT | INT => owned_text(&crate::output::format_int(i64::from(value as i32))),
        FLOAT => owned_text(&crate::double::format_float(f32::from_bits(value))),
        _ => match type_registry::descriptor(id) {
            // An entry of an enum class prints its name (D9 of `data-enum-sealed`).
            Some(record) if (*record).flags & prism_object::ENUM_FLAG != 0 => {
                crate::enum_class::name(record, value)
            }
            Some(record) => match (*record).text {
                Some(text) => text((&value as *const u32).cast::<u8>()),
                None => default_text_of((*record).name(), word),
            },
            None => default_text("?", value as i32),
        },
    }
}

/// The identity hash of the word at `value`: for an object, a hash of its address, whatever
/// its class overrides, the inherited body of `hashCode()` (D15 of
/// `interfaces-and-inheritance`); for anything else, its hash.
///
/// # Safety
///
/// As for [`prism_rt_word_hash`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_identity_hash(value: *const u64) -> i32 {
    let word = *value;
    if is_reference(word) {
        fold(word)
    } else {
        hash_of(word)
    }
}

/// The default text of the word at `value`, a string the caller owns, the inherited body of
/// `toString()` (D15 of `interfaces-and-inheritance`): for an object, its type's name, `@` and
/// its `hashCode()` in hexadecimal, whatever its class's `toString()` says; for anything else,
/// its text.
///
/// # Safety
///
/// As for [`prism_rt_word_to_string`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_default_text(value: *const u64) -> *mut u8 {
    let word = *value;
    if is_reference(word) {
        let descriptor = &*(*ObjectHeader::of(word as *mut u8)).descriptor;
        let text = default_text_of(descriptor.name(), word);
        crate::pending::raise_pending();
        return text;
    }
    prism_rt_word_to_string(value)
}

/// Kotlin's default `toString()` of `word`, whose type is named `name`: the name, `@` and the
/// word's hash in hexadecimal. No string when an override of `hashCode` raised and left its
/// error pending, as a text entry that raised returns none: the caller raises it, and nothing
/// would release a text made past it.
unsafe fn default_text_of(name: &str, word: u64) -> *mut u8 {
    let hash = hash_of(word);
    if crate::pending::is_pending() {
        return std::ptr::null_mut();
    }
    default_text(name, hash)
}

/// Kotlin's default `toString()`: the type's name, `@` and the hash in hexadecimal.
fn default_text(name: &str, hash: i32) -> *mut u8 {
    owned_text(&format!("{}@{:x}", name, hash as u32))
}

// Tables (D8 and D9 of `interfaces-and-inheritance`).

/// The descriptor of a word that holds no object and whose type the registry does not know:
/// it has no tables, so an interface call on it fails.
static NO_TABLES_DESCRIPTOR: TypeDescriptor =
    TypeDescriptor::new("<no type>", 0, 1, runtime_fingerprint("<no type>"));

/// The descriptor that describes what `word` holds, for an interface call on a word that is
/// an immediate (D9 of `interfaces-and-inheritance`): the registry's record of the
/// immediate's type, whose directory is 0. Generated code reads an object's descriptor from
/// its header itself and calls this from a cold block for an immediate only.
///
/// # Safety
///
/// `word` must be a word whose reference, if it is one, is to a live object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_descriptor(word: u64) -> *const TypeDescriptor {
    if is_reference(word) {
        return (*ObjectHeader::of(word as *mut u8)).descriptor;
    }
    let record = if is_narrow(word) {
        type_registry::descriptor(id_of(tag_of(word)))
    } else {
        None
    };
    record.unwrap_or(&NO_TABLES_DESCRIPTOR)
}

/// Whether `word` holds an object of a class whose ancestor at depth `depth` has the id `id`
/// (D16 of `interfaces-and-inheritance`), for a depth the display does not hold: the ancestors
/// from depth 8 follow the class table. 1 when it does, else 0.
///
/// # Safety
///
/// `word` must be a word whose reference, if it is one, is to a live object whose
/// descriptor, when its directory word is not 0, is followed by its tables.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_class_is(word: u64, id: u64, depth: u32) -> u8 {
    if !is_reference(word) {
        return 0;
    }
    let descriptor = (*ObjectHeader::of(word as *mut u8)).descriptor;
    if (*descriptor).directory == 0 {
        return 0;
    }
    let tables = (descriptor as *const u8).add(prism_object::TABLES_OFFSET)
        as *const prism_object::ClassTables;
    if (*tables).depth < depth {
        return 0;
    }
    let depth = depth as usize;
    let ancestor = if depth < prism_object::DISPLAY_LENGTH {
        (*tables).display[depth]
    } else {
        let after_table = (descriptor as *const u8)
            .add(prism_object::CLASS_TABLE_OFFSET + 8 * (*tables).table_length as usize)
            as *const u64;
        *after_table.add(depth - prism_object::DISPLAY_LENGTH)
    };
    u8::from(ancestor == id)
}

// Type tests and the cast error.

/// Whether `word` holds an object of the type `descriptor` describes (D7): a reference whose
/// header's descriptor is `descriptor` or matches it, as the records of one type in two units,
/// or in two loads of a unit, do. 1 when it does, else 0. Generated code calls this when the
/// two addresses differ.
///
/// # Safety
///
/// `word` must be a word whose reference, if it is one, is to a live object, and `descriptor`
/// must point at a type descriptor.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_is(word: u64, descriptor: *const TypeDescriptor) -> u8 {
    if !is_reference(word) {
        return 0;
    }
    let found = &*(*ObjectHeader::of(word as *mut u8)).descriptor;
    u8::from(found.matches(&*descriptor))
}

/// Whether `word` holds a closure object whose canonical function-type fingerprint equals the
/// 32 bytes at `fingerprint` (D1 of `shared-function-values`). 1 when it does, else 0.
///
/// # Safety
///
/// `word` must be a word whose reference, if it is one, is to a live object, and `fingerprint`
/// must point at 32 readable bytes.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_word_is_function(word: u64, fingerprint: *const u8) -> u8 {
    if !is_reference(word) {
        return 0;
    }
    let found = &*(*ObjectHeader::of(word as *mut u8)).descriptor;
    if found.flags & prism_object::CLOSURE_FLAG == 0 {
        return 0;
    }
    let expected = &*(fingerprint as *const [u8; 32]);
    u8::from(found.fingerprint == *expected)
}

/// What a word holds, as the cast error names it: `null`, the name of the type of an
/// immediate, or the name in an object's descriptor.
pub(crate) unsafe fn held_name(word: u64) -> String {
    if is_reference(word) {
        return (*(*ObjectHeader::of(word as *mut u8)).descriptor)
            .name()
            .to_string();
    }
    if word == 0 {
        return "null".to_string();
    }
    let record = if is_narrow(word) {
        type_registry::descriptor(id_of(tag_of(word)))
    } else {
        None
    };
    match record {
        Some(record) => (*record).name().to_string(),
        None => "an unknown value".to_string(),
    }
}

// Box counts (D16).

/// How many box descriptors a thread counts apart; the boxes of any other go to one row.
const COUNTED_DESCRIPTORS: usize = 64;

/// The boxes a thread made while allocations were instrumented, per descriptor: a fixed
/// table, so that counting allocates nothing.
struct BoxCounts {
    rows: [(Cell<*const TypeDescriptor>, Cell<u64>); COUNTED_DESCRIPTORS],
    other: Cell<u64>,
}

thread_local! {
    static BOX_COUNTS: BoxCounts = const {
        BoxCounts {
            rows: [const { (Cell::new(std::ptr::null()), Cell::new(0)) }; COUNTED_DESCRIPTORS],
            other: Cell::new(0),
        }
    };
}

/// Counts one box of `descriptor` made by the calling thread. Called where an object is
/// allocated while allocations are instrumented (`--check-allocations`, `--frame-stats`), for
/// a descriptor with the box flag.
pub(crate) fn count_box(descriptor: *const TypeDescriptor) {
    // A thread that is ending has no table left: its boxes are not counted.
    let _ = BOX_COUNTS.try_with(|counts| {
        for (counted, count) in &counts.rows {
            if counted.get() == descriptor {
                return count.set(count.get() + 1);
            }
            if counted.get().is_null() {
                counted.set(descriptor);
                return count.set(1);
            }
        }
        counts.other.set(counts.other.get() + 1)
    });
}

/// The name of the row of boxes whose descriptors a thread's table had no room for.
pub const OTHER_BOXES: &str = "other";

/// The boxes the calling thread made since [`reset_box_counts`], while `--check-allocations`
/// or `--frame-stats` was on: the name of each number type and how many boxes of it were
/// made, sorted by name. Empty when none was made, or neither option was on. Descriptors
/// beyond the table's room are counted together as [`OTHER_BOXES`].
pub fn box_counts() -> Vec<(String, u64)> {
    let mut counts: Vec<(String, u64)> = Vec::new();
    BOX_COUNTS.with(|table| {
        for (counted, count) in &table.rows {
            if counted.get().is_null() {
                break;
            }
            if count.get() == 0 {
                continue;
            }
            // SAFETY: a counted descriptor is one an object was allocated with; the runtime's
            // are statics, and a unit's stay mapped while its program is.
            let name = unsafe { (*counted.get()).name() }.to_string();
            match counts.iter_mut().find(|(counted, _)| *counted == name) {
                Some((_, total)) => *total += count.get(),
                None => counts.push((name, count.get())),
            }
        }
        if table.other.get() > 0 {
            counts.push((OTHER_BOXES.to_string(), table.other.get()));
        }
    });
    counts.sort();
    counts
}

/// Forgets the boxes the calling thread counted.
pub fn reset_box_counts() {
    BOX_COUNTS.with(|table| {
        for (counted, count) in &table.rows {
            counted.set(std::ptr::null());
            count.set(0);
        }
        table.other.set(0);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_fingerprints_are_the_padded_names() {
        let fingerprint = runtime_fingerprint("Double");
        assert_eq!(&fingerprint[..20], b"prism-runtime:Double");
        assert!(fingerprint[20..].iter().all(|byte| *byte == 0));
        assert_ne!(
            long_descriptor().fingerprint,
            double_descriptor().fingerprint
        );
        assert!(!long_descriptor().matches(double_descriptor()));
    }

    #[test]
    fn hashes_of_numbers_are_kotlins() {
        // `1.5.hashCode()`, `7L.hashCode()`, `(-1L).hashCode()` and `Double.NaN.hashCode()`.
        let (one_and_a_half, seven, minus_one, nan) = (1.5f64, 7i64, -1i64, -f64::NAN);
        // SAFETY: each entry is given the address of a value of its type.
        unsafe {
            assert_eq!(
                double_hash((&one_and_a_half as *const f64).cast()),
                1073217536
            );
            assert_eq!(long_hash((&seven as *const i64).cast()), 7);
            assert_eq!(long_hash((&minus_one as *const i64).cast()), 0);
            assert_eq!(double_hash((&nan as *const f64).cast()), 2146959360);
        }
        assert_eq!(hash_of_boolean(true), 1231);
        assert_eq!(hash_of_boolean(false), 1237);
    }

    /// The detail of the error of a cast of `word` to the type named `target`, tested against
    /// `descriptor`, as its report gives it.
    ///
    /// # Safety
    ///
    /// As for [`crate::errors::prism_rt_raise_class_cast`].
    unsafe fn class_cast_detail(
        word: u64,
        descriptor: *const TypeDescriptor,
        target: &'static str,
    ) -> String {
        let error = crate::errors::class_cast_error(
            word,
            descriptor,
            target.as_ptr(),
            target.len(),
            std::ptr::null(),
        );
        let report = crate::errors::report_text(error);
        crate::object::prism_rt_object_release(error.0 as *mut u8);
        report
            .strip_suffix('\n')
            .expect("a cast error's report")
            .to_string()
    }

    /// The detail of the cast error (D7), for each kind of word.
    #[test]
    fn the_cast_error_names_what_it_found() {
        static TICKET: TypeDescriptor = TypeDescriptor::new("main::Ticket", 8, 8, [1; 32]);
        static CHANGED_TICKET: TypeDescriptor = TypeDescriptor::new("main::Ticket", 16, 8, [2; 32]);
        static INT_CONTENTS: TypeDescriptor = TypeDescriptor::new("Int", 8, 8, [3; 32]);
        let _lock = crate::allocation::test_lock();
        let null: *const TypeDescriptor = std::ptr::null();
        let no_site: *const Location = std::ptr::null();
        // SAFETY: the references are to live objects, released below.
        unsafe {
            assert_eq!(
                class_cast_detail(0, null, "Char"),
                "NullPointerException: null cannot be cast to non-null type Char"
            );
            assert_eq!(
                class_cast_detail(prism_object::word::narrow(CHAR, 99), null, "Double"),
                "ClassCastException: Char cannot be cast to Double"
            );
            assert_eq!(
                class_cast_detail(
                    prism_object::word::narrow(BOOLEAN, 1),
                    &TICKET,
                    "Rc<main::Ticket>"
                ),
                "ClassCastException: Boolean cannot be cast to Rc<main::Ticket>"
            );
            let double = prism_rt_box_double(1.5, no_site);
            assert_eq!(
                class_cast_detail(double, &TICKET, "Rc<main::Ticket>"),
                "ClassCastException: Double cannot be cast to Rc<main::Ticket>"
            );
            let ticket = object::allocate(&TICKET, no_site) as u64;
            assert_eq!(
                class_cast_detail(ticket, null, "Double"),
                "ClassCastException: main::Ticket cannot be cast to Double"
            );
            // An object of a type a reload changed: the same name, another definition.
            assert_eq!(
                class_cast_detail(ticket, &CHANGED_TICKET, "Rc<main::Ticket>"),
                "ClassCastException: main::Ticket of another definition cannot be cast to Rc<main::Ticket>"
            );
            // A box is not another definition of the share's contents that has its name.
            let integer = prism_rt_box_long(7, no_site);
            assert_eq!(
                class_cast_detail(integer, &INT_CONTENTS, "Rc<Int>"),
                "ClassCastException: Long cannot be cast to Rc<Int>"
            );
            // An immediate of an id nothing is published for, and a wide immediate.
            assert_eq!(
                class_cast_detail(prism_object::word::narrow(9, 1), null, "Char"),
                "ClassCastException: an unknown value cannot be cast to Char"
            );
            assert_eq!(
                class_cast_detail(0b111, null, "Char"),
                "ClassCastException: an unknown value cannot be cast to Char"
            );
            for word in [double, ticket, integer] {
                prism_rt_word_release(word);
            }
        }
    }

    #[test]
    fn the_text_of_a_default_object() {
        let _lock = crate::allocation::test_lock();
        // SAFETY: the text is a string the caller owns.
        let text = unsafe { crate::SharedString::from_owned(default_text("demo::Handle", -1)) };
        assert_eq!(text.view().bytes(), b"demo::Handle@ffffffff");
    }

    #[test]
    fn cell_descriptors_drop_and_trace_words() {
        let _lock = crate::allocation::test_lock();
        assert_eq!(scalar_cell_descriptor().object_size(), 24);
        assert_eq!(word_cell_descriptor().object_size(), 24);
        assert!(scalar_cell_descriptor().flags & NO_CYCLE_FLAG != 0);
        assert!(word_cell_descriptor().flags & NO_CYCLE_FLAG == 0);

        crate::start(Vec::new(), true);
        let no_site = std::ptr::null();
        // SAFETY: cells are allocated with their static descriptors and initialized before release.
        unsafe {
            let scalar_cell = object::allocate(scalar_cell_descriptor(), no_site);
            *scalar_cell.cast::<i32>() = 42;
            assert_eq!(*scalar_cell.cast::<i32>(), 42);
            object::release(scalar_cell);

            let word_cell = object::allocate(word_cell_descriptor(), no_site);
            let boxed = prism_rt_box_long(99, no_site);
            *word_cell.cast::<u64>() = boxed;
            // Trace visits the held reference.
            unsafe extern "C" fn collect(context: *mut u8, reference: *mut u8) {
                let seen = &mut *context.cast::<Vec<*mut u8>>();
                seen.push(reference);
            }
            let mut seen: Vec<*mut u8> = Vec::new();
            (word_cell_descriptor().trace.unwrap())(
                word_cell,
                collect,
                (&mut seen as *mut Vec<*mut u8>).cast::<u8>(),
            );
            assert_eq!(seen, vec![boxed as *mut u8]);
            // Releasing the cell releases the held boxed Long too.
            object::release(word_cell);

            // A word cell holding null (0) or an immediate traces and drops nothing.
            let immediate_cell = object::allocate(word_cell_descriptor(), no_site);
            *immediate_cell.cast::<u64>() = prism_object::word::narrow(INT, 7);
            seen.clear();
            (word_cell_descriptor().trace.unwrap())(
                immediate_cell,
                collect,
                (&mut seen as *mut Vec<*mut u8>).cast::<u8>(),
            );
            assert!(seen.is_empty());
            object::release(immediate_cell);
        }
        assert_eq!(crate::allocation_statistics().live_allocations, 0);
        assert_eq!(crate::finish(), 0);
        crate::start(Vec::new(), false);
    }

    #[test]
    fn word_is_function_checks_closure_flag_and_fingerprint() {
        static CLOSURE_A: TypeDescriptor = TypeDescriptor {
            flags: prism_object::CLOSURE_FLAG | NO_CYCLE_FLAG,
            ..TypeDescriptor::new("() -> Int", 0, 8, [0x11; 32])
        };
        static CLOSURE_B: TypeDescriptor = TypeDescriptor {
            flags: prism_object::CLOSURE_FLAG | NO_CYCLE_FLAG,
            ..TypeDescriptor::new("() -> Int", 0, 8, [0x11; 32])
        };
        static CLOSURE_OTHER: TypeDescriptor = TypeDescriptor {
            flags: prism_object::CLOSURE_FLAG | NO_CYCLE_FLAG,
            ..TypeDescriptor::new("(Int) -> Int", 0, 8, [0x22; 32])
        };
        static NOT_A_CLOSURE: TypeDescriptor = TypeDescriptor::new("Fake", 0, 8, [0x11; 32]);
        let _lock = crate::allocation::test_lock();
        let no_site = std::ptr::null();
        // SAFETY: each object is allocated with a valid static descriptor and released below.
        unsafe {
            let a = object::allocate(&CLOSURE_A, no_site) as u64;
            let b = object::allocate(&CLOSURE_B, no_site) as u64;
            let other = object::allocate(&CLOSURE_OTHER, no_site) as u64;
            let fake = object::allocate(&NOT_A_CLOSURE, no_site) as u64;
            let fp_int = [0x11u8; 32];
            let fp_other = [0x22u8; 32];
            assert_eq!(prism_rt_word_is_function(0, fp_int.as_ptr()), 0);
            assert_eq!(
                prism_rt_word_is_function(prism_object::word::narrow(INT, 1), fp_int.as_ptr()),
                0
            );
            assert_eq!(prism_rt_word_is_function(a, fp_int.as_ptr()), 1);
            assert_eq!(prism_rt_word_is_function(b, fp_int.as_ptr()), 1);
            assert_eq!(prism_rt_word_is_function(other, fp_int.as_ptr()), 0);
            assert_eq!(prism_rt_word_is_function(other, fp_other.as_ptr()), 1);
            assert_eq!(prism_rt_word_is_function(fake, fp_int.as_ptr()), 0);
            // Distinct closure descriptors still never match via `TypeDescriptor::matches`.
            assert!(!CLOSURE_A.matches(&CLOSURE_B));
            for word in [a, b, other, fake] {
                prism_rt_word_release(word);
            }
        }
    }
}
