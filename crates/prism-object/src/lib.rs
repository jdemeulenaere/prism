//! `prism-object`: the layout of Prism objects (D1 to D3 and D12 of `object-headers`).
//!
//! This crate holds `#[repr(C)]` types, constants and pointer arithmetic, and nothing that
//! allocates, counts or destroys: that is `prism-runtime`'s (`object.rs`). It depends on
//! nothing, not even `std`, so that generated code, the runtime crates and foreign libraries
//! take the layout from one place, and a library that defines type descriptors of its own never
//! links the runtime.
//!
//! # An object
//!
//! ```text
//! allocation:  [padding] [count word] [descriptor] [contents ...]
//!                         -16          -8           ^ the reference
//! ```
//!
//! An object is its contents preceded by a 16-byte [`ObjectHeader`]: the count word, then the
//! address of a [`TypeDescriptor`] of the contents' type, which never changes while the object
//! lives. A reference to the object is the address of its contents. The allocation is aligned
//! to the larger of 16 and the contents' alignment, so a reference is a non-zero multiple of
//! [`OBJECT_ALIGNMENT`]: its low four bits are zero, which leaves them to tell a reference
//! from an immediate in a uniform word.
//!
//! # The count word
//!
//! | Bits | Meaning |
//! |---|---|
//! | 63 | [`PART_BIT`]: sign bit set on part closures so signed inline release routes to runtime |
//! | 16 to 62 | the number of references; one reference is [`ONE_REFERENCE`] |
//! | 10 to 15 | zero, reserved |
//! | 9 | [`PART_FLAG`]: a part closure whose capture at offset 0 is its uncounted owner |
//! | 8 | [`FRAME_BIT`]: a closure object in the frame of the function that built it |
//! | 4 to 7 | reserved ([`COLLECTOR_MASK`]); no cycle collector exists (D-024) |
//! | 3 | [`DESTROYING_BIT`]: the object's drop entry is running |
//! | 2 | [`SHARED_BIT`]: immutable and shared between threads, reserved |
//! | 1 | [`WEAK_BIT`]: a weak cell exists for the object (`weak-references` D1) |
//! | 0 | [`STATIC_BIT`]: static data, never destroyed and never freed |
//!
//! Taking a reference adds [`ONE_REFERENCE`]; giving one up subtracts it, and the object is
//! destroyed when the word is then below [`ONE_REFERENCE`], one unsigned comparison that
//! ignores the flags. Counting never changes a flag. The word is read and written only on the
//! thread that allocated the object.
//!
//! An object in a frame ([`FRAME_BIT`], [`closure`]) starts with the count of a static object,
//! so giving up a reference to it destroys nothing and needs no test; keeping one is a share
//! that reads the flag and promotes the object to the heap.
//!
//! # Words
//!
//! A value whose type is not known where it is used (an `Any`, later a type parameter) is a
//! 64-bit word ([`word`]): 0 for `null`, a reference, or a narrow immediate, which carries a
//! 32-bit value and the id of its type. The module holds the encoding's constants, which
//! generated code, the runtime crates and bindings all take from here.
//!
//! # Versions
//!
//! [`OBJECT_LAYOUT_VERSION`] changes whenever the header, the count word or an existing field
//! of the descriptor changes; [`RUNTIME_TABLE_VERSION`] rises with each entry appended to the
//! [`RuntimeTable`]. A library built against table version `v` and layout `l` accepts a table
//! whose `version` is at least `v` and whose `object_layout` is `l`
//! ([`RuntimeTable::is_compatible`]).

#![cfg_attr(not(test), no_std)]

pub mod closure;
pub mod data_class;
pub mod foreign;

/// The version of the object layout: the header, the count word and the fields of
/// [`TypeDescriptor`], [`Location`] and [`RuntimeTable`] that exist. It changes with any
/// incompatible change to one of them.
pub const OBJECT_LAYOUT_VERSION: u32 = 7;

/// The version of the [`RuntimeTable`]: it rises by one with each entry appended.
pub const RUNTIME_TABLE_VERSION: u32 = 3;

/// The size of an object's header, in bytes: the contents start this far after the count word.
pub const HEADER_SIZE: usize = 16;

/// What every reference is a multiple of: the least alignment of an object's allocation.
pub const OBJECT_ALIGNMENT: usize = 16;

/// The lowest bit of the count in a count word.
pub const COUNT_SHIFT: u32 = 16;

/// One reference in a count word: what taking a reference adds and giving one up subtracts.
pub const ONE_REFERENCE: u64 = 1 << COUNT_SHIFT;

/// The flag of a static object, which is never destroyed and never freed.
pub const STATIC_BIT: u64 = 1 << 0;

/// The flag of an object a weak cell refers to (`weak-references` D1): set while a weak cell
/// pointing at the object exists in the thread's weak table, and cleared when either the object
/// is destroyed or the last reference to its weak cell is released.
pub const WEAK_BIT: u64 = 1 << 1;

/// The flag of an immutable object shared between threads. Reserved: nothing sets it yet.
pub const SHARED_BIT: u64 = 1 << 2;

/// The flag of an object whose drop entry is running: its count is one meanwhile, so that a
/// reference taken and given up during its own destruction does not destroy it again.
pub const DESTROYING_BIT: u64 = 1 << 3;

/// Bits 4 to 7 of a count word: permanently reserved (D-024: no cycle collector exists;
/// generated code and the runtime leave these bits zero).
pub const COLLECTOR_MASK: u64 = 0xF0;

/// The flag of a closure object in the frame of the function that built it
/// ([`closure`]): never destroyed and never freed, like a static object, and promoted to the
/// heap by the share that keeps it.
pub const FRAME_BIT: u64 = 1 << 8;

/// The flag of a part closure (D11 of `shared-function-values`, D-024): a heap closure object
/// whose capture at offset 0 is an uncounted reference to its owner object. Taking an outside
/// reference to it also retains its owner, and releasing an outside reference also releases its
/// owner. Placed at bit 9 beside [`FRAME_BIT`] so retaining tests `FRAME_BIT | PART_FLAG` in
/// one instruction (`0x300`) and never confuses a 47-bit count overflow with a part closure.
pub const PART_FLAG: u64 = 1 << 9;

/// The sign bit set alongside [`PART_FLAG`] on every part closure so generated code's inline
/// release (`(count as i64) >= 2 * ONE_REFERENCE`) routes part closures to the runtime with
/// zero extra instructions on non-part objects.
pub const PART_BIT: u64 = 1 << 63;

/// The flag bits stored below the reference count (bits 0 to 9). Bits 10 to 15 are zero.
pub const LOW_FLAGS_MASK: u64 = 0x3FF;

/// Every flag bit of a count word: [`LOW_FLAGS_MASK`] and [`PART_BIT`].
pub const FLAGS_MASK: u64 = LOW_FLAGS_MASK | PART_BIT;

/// The count word a static object starts with: a count of 2 to the power 46 and
/// [`STATIC_BIT`], so that taking and giving up references to it needs no test.
pub const STATIC_COUNT_WORD: u64 = (1 << 62) | STATIC_BIT;

/// The count word a closure object in a frame is built with: a static object's, so that its
/// release needs no test, and [`FRAME_BIT`].
pub const FRAME_COUNT_WORD: u64 = STATIC_COUNT_WORD | FRAME_BIT;

/// The count word of a new object: one reference and no flag.
pub const NEW_COUNT_WORD: u64 = ONE_REFERENCE;

/// The count word of a new part closure: one reference, [`PART_FLAG`] and [`PART_BIT`].
pub const NEW_PART_COUNT_WORD: u64 = ONE_REFERENCE | PART_FLAG | PART_BIT;

/// The count word of an object while its drop entry runs: one reference and
/// [`DESTROYING_BIT`].
pub const DESTROYING_COUNT_WORD: u64 = ONE_REFERENCE | DESTROYING_BIT;

/// The number of references a count word holds.
pub const fn reference_count(word: u64) -> u64 {
    (word & !PART_BIT) >> COUNT_SHIFT
}

/// The header of an object, right before its contents.
#[repr(C)]
#[derive(Debug)]
pub struct ObjectHeader {
    /// The count word: the number of references and the flags.
    pub count: u64,
    /// The descriptor of the contents' type, written once when the object is made.
    pub descriptor: *const TypeDescriptor,
}

impl ObjectHeader {
    /// The header of the object `reference` refers to.
    ///
    /// # Safety
    ///
    /// `reference` must be a reference to an object: the address of its contents.
    #[inline(always)]
    pub const unsafe fn of(reference: *mut u8) -> *mut ObjectHeader {
        reference.sub(HEADER_SIZE) as *mut ObjectHeader
    }

    /// The contents of the object whose header is `header`: its reference.
    ///
    /// # Safety
    ///
    /// `header` must be the header of an object.
    #[inline(always)]
    pub const unsafe fn contents(header: *mut ObjectHeader) -> *mut u8 {
        (header as *mut u8).add(HEADER_SIZE)
    }
}

/// Drops a value of the descriptor's type in place, hooks included, without freeing the memory
/// that holds it.
pub type DropEntry = unsafe extern "C" fn(value: *mut u8);

/// What a trace entry calls with each reference a value holds, and the context it was given.
pub type VisitFunction = unsafe extern "C" fn(context: *mut u8, reference: *mut u8);

/// Calls `visit` with `context` and each reference the value at `value` holds that is not
/// null, once, without entering the objects they refer to.
pub type TraceEntry =
    unsafe extern "C" fn(value: *const u8, visit: VisitFunction, context: *mut u8);

/// The type's `==` on the two values at `left` and `right`: 1 when they are equal, else 0.
pub type EqualsEntry = unsafe extern "C" fn(left: *const u8, right: *const u8) -> u8;

/// The type's `hashCode()` of the value at `value`, in the low 32 bits of the result: an entry
/// may be compiled code that returns a wider integer holding the hash.
pub type HashEntry = unsafe extern "C" fn(value: *const u8) -> i32;

/// The text of the value at `value`: a reference to a string, which the caller owns (D19 of
/// `strings-as-objects`), the machine signature of a compiled function from a borrowed value
/// to a `String`.
pub type TextEntry = unsafe extern "C" fn(value: *const u8) -> *mut u8;

/// The flag of a descriptor whose values can be part of no reference cycle: they hold neither
/// a reference, a word nor a function value, so nothing needs to trace them.
pub const NO_CYCLE_FLAG: u32 = 1 << 0;

/// The flag of a descriptor of boxes: objects that stand for a value (a 64-bit number) and
/// have no identity.
pub const BOX_FLAG: u32 = 1 << 1;

/// The flag of a descriptor whose equality entry takes any word as its second argument (D15 of
/// `interfaces-and-inheritance`): a class's `equals` override, reached through the unit's
/// adapter.
pub const EQUALS_TAKES_WORD_FLAG: u32 = 1 << 2;

/// The flag of a descriptor of a class (D19 of `classes`): its fingerprint names the class and
/// says nothing of its properties, so two class descriptors with one fingerprint describe one
/// type whatever sizes they give. A unit that only tests for a class of another unit defines
/// its descriptor with no size.
pub const CLASS_FLAG: u32 = 1 << 3;

/// The flag of a descriptor whose objects have a size of their own (D19 of
/// `strings-as-objects`): the allocation of one is not [`TypeDescriptor::object_size`] but what
/// its contents say, by the descriptor's [`variable_kind`](TypeDescriptor::variable_kind). Only
/// the runtime defines such descriptors.
pub const VARIABLE_SIZE_FLAG: u32 = 1 << 4;

/// The flag of a descriptor whose objects are values without identity (D14 of
/// `strings-as-objects`): `===` on two of them is `==`. Strings have it, and boxes with
/// [`BOX_FLAG`].
pub const VALUE_FLAG: u32 = 1 << 5;

/// The flag of a descriptor of an enum class (D9 of `data-enum-sealed`): its values are the
/// narrow immediates of its type id, whose payload is an entry's ordinal, and the descriptor is
/// followed in memory by the enum class's static table ([`enum_table`]), from which the
/// runtime answers `hashCode()` and `toString()` of an entry and `valueOf`. Two different
/// payloads are two entries, so it has no equality entry.
pub const ENUM_FLAG: u32 = 1 << 6;

/// The flag of a descriptor of a closure (D1 of `shared-function-values`): its objects are
/// what function values refer to, and the descriptor is followed in memory by the closure's
/// table ([`closure::ClosureTable`]), whose first word is the address of the slot of the
/// closure's code.
pub const CLOSURE_FLAG: u32 = 1 << 7;

/// The flag of a descriptor followed by a pointer to a [`TraceFieldTable`] naming its traced
/// properties or captures (D4 of `cycle-reports`). Set only when cycle reporting is enabled;
/// absent (zero bytes emitted) otherwise.
pub const FIELD_NAMES_FLAG: u32 = 1 << 8;

/// Slot kind in [`TraceField::flags`] (low 8 bits): direct non-null or nullable object pointer
/// (`*const *mut u8`), including direct class function properties.
pub const TRACE_SLOT_POINTER: u32 = 0;

/// Slot kind in [`TraceField::flags`]: 64-bit uniform word (`Any`, `Any?`, interface, generic `T`).
pub const TRACE_SLOT_WORD: u32 = 1;

/// Slot kind in [`TraceField::flags`]: function value in an outside position (struct, enum, box),
/// traced through `prism_rt_trace_function_outside`.
pub const TRACE_SLOT_FUNCTION_OUTSIDE: u32 = 2;

/// Slot kind in [`TraceField::flags`]: nested aggregate (struct, enum, tagged nullable, heap box)
/// traced by [`TraceField::sub_trace`].
pub const TRACE_SLOT_GLUE: u32 = 3;

/// Mask for the slot kind stored in the low 8 bits of [`TraceField::flags`].
pub const TRACE_SLOT_KIND_MASK: u32 = 0xFF;

/// Flag in [`TraceField::flags`]: the property's declared type is a nullable class or interface
/// (eligible for D3's `@Weak` suggestion).
pub const TRACE_FIELD_NULLABLE_REF: u32 = 1 << 8;

/// Flag in [`TraceField::flags`]: the capture is a lambda's capture of `this` (for D3's
/// `@Weak { ... }` suggestion).
pub const TRACE_FIELD_THIS_CAPTURE: u32 = 1 << 9;

/// Byte size of [`TraceFieldTable`] header before its trailing [`TraceField`] array.
pub const TRACE_FIELD_TABLE_HEADER_SIZE: usize = 24;

/// Byte offset of [`TraceFieldTable::super_table`].
pub const TRACE_FIELD_TABLE_SUPER_TABLE_OFFSET: usize = 0;

/// Byte offset of [`TraceFieldTable::super_trace_slot`].
pub const TRACE_FIELD_TABLE_SUPER_TRACE_SLOT_OFFSET: usize = 8;

/// Byte offset of [`TraceFieldTable::base_offset`].
pub const TRACE_FIELD_TABLE_BASE_OFFSET_OFFSET: usize = 16;

/// Byte offset of [`TraceFieldTable::field_count`].
pub const TRACE_FIELD_TABLE_FIELD_COUNT_OFFSET: usize = 20;

/// Byte size of one [`TraceField`] record.
pub const TRACE_FIELD_SIZE: usize = 32;

/// Static metadata naming the traced properties or captures of a class, struct, or closure
/// descriptor (D4 of `cycle-reports`), followed immediately in memory by `field_count`
/// [`TraceField`] records in trace order.
#[repr(C)]
#[derive(Debug)]
pub struct TraceFieldTable {
    /// For a subclass whose superclass is another unit's class and also carries a
    /// [`TraceFieldTable`], points at that superclass's table (resolved by the linker); null
    /// otherwise.
    pub super_table: *const TraceFieldTable,
    /// For a subclass whose superclass is another unit's class, points at the superclass's
    /// `<super>#trace#slot` function-table slot so superclass references are still traced when
    /// `super_table` is null (for example, a precompiled library superclass such as `Exception`).
    pub super_trace_slot: *const usize,
    /// Byte offset where this table's own fields begin in the object's contents: 0 for root
    /// classes, same-unit subclasses, structs, and closures; patched by the linker with the
    /// foreign superclass's base size (rounded up to 8) for subclasses of another unit's class.
    pub base_offset: u32,
    /// Number of [`TraceField`] records immediately following this header.
    pub field_count: u32,
}

// SAFETY: a `TraceFieldTable` is immutable static data for the life of the JIT module.
unsafe impl Sync for TraceFieldTable {}
unsafe impl Send for TraceFieldTable {}

impl TraceFieldTable {
    /// The [`TraceField`] records that immediately follow this header in memory.
    ///
    /// # Safety
    ///
    /// `self` must be followed by `self.field_count` initialized [`TraceField`] records.
    pub unsafe fn fields(&self) -> &[TraceField] {
        let start = (self as *const TraceFieldTable).add(1).cast::<TraceField>();
        core::slice::from_raw_parts(start, self.field_count as usize)
    }
}

/// One traced property or capture in a [`TraceFieldTable`].
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TraceField {
    /// UTF-8 name bytes of the property or capture (static read-only data).
    pub name: *const u8,
    /// Byte length of `name`.
    pub name_length: usize,
    /// Offset of the field from `object_reference + table.base_offset`.
    pub offset: u32,
    /// Slot kind in the low 8 bits ([`TRACE_SLOT_KIND_MASK`]) plus `TRACE_FIELD_*` flags.
    pub flags: u32,
    /// For [`TRACE_SLOT_GLUE`]: the trace glue entry taking `field_address`; null otherwise.
    pub sub_trace: Option<TraceEntry>,
}

// SAFETY: a `TraceField` points only at immutable static data and function code.
unsafe impl Sync for TraceField {}
unsafe impl Send for TraceField {}

impl TraceField {
    /// The UTF-8 name of this field, or `""` when empty or invalid UTF-8.
    ///
    /// # Safety
    ///
    /// `self.name` must point at `self.name_length` readable bytes (or be null when
    /// `self.name_length == 0`).
    pub unsafe fn name(&self) -> &str {
        if self.name.is_null() || self.name_length == 0 {
            return "";
        }
        core::str::from_utf8(core::slice::from_raw_parts(self.name, self.name_length)).unwrap_or("")
    }
}

/// Returns the [`TraceFieldTable`] attached to `descriptor` when [`FIELD_NAMES_FLAG`] is set,
/// or null otherwise.
///
/// # Safety
///
/// `descriptor` must point at a valid [`TypeDescriptor`] laid out by `prism-codegen` (with its
/// trailing table pointer when [`FIELD_NAMES_FLAG`] is set).
pub unsafe fn trace_field_table(descriptor: *const TypeDescriptor) -> *const TraceFieldTable {
    let record = &*descriptor;
    if record.flags & FIELD_NAMES_FLAG == 0 {
        return core::ptr::null();
    }
    let offset = if record.flags & CLASS_FLAG != 0 {
        let depth = *(descriptor.cast::<u8>().add(TABLES_OFFSET).cast::<u32>()) as usize;
        let table_len = *(descriptor.cast::<u8>().add(TABLES_OFFSET + 4).cast::<u32>()) as usize;
        let deep = (depth + 1).saturating_sub(DISPLAY_LENGTH);
        CLASS_TABLE_OFFSET + 8 * table_len + 8 * deep
    } else if record.flags & CLOSURE_FLAG != 0 {
        let capture_count = (*closure::ClosureTable::of(descriptor)).capture_count as usize;
        closure::descriptor_size(capture_count)
    } else {
        core::mem::size_of::<TypeDescriptor>()
    };
    *(descriptor
        .cast::<u8>()
        .add(offset)
        .cast::<*const TraceFieldTable>())
}

/// The static table of an enum class, which follows its descriptor ([`ENUM_FLAG`]), at
/// [`enum_table::OFFSET`] from the descriptor's address, all words little-endian:
///
/// | Offset | Contents |
/// |---|---|
/// | 0 | the number of entries `n`, 32 bits, then 32 reserved bits |
/// | 8 | a reference to a static string object, the enum class's qualified name (`probe.Plain`) |
/// | 16 | `n` references to static string objects, each entry's name, in order |
/// | 16 + 8n | `n` 32-bit hashes, each the hash of `<qualified name>.<entry name>` |
pub mod enum_table {
    /// Where the table starts, from the address of its descriptor.
    pub const OFFSET: usize = core::mem::size_of::<super::TypeDescriptor>();
    /// The number of entries, from the table's start.
    pub const COUNT: usize = 0;
    /// The qualified name.
    pub const QUALIFIED_NAME: usize = 8;
    /// The first entry's name.
    pub const NAMES: usize = 16;

    /// Where the first hash is, for `count` entries.
    pub const fn hashes(count: usize) -> usize {
        NAMES + 8 * count
    }

    /// The size of the table of `count` entries, a multiple of 8.
    pub const fn size(count: usize) -> usize {
        (hashes(count) + 4 * count).div_ceil(8) * 8
    }
}

/// The [`variable_kind`](TypeDescriptor::variable_kind) of strings: the contents are a
/// [`StringContents`], the text and its index, [`string_contents_size`] bytes in all.
pub const VARIABLE_KIND_STRING: u32 = 1;

/// The start of a string object's contents (D2 of `strings-as-objects`): what a string
/// reference points at. The text's bytes follow, padded with zero bytes to a multiple of 4
/// from the reference, then, for text that is not ASCII and longer than [`STRING_STRIDE`]
/// units, its index: `(length - 1) / STRING_STRIDE` entries of 32 bits ([`string_index_count`]).
///
/// The text is generalized UTF-8: UTF-8 for every scalar value, and the three bytes
/// `ED A0..BF 80..BF` for a surrogate that is not half of a pair. A high surrogate is never
/// stored before a low one as two such sequences: where they meet, the four-byte scalar is
/// written. So two strings hold the same UTF-16 units exactly when they hold the same bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StringContents {
    /// The byte length of the text, with [`STRING_SURROGATE_BIT`] set when it holds a lone
    /// surrogate (so its bytes are not valid UTF-8). The text is ASCII exactly when this word
    /// equals [`length`](StringContents::length).
    pub bytes: u32,
    /// The length of the text in UTF-16 units.
    pub length: u32,
}

/// The bit of [`StringContents::bytes`] set when the text holds a lone surrogate.
pub const STRING_SURROGATE_BIT: u32 = 1 << 31;

/// How many UTF-16 units one entry of a string's index covers: entry `k`, from 1, is the byte
/// offset of the scalar value that holds unit `STRING_STRIDE * k`, with
/// [`STRING_INDEX_LOW_HALF`] set when that unit is the low half of a pair.
pub const STRING_STRIDE: u32 = 64;

/// The bit of an index entry set when its unit is the low surrogate of a four-byte scalar
/// value, which then starts one unit earlier.
pub const STRING_INDEX_LOW_HALF: u32 = 1 << 31;

/// The offset of the text from a string reference.
pub const STRING_TEXT_OFFSET: usize = 8;

/// The largest byte length of a string's text, the largest `Int`.
pub const STRING_MAXIMUM_BYTES: usize = 0x7FFF_FFFF;

/// The byte length of a string's text, from its contents' first word.
#[inline(always)]
pub const fn string_byte_length(bytes: u32) -> usize {
    (bytes & !STRING_SURROGATE_BIT) as usize
}

/// The number of index entries of a string whose contents' words are `bytes` and `length`: none
/// for ASCII text and for text of at most [`STRING_STRIDE`] units.
#[inline(always)]
pub const fn string_index_count(bytes: u32, length: u32) -> usize {
    if bytes == length || length <= STRING_STRIDE {
        0
    } else {
        ((length - 1) / STRING_STRIDE) as usize
    }
}

/// The offset of a string's index from its reference: after the text, padded to 4.
#[inline(always)]
pub const fn string_index_offset(bytes: u32) -> usize {
    STRING_TEXT_OFFSET + string_byte_length(bytes).div_ceil(4) * 4
}

/// The size of a string object's contents, from its two words: the words, the text padded to
/// a multiple of 4, and the index. One function, which allocation and free both call, so that
/// an object is freed with the size it was allocated with. Its allocation is
/// [`HEADER_SIZE`] more.
#[inline(always)]
pub const fn string_contents_size(bytes: u32, length: u32) -> usize {
    string_index_offset(bytes) + 4 * string_index_count(bytes, length)
}

/// The [`variable_kind`](TypeDescriptor::variable_kind) of arrays (D3 of `kotlin-collections`):
/// the contents are an [`ArrayContents`] and the elements, [`array_contents_size`] bytes in
/// all.
pub const VARIABLE_KIND_ARRAY: u32 = 2;

/// The start of an array object's contents (D3 of `kotlin-collections`): what an array
/// reference points at. The elements follow at [`ARRAY_ELEMENTS_OFFSET`], `length` of them, of
/// the one kind fixed when the array was made: words of 8 bytes ([`ARRAY_WORD_KIND`]), which
/// the array holds a reference each to, or 32-bit integers ([`ARRAY_INT_KIND`]). An array
/// never changes its length: a longer one is made and the old released.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrayContents {
    /// The number of elements, at most [`ARRAY_MAXIMUM_LENGTH`].
    pub length: u32,
    /// [`ARRAY_WORD_KIND`] or [`ARRAY_INT_KIND`].
    pub kind: u32,
}

/// The kind of an array of words: 8 bytes each, released and traced with the array.
pub const ARRAY_WORD_KIND: u32 = 1;

/// The kind of an array of 32-bit integers: 4 bytes each, nothing to release.
pub const ARRAY_INT_KIND: u32 = 2;

/// The offset of an array's first element from its reference.
pub const ARRAY_ELEMENTS_OFFSET: usize = 8;

/// The offset of an array's length from its reference.
pub const ARRAY_LENGTH_OFFSET: usize = 0;

/// The largest length of an array, the largest `Int` (D-017: sizes and indices are `Int`).
pub const ARRAY_MAXIMUM_LENGTH: usize = 0x7FFF_FFFF;

/// The size of one element of an array of `kind`: 8 for words, 4 for integers.
#[inline(always)]
pub const fn array_element_size(kind: u32) -> usize {
    if kind == ARRAY_INT_KIND {
        4
    } else {
        8
    }
}

/// The size of the contents of an array of `kind` holding `length` elements: its two words and
/// its elements, padded to a multiple of 8. One function, which allocation and free both call,
/// so that an array is freed with the size it was allocated with. It cannot overflow: a length
/// is at most [`ARRAY_MAXIMUM_LENGTH`], so the size is under 2^35. Its allocation is
/// [`HEADER_SIZE`] more.
#[inline(always)]
pub const fn array_contents_size(kind: u32, length: u32) -> usize {
    let elements = length as usize * array_element_size(kind);
    ARRAY_ELEMENTS_OFFSET + elements.div_ceil(8) * 8
}

/// The fields of an `ArrayList` object (`/prism/collections/array_list`), in the order the
/// compiler lays the class out, which code that does not import the class's file reads through
/// this contract rather than the class's layout (D6, D7 and D14 of `kotlin-collections`,
/// owner's decision 9): the `for` loop's index form and the inline `get` and `size` on an
/// interface receiver, after the class-id test, and the toolkit's Rust side. A test of the CLI
/// compares these offsets with the compiler's layout of the class, so that a change of the
/// class's properties fails a test, not a run.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrayListContents {
    /// A reference to the list's word array, never null: the runtime's static empty array
    /// until the first element is added. Its length is at least `length`.
    pub storage: *mut u8,
    /// The number of elements in use, at most the array's length.
    pub length: i32,
    /// Kotlin's `modCount`: changed by every structural change.
    pub modifications: i32,
}

/// The module of `ArrayList`'s file, from which, with its name, its class id is derived
/// (D-019).
pub const ARRAY_LIST_MODULE: &str = "prism/collections/array_list";

/// The name of the class `ArrayList`.
pub const ARRAY_LIST_NAME: &str = "ArrayList";

/// The entry of `ArrayList`'s display that holds its own id: its depth, 0, since it extends no
/// class. `ArrayList` is final, so an object whose display holds its id there is one.
pub const ARRAY_LIST_DISPLAY_DEPTH: usize = 0;

/// The offset of [`ArrayListContents::storage`] from an `ArrayList`'s reference.
pub const ARRAY_LIST_STORAGE_OFFSET: usize = core::mem::offset_of!(ArrayListContents, storage);

/// The offset of [`ArrayListContents::length`] from an `ArrayList`'s reference.
pub const ARRAY_LIST_LENGTH_OFFSET: usize = core::mem::offset_of!(ArrayListContents, length);

/// The offset of [`ArrayListContents::modifications`] from an `ArrayList`'s reference.
pub const ARRAY_LIST_MODIFICATIONS_OFFSET: usize =
    core::mem::offset_of!(ArrayListContents, modifications);

/// The module of `Throwable`'s file (`/prism/core/exceptions`), from which its nominal identity
/// is known (`exceptions-surface`, D1).
pub const THROWABLE_MODULE: &str = "prism/core/exceptions";

/// The name of the root exception class `Throwable`.
pub const THROWABLE_NAME: &str = "Throwable";

/// The fields of a `Throwable` object (`/prism/core/exceptions`), in the order the compiler lays
/// the class out (D1 of `exceptions-surface`). Pinned by a layout test in `prism-codegen`, so
/// that `ObjectAllocate` and the runtime's error reporting read and write `location` and
/// `message` at these exact offsets for `Throwable` and every subclass of it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThrowableContents {
    /// The optional detail message (`String?`), null when absent.
    pub message: *mut u8,
    /// The optional cause (`Throwable?`), null when absent.
    pub cause: *mut u8,
    /// The recorded construction location (`*const Location`), or null if none.
    pub location: *const Location,
}

/// The offset of [`ThrowableContents::message`] from a `Throwable`'s reference.
pub const THROWABLE_MESSAGE_OFFSET: usize = core::mem::offset_of!(ThrowableContents, message);

/// The offset of [`ThrowableContents::cause`] from a `Throwable`'s reference.
pub const THROWABLE_CAUSE_OFFSET: usize = core::mem::offset_of!(ThrowableContents, cause);

/// The offset of [`ThrowableContents::location`] from a `Throwable`'s reference.
pub const THROWABLE_LOCATION_OFFSET: usize = core::mem::offset_of!(ThrowableContents, location);

/// Deterministic class ids (D-019) of the standard exception classes declared in
/// `/prism/core/exceptions`, pinned by a test in `prism-codegen` (`tables::tests`). Used by
/// `prism-runtime` to match compact `prism::RuntimeError` records against `catch` target classes
/// by type id without allocating an exception object (`exceptions-surface`, D4).
pub mod exception_ids {
    pub const THROWABLE: u64 = 0x063a_1f20_f978_973b;
    pub const EXCEPTION: u64 = 0xd1c0_8b2f_bb9f_8ecc;
    pub const RUNTIME_EXCEPTION: u64 = 0x320e_73d1_42c3_c34e;
    pub const ERROR: u64 = 0x247d_2175_7985_6916;
    pub const ILLEGAL_ARGUMENT_EXCEPTION: u64 = 0x7efa_4269_d7db_aabd;
    pub const ILLEGAL_STATE_EXCEPTION: u64 = 0xeda5_8866_7a68_5fe8;
    pub const INDEX_OUT_OF_BOUNDS_EXCEPTION: u64 = 0x4064_789f_6bcb_d112;
    pub const NULL_POINTER_EXCEPTION: u64 = 0xf8a1_ff04_7511_85ac;
    pub const CLASS_CAST_EXCEPTION: u64 = 0xd8e1_a31f_ddac_dfe9;
    pub const ARITHMETIC_EXCEPTION: u64 = 0x315b_e1f7_04e2_070d;
    pub const NO_SUCH_ELEMENT_EXCEPTION: u64 = 0x6534_99ce_5feb_bc7f;
    pub const CONCURRENT_MODIFICATION_EXCEPTION: u64 = 0x93fb_9c45_70fa_84e1;
    pub const UNSUPPORTED_OPERATION_EXCEPTION: u64 = 0xd83f_7948_cc07_7d83;
    pub const NUMBER_FORMAT_EXCEPTION: u64 = 0xef85_7235_d615_6529;
    pub const UNINITIALIZED_PROPERTY_ACCESS_EXCEPTION: u64 = 0xd66a_dceb_e46d_0d9c;
    pub const NOT_IMPLEMENTED_ERROR: u64 = 0x9cf1_6911_132b_7ddc;
    pub const ASSERTION_ERROR: u64 = 0xda78_b349_77b6_ca3e;
}

/// The module of `Comparable`'s file, from which, with its name, its interface id is derived
/// (D17 of `kotlin-collections`).
pub const COMPARABLE_MODULE: &str = "prism/core/comparable";

/// The name of the interface `Comparable`.
pub const COMPARABLE_NAME: &str = "Comparable";

/// The interface id of `/prism/core/comparable::Comparable`: the first eight bytes of the
/// nominal fingerprint that `prism_codegen::tables::type_id` computes for it, pinned by a test
/// in `prism-codegen`. The runtime's descriptors of the scalars and `String` hold this id in
/// their one-entry directories so that interface calls and `is`/`as` reach `Comparable` without
/// claiming a separate id.
pub const COMPARABLE_INTERFACE_ID: u64 = 0xd9c6_58ab_f851_6f42;

/// The module of `KProperty`'s file, from which, with its name, its interface id is derived
/// (D4 of `property-delegation`).
pub const KPROPERTY_MODULE: &str = "prism/core/k_property";

/// The name of the interface `KProperty`.
pub const KPROPERTY_NAME: &str = "KProperty";

/// The interface id of `/prism/core/k_property::KProperty`: the first eight bytes of the
/// nominal fingerprint that `prism_codegen::tables::type_id` computes for it, pinned by a test
/// in `prism-codegen`. The runtime's `KProperty` descriptor holds this id in its one-entry
/// directory so static property objects satisfy `KProperty<*>` and dispatch `.name` without
/// heap allocation.
pub const KPROPERTY_INTERFACE_ID: u64 = 0xa306_4d6d_16fe_243f;

/// One slot of a static interface table: the address of the function implementing a member,
/// read through one indirection as a generated slot is (D-019).
#[repr(transparent)]
pub struct StaticCodeSlot(pub *const u8);

// SAFETY: a static slot holds the immutable address of a runtime function.
unsafe impl Sync for StaticCodeSlot {}
unsafe impl Send for StaticCodeSlot {}

/// A one-member static interface table holding the address of its single [`StaticCodeSlot`].
#[repr(transparent)]
pub struct SingleSlotInterfaceTable(pub [*const StaticCodeSlot; 1]);

// SAFETY: a static interface table holds the immutable address of a static slot.
unsafe impl Sync for SingleSlotInterfaceTable {}
unsafe impl Send for SingleSlotInterfaceTable {}

/// A runtime descriptor with a one-entry interface directory (D17 of `kotlin-collections`),
/// laid out around the [`TypeDescriptor`] exactly as the backend lays out a class descriptor:
///
/// - `descriptor - 16`: entry 0 of the directory (`interface_id`, `interface_table`)
/// - `descriptor .. descriptor + 128`: the [`TypeDescriptor`] with `directory: directory_word(0, 0)`
/// - `descriptor + 128 ..`: an empty [`ClassTables`] of depth 0, whose display holds only 0s so
///   that no class test or `ArrayList` fast-path check ever matches it.
#[repr(C)]
pub struct SingleInterfaceDescriptor {
    pub interface_id: u64,
    pub interface_table: *const SingleSlotInterfaceTable,
    pub descriptor: TypeDescriptor,
    pub tables: ClassTables,
}

// SAFETY: static, read-only descriptor and table addresses.
unsafe impl Sync for SingleInterfaceDescriptor {}
unsafe impl Send for SingleInterfaceDescriptor {}

impl SingleInterfaceDescriptor {
    /// A static descriptor whose directory holds one entry for `interface_id` pointing at
    /// `interface_table`, followed by empty class tables of depth 0.
    pub const fn new(
        interface_id: u64,
        interface_table: &'static SingleSlotInterfaceTable,
        mut descriptor: TypeDescriptor,
    ) -> SingleInterfaceDescriptor {
        descriptor.directory = directory_word(0, 0);
        SingleInterfaceDescriptor {
            interface_id,
            interface_table: interface_table as *const SingleSlotInterfaceTable,
            descriptor,
            tables: ClassTables {
                depth: 0,
                table_length: 0,
                display: [0; DISPLAY_LENGTH],
            },
        }
    }
}

/// The offset, from a class's descriptor, of its [`ClassTables`] (D8 of
/// `interfaces-and-inheritance`): right after the descriptor.
pub const TABLES_OFFSET: usize = 128;

/// The offset of the display: the ids of the class's ancestors from the root at 0.
pub const DISPLAY_OFFSET: usize = 136;

/// How many ancestors the display holds in place; deeper ones follow the class table.
pub const DISPLAY_LENGTH: usize = 8;

/// The offset of the class table: one address of a function-table slot per position.
pub const CLASS_TABLE_OFFSET: usize = 200;

/// The bit of a directory word that says a directory is present, so that a class without
/// interfaces still has a word that is not 0.
pub const DIRECTORY_PRESENT: u64 = 1 << 7;

/// The bits of a directory word that hold the shift.
pub const DIRECTORY_SHIFT_MASK: u64 = 0x3F;

/// How far a directory word's mask is shifted.
pub const DIRECTORY_MASK_SHIFT: u32 = 8;

/// The size of one directory entry: an interface's id and the address of the class's table
/// for it. Entry `j` is at `descriptor - 16 * (j + 1)`.
pub const DIRECTORY_ENTRY_SIZE: usize = 16;

/// The directory word of a directory of `mask + 1` entries indexed with `shift`.
pub const fn directory_word(shift: u32, mask: u64) -> u64 {
    DIRECTORY_PRESENT | (shift as u64 & DIRECTORY_SHIFT_MASK) | (mask << DIRECTORY_MASK_SHIFT)
}

/// The entry of the directory word `word` an interface of id `id` is looked for at:
/// `(id >> shift) & mask`.
pub const fn directory_index(word: u64, id: u64) -> u64 {
    (id >> (word & DIRECTORY_SHIFT_MASK)) & (word >> DIRECTORY_MASK_SHIFT)
}

/// The id of a class or an interface (D7 of `interfaces-and-inheritance`): the first eight
/// bytes of its nominal fingerprint, little-endian.
pub const fn type_id(fingerprint: &[u8; 32]) -> u64 {
    let mut id = 0u64;
    let mut index = 0;
    while index < 8 {
        id |= (fingerprint[index] as u64) << (8 * index);
        index += 1;
    }
    id
}

/// What follows a class's descriptor (D8 of `interfaces-and-inheritance`): its depth, the
/// length of its class table and the display of its ancestors. The class table follows it,
/// then the ancestors of a class deeper than [`DISPLAY_LENGTH`] - 1.
#[repr(C)]
#[derive(Debug)]
pub struct ClassTables {
    /// The class's depth: 0 for a class without a superclass.
    pub depth: u32,
    /// The number of positions of its class table.
    pub table_length: u32,
    /// The ids of the class's ancestors from the root at 0 to the class at `depth`, 0 beyond.
    pub display: [u64; DISPLAY_LENGTH],
}

/// The static, read-only description of a type to the runtime: of an object's contents, in the
/// object's header, or of a value kept in a slot of the compose runtime.
///
/// Every entry that takes a value takes the address of a value of the descriptor's type; for
/// an object that address is its reference. Entries use the C calling convention. The runtime
/// reads a descriptor's fields and calls its entries, and does nothing else with it: any loaded
/// library may define one. Two descriptors describe the same type when they
/// [match](TypeDescriptor::matches), wherever they are.
#[repr(C)]
#[derive(Debug)]
pub struct TypeDescriptor {
    /// The size of a value of the type, in bytes.
    pub size: usize,
    /// The alignment of a value of the type, a power of two.
    pub alignment: u32,
    /// [`NO_CYCLE_FLAG`], [`BOX_FLAG`] and [`CLASS_FLAG`]; the other bits are zero, reserved.
    pub flags: u32,
    /// Drops a value in place; `None` when the type needs no drop.
    pub drop: Option<DropEntry>,
    /// Enumerates the references a value holds; `None` when the type holds none it can trace.
    pub trace: Option<TraceEntry>,
    /// The type's `==`; `None` when its definer needs none.
    pub equals: Option<EqualsEntry>,
    /// The type's `hashCode()`; `None` when it has none of its own.
    pub hash: Option<HashEntry>,
    /// The type's `toString()`; `None` when it has none of its own.
    pub text: Option<TextEntry>,
    /// The directory word (D8 of `interfaces-and-inheritance`): 0 for a type without tables,
    /// else [`directory_word`] of the directory before the descriptor.
    pub directory: u64,
    /// The type's name as dumps and reports print it, UTF-8, and its length in bytes.
    pub name: *const u8,
    pub name_length: usize,
    /// The 256-bit fingerprint of the type: the same in every unit and every load that uses the
    /// type, and another when the type's definition changes.
    pub fingerprint: [u8; 32],
    /// The tag of the type's values as narrow immediates ([`word::tag`] of the type's id), or
    /// 0 for a type whose values are not narrow immediates. A constant for the runtime's own
    /// kinds; for a type whose id the registry assigns, zero in an artifact and written when
    /// the unit is linked.
    pub tag: u32,
    /// What kind of variable-size object the type's objects are when its flags hold
    /// [`VARIABLE_SIZE_FLAG`] ([`VARIABLE_KIND_STRING`]), whose allocation the runtime computes
    /// from their contents; 0 otherwise.
    pub variable_kind: u32,
    /// The address of the function-table slot of the member that gives the `ArrayList` a
    /// `for` loop over the type's objects walks (`@IterationList`, D11 of `state-objects`),
    /// which generated code calls with a share of the object; null for every other type.
    pub iteration: *const u8,
}

// SAFETY: a descriptor is static, read-only data.
unsafe impl Sync for TypeDescriptor {}
unsafe impl Send for TypeDescriptor {}

impl TypeDescriptor {
    /// A descriptor of a type named `name` with no entry and no flag, for the definer to
    /// complete with struct update syntax.
    pub const fn new(
        name: &'static str,
        size: usize,
        alignment: u32,
        fingerprint: [u8; 32],
    ) -> TypeDescriptor {
        TypeDescriptor {
            size,
            alignment,
            flags: 0,
            drop: None,
            trace: None,
            equals: None,
            hash: None,
            text: None,
            directory: 0,
            name: name.as_ptr(),
            name_length: name.len(),
            fingerprint,
            tag: 0,
            variable_kind: 0,
            iteration: core::ptr::null(),
        }
    }

    /// The type's name.
    pub fn name(&self) -> &str {
        if self.name.is_null() || self.name_length == 0 {
            return "";
        }
        // SAFETY: a descriptor names `name_length` bytes of UTF-8 text at `name`.
        unsafe {
            match core::str::from_utf8(core::slice::from_raw_parts(self.name, self.name_length)) {
                Ok(name) => name,
                Err(_) => "?",
            }
        }
    }

    /// Whether a value of `self` may be read as a value of `other`: the same record, or one
    /// with the same fingerprint, size and alignment, as the records of one type in two units
    /// or in two loads of a module are. Two records of a class ([`CLASS_FLAG`]) match by their
    /// fingerprints alone: a class is its name, and only its own unit knows its size. Two
    /// closure descriptors ([`CLOSURE_FLAG`]) match only by identity, since each closure has
    /// its own static descriptor and leaves its fingerprint zeroed.
    pub fn matches(&self, other: &TypeDescriptor) -> bool {
        if core::ptr::eq(self, other) {
            return true;
        }
        if (self.flags | other.flags) & CLOSURE_FLAG != 0 {
            return false;
        }
        if self.fingerprint != other.fingerprint {
            return false;
        }
        if self.flags & other.flags & CLASS_FLAG != 0 {
            return true;
        }
        self.size == other.size && self.alignment == other.alignment
    }

    /// The alignment of the allocation of an object of this type, which is also the offset of
    /// its contents in it: the larger of [`OBJECT_ALIGNMENT`] and the type's alignment.
    #[inline(always)]
    pub const fn object_alignment(&self) -> usize {
        let alignment = self.alignment as usize;
        if alignment > OBJECT_ALIGNMENT {
            alignment
        } else {
            OBJECT_ALIGNMENT
        }
    }

    /// The size of the allocation of an object of this type: its header, after padding when
    /// the type is aligned to more than 16, and its contents.
    #[inline(always)]
    pub const fn object_size(&self) -> usize {
        self.object_alignment() + self.size
    }
}

/// The uniform word (D1 and D2 of `uniform-words`): how a value sits in 64 bits where its type
/// is not known.
///
/// ```text
/// 63              32 31               2  1  0
/// [ payload, 32 bits ][ type id, 30 bits ][0][1]   narrow immediate
/// [ reserved                             ][1][1]   wide immediate (never built)
/// [ address, low four bits zero             ]      reference to an object; 0 is null
/// ```
///
/// - 0 is `null`.
/// - A **reference** is the address of an object's contents, a non-zero multiple of
///   [`OBJECT_ALIGNMENT`](crate::OBJECT_ALIGNMENT).
/// - A **narrow immediate** has bit 0 set and bit 1 clear. Its low half is its **tag**,
///   `id << 2 | 1`, and its high half its value in canonical form: a `Boolean` as 0 or 1, a
///   `Char` zero-extended, an integer of at most 32 bits sign-extended to 32, the bits of a
///   `Float`. So a type test is one 32-bit comparison of the low half with a constant, an
///   untag one shift, and a tag one shift and one or.
/// - Bit 1 is reserved for immediates of more than 32 bits. Nothing builds such a word; what
///   reads words treats one as an immediate that owns nothing.
///
/// Type ids 1 to 15 are the runtime's; ids from [`FIRST_ASSIGNED_ID`] are assigned by the
/// runtime's registry, by type fingerprint, when a unit is linked. An id is never stored in an
/// artifact, a cache key or an ABI hash.
pub mod word {
    /// Bit 0 of a word: set for an immediate, clear for a reference and for `null`.
    pub const IMMEDIATE_BIT: u64 = 1 << 0;

    /// Bit 1 of a word, reserved: set, with bit 0, for a wide immediate, which nothing builds.
    pub const WIDE_BIT: u64 = 1 << 1;

    /// How far a type id is shifted in a tag.
    pub const TAG_SHIFT: u32 = 2;

    /// How far a narrow immediate's payload is shifted: it is the word's high half.
    pub const PAYLOAD_SHIFT: u32 = 32;

    /// The type id of a `Boolean`, whose payload is 0 or 1.
    pub const BOOLEAN: u32 = 1;
    /// The type id of a `Byte`, whose payload is sign-extended to 32 bits.
    pub const BYTE: u32 = 2;
    /// The type id of a `Short`, whose payload is sign-extended to 32 bits.
    pub const SHORT: u32 = 3;
    /// The type id of a `Char`, whose payload is its scalar value.
    pub const CHAR: u32 = 4;
    /// The type id of a 32-bit `Int`.
    pub const INT: u32 = 5;
    /// The type id of a 32-bit `Float`, whose payload is its bits.
    pub const FLOAT: u32 = 6;

    /// The first id the registry assigns; 7 to 15 are reserved for the runtime.
    pub const FIRST_ASSIGNED_ID: u32 = 16;

    /// One more than the largest id a tag can hold: an id is 30 bits.
    pub const ID_LIMIT: u32 = 1 << 30;

    /// The tag of the type of id `id`: the low half of each of its narrow immediates.
    pub const fn tag(id: u32) -> u32 {
        (id << TAG_SHIFT) | IMMEDIATE_BIT as u32
    }

    /// The type id in `tag`.
    pub const fn id_of(tag: u32) -> u32 {
        tag >> TAG_SHIFT
    }

    /// The narrow immediate of the type of id `id` whose value is `payload`, in canonical form.
    pub const fn narrow(id: u32, payload: u32) -> u64 {
        ((payload as u64) << PAYLOAD_SHIFT) | tag(id) as u64
    }

    /// The low half of a word: the tag, when the word is a narrow immediate.
    pub const fn tag_of(word: u64) -> u32 {
        word as u32
    }

    /// The high half of a word: the payload, when the word is a narrow immediate.
    pub const fn payload(word: u64) -> u32 {
        (word >> PAYLOAD_SHIFT) as u32
    }

    /// Whether `word` is a reference to an object: not `null` and not an immediate. Only then
    /// may anything be loaded through it.
    pub const fn is_reference(word: u64) -> bool {
        word != 0 && word & IMMEDIATE_BIT == 0
    }

    /// Whether `word` is an immediate, narrow or wide: it is no address and owns nothing.
    pub const fn is_immediate(word: u64) -> bool {
        word & IMMEDIATE_BIT != 0
    }

    /// Whether `word` is a narrow immediate, whose tag and payload can be read.
    pub const fn is_narrow(word: u64) -> bool {
        word & (IMMEDIATE_BIT | WIDE_BIT) == IMMEDIATE_BIT
    }
}

/// A place in source: where an object was created, or the call of a function that tracks its
/// caller. A static record whose address is passed around.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Location {
    /// The file name, UTF-8, and its length in bytes.
    pub file: *const u8,
    pub file_length: usize,
    pub line: u32,
    pub column: u32,
}

// SAFETY: a location is static, read-only data.
unsafe impl Sync for Location {}
unsafe impl Send for Location {}

impl Location {
    /// The location `line`:`column` of `file`.
    pub const fn new(file: &'static str, line: u32, column: u32) -> Location {
        Location {
            file: file.as_ptr(),
            file_length: file.len(),
            line,
            column,
        }
    }

    /// The file's name.
    pub fn file(&self) -> &str {
        if self.file.is_null() || self.file_length == 0 {
            return "";
        }
        // SAFETY: a location names `file_length` bytes of UTF-8 text at `file`.
        unsafe {
            match core::str::from_utf8(core::slice::from_raw_parts(self.file, self.file_length)) {
                Ok(file) => file,
                Err(_) => "?",
            }
        }
    }
}

/// What the runtime gives foreign code to make and hold objects, without knowing their layout:
/// two version numbers, then C function pointers that are only ever appended. Each entry must
/// be called on the thread that allocated the object it is given.
#[repr(C)]
#[derive(Debug)]
pub struct RuntimeTable {
    /// [`RUNTIME_TABLE_VERSION`] of the runtime that gives the table.
    pub version: u32,
    /// [`OBJECT_LAYOUT_VERSION`] of the runtime that gives the table.
    pub object_layout: u32,
    /// A new object of `descriptor`, counted once, its header written and its contents not
    /// initialized. `site` is where the caller's source creates it, or null.
    pub allocate:
        unsafe extern "C" fn(descriptor: *const TypeDescriptor, site: *const Location) -> *mut u8,
    /// Adds one reference to a live object.
    pub retain: unsafe extern "C" fn(reference: *mut u8),
    /// Gives one reference up. If it was the last, the object's drop entry runs once and its
    /// memory is freed before the call returns, or, when the call happens during another
    /// object's destruction, right after that one.
    pub release: unsafe extern "C" fn(reference: *mut u8),
    /// A retain of a reference that outlives the call: under the allocation check it is
    /// recorded with `label`, a static UTF-8 name of the holder, until `unhold` gives it up.
    pub hold: unsafe extern "C" fn(reference: *mut u8, label: *const u8, label_length: usize),
    /// A release of a reference taken by `hold` with the same label.
    pub unhold: unsafe extern "C" fn(reference: *mut u8, label: *const u8, label_length: usize),
    /// Version 2 (D19 of `strings-as-objects`): a new string of the `length` bytes of UTF-8 at
    /// `bytes`, counted once; an invalid sequence becomes U+FFFD.
    pub string_from_utf8: unsafe extern "C" fn(bytes: *const u8, length: usize) -> *mut u8,
    /// A new string of the `length` UTF-16 units at `units`, counted once: pairs joined, lone
    /// surrogates kept.
    pub string_from_utf16: unsafe extern "C" fn(units: *const u16, length: usize) -> *mut u8,
    /// The address of a string's text, its byte length written through `length`, when the
    /// text holds no lone surrogate; null otherwise. The text stays valid and unchanged for as
    /// long as the caller holds a reference to the string.
    pub string_utf8: unsafe extern "C" fn(string: *const u8, length: *mut usize) -> *const u8,
    /// Copies a string's text, with U+FFFD for each lone surrogate, into the `capacity` bytes
    /// at `buffer`, as much as fits, and gives its byte length.
    pub string_to_utf8:
        unsafe extern "C" fn(string: *const u8, buffer: *mut u8, capacity: usize) -> usize,
    /// Version 3 (D12 of `rust-packages`): raises the run-time error `RustPanicException:
    /// <message>` at `location`, the error taking the reference to the string `message`, and
    /// unwinds to the nearest protected call. Called by a foreign function's shim as its last
    /// action, from a frame that holds nothing that needs a drop; never returns.
    pub raise_foreign_panic: unsafe extern "C" fn(message: *mut u8, location: *const Location) -> !,
}

impl RuntimeTable {
    /// Whether a library built against table version `version` and layout version
    /// `object_layout` can use this table: no entry it knows is missing, and the layout is the
    /// one it was built for.
    pub const fn is_compatible(&self, version: u32, object_layout: u32) -> bool {
        self.version >= version && self.object_layout == object_layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, offset_of, size_of};

    /// `code-generation`, "The layout crate's types".
    #[test]
    fn the_tables_around_a_descriptor() {
        assert_eq!(core::mem::offset_of!(TypeDescriptor, directory), 56);
        assert_eq!(core::mem::size_of::<TypeDescriptor>(), TABLES_OFFSET);
        assert_eq!(
            TABLES_OFFSET + core::mem::offset_of!(ClassTables, display),
            DISPLAY_OFFSET
        );
        assert_eq!(
            TABLES_OFFSET + core::mem::size_of::<ClassTables>(),
            CLASS_TABLE_OFFSET
        );
        let word = directory_word(4, 3);
        assert_eq!(word & DIRECTORY_PRESENT, DIRECTORY_PRESENT);
        assert_eq!(directory_index(word, 0x0000_0000_0000_0130), 3);
        assert_eq!(directory_index(word, 0x0000_0000_0000_0110), 1);
        // One entry, at shift 0: every id is entry 0, and the word is not 0.
        assert_eq!(directory_index(directory_word(0, 0), u64::MAX), 0);
        assert_ne!(directory_word(0, 0), 0);
        assert_eq!(offset_of!(SingleInterfaceDescriptor, interface_id), 0);
        assert_eq!(offset_of!(SingleInterfaceDescriptor, interface_table), 8);
        assert_eq!(
            offset_of!(SingleInterfaceDescriptor, descriptor),
            DIRECTORY_ENTRY_SIZE
        );
        assert_eq!(
            offset_of!(SingleInterfaceDescriptor, tables),
            DIRECTORY_ENTRY_SIZE + TABLES_OFFSET
        );
        assert_eq!(
            offset_of!(SingleInterfaceDescriptor, tables) + offset_of!(ClassTables, display),
            DIRECTORY_ENTRY_SIZE + DISPLAY_OFFSET
        );
        let mut fingerprint = [0u8; 32];
        fingerprint[0] = 0x34;
        fingerprint[1] = 0x12;
        fingerprint[8] = 0xFF;
        assert_eq!(type_id(&fingerprint), 0x1234);
    }

    #[test]
    fn the_layout_crates_types() {
        assert_eq!(size_of::<ObjectHeader>(), 16);
        assert_eq!(size_of::<ObjectHeader>(), HEADER_SIZE);
        assert_eq!(offset_of!(ObjectHeader, count), 0);
        assert_eq!(offset_of!(ObjectHeader, descriptor), 8);

        // The offsets of "Type Descriptors Describe a Type to the Runtime".
        assert_eq!(size_of::<TypeDescriptor>(), 128);
        assert_eq!(align_of::<TypeDescriptor>(), 8);
        assert_eq!(offset_of!(TypeDescriptor, size), 0);
        assert_eq!(offset_of!(TypeDescriptor, alignment), 8);
        assert_eq!(offset_of!(TypeDescriptor, flags), 12);
        assert_eq!(offset_of!(TypeDescriptor, drop), 16);
        assert_eq!(offset_of!(TypeDescriptor, trace), 24);
        assert_eq!(offset_of!(TypeDescriptor, equals), 32);
        assert_eq!(offset_of!(TypeDescriptor, hash), 40);
        assert_eq!(offset_of!(TypeDescriptor, text), 48);
        assert_eq!(offset_of!(TypeDescriptor, directory), 56);
        assert_eq!(offset_of!(TypeDescriptor, name), 64);
        assert_eq!(offset_of!(TypeDescriptor, name_length), 72);
        assert_eq!(offset_of!(TypeDescriptor, fingerprint), 80);
        assert_eq!(offset_of!(TypeDescriptor, tag), 112);
        assert_eq!(offset_of!(TypeDescriptor, variable_kind), 116);
        assert_eq!(offset_of!(TypeDescriptor, iteration), 120);
        // An absent entry is a null word.
        assert_eq!(size_of::<Option<DropEntry>>(), 8);
        assert_eq!(size_of::<Option<TraceEntry>>(), 8);
        assert_eq!(size_of::<Option<EqualsEntry>>(), 8);
        assert_eq!(size_of::<Option<HashEntry>>(), 8);
        assert_eq!(size_of::<Option<TextEntry>>(), 8);
        // The flags are distinct bits.
        assert_eq!((NO_CYCLE_FLAG, BOX_FLAG, CLASS_FLAG), (1, 2, 8));

        assert_eq!(size_of::<Location>(), 24);
        assert_eq!(offset_of!(Location, file), 0);
        assert_eq!(offset_of!(Location, file_length), 8);
        assert_eq!(offset_of!(Location, line), 16);
        assert_eq!(offset_of!(Location, column), 20);

        assert_eq!(offset_of!(RuntimeTable, version), 0);
        assert_eq!(offset_of!(RuntimeTable, object_layout), 4);
        assert_eq!(offset_of!(RuntimeTable, allocate), 8);
        assert_eq!(offset_of!(RuntimeTable, retain), 16);
        assert_eq!(offset_of!(RuntimeTable, release), 24);
        assert_eq!(offset_of!(RuntimeTable, hold), 32);
        assert_eq!(offset_of!(RuntimeTable, unhold), 40);
        assert_eq!(offset_of!(RuntimeTable, string_from_utf8), 48);
        assert_eq!(offset_of!(RuntimeTable, string_from_utf16), 56);
        assert_eq!(offset_of!(RuntimeTable, string_utf8), 64);
        assert_eq!(offset_of!(RuntimeTable, string_to_utf8), 72);
        assert_eq!(offset_of!(RuntimeTable, raise_foreign_panic), 80);
        assert_eq!(size_of::<RuntimeTable>(), 88);

        assert_eq!(OBJECT_LAYOUT_VERSION, 7);
        assert_eq!(RUNTIME_TABLE_VERSION, 3);
        assert_eq!(offset_of!(StringContents, bytes), 0);
        assert_eq!(offset_of!(StringContents, length), 4);

        // The manifest lists no dependency of any kind.
        let manifest = include_str!("../Cargo.toml");
        let mut section = "";
        for line in manifest.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line;
                assert!(
                    !line.contains("dependencies") || line == "[dependencies]",
                    "{}",
                    line
                );
            } else if section == "[dependencies]" {
                assert!(line.is_empty() || line.starts_with('#'), "{}", line);
            }
        }
        assert_eq!(section, "[dependencies]");
    }

    /// `code-generation`, "The word's constants".
    #[test]
    fn the_words_constants() {
        use word::*;
        assert_eq!([BOOLEAN, BYTE, SHORT, CHAR, INT, FLOAT], [1, 2, 3, 4, 5, 6]);
        assert_eq!(FIRST_ASSIGNED_ID, 16);
        assert_eq!(tag(BOOLEAN), 5);
        assert_eq!(tag(CHAR), 17);
        assert_eq!(id_of(tag(CHAR)), CHAR);
        assert_eq!(narrow(CHAR, 97), 0x0000_0061_0000_0011);
        assert_eq!(narrow(BOOLEAN, 1), 0x0000_0001_0000_0005);
        assert_eq!(narrow(BOOLEAN, 0), 0x0000_0000_0000_0005);
        assert_eq!(tag_of(narrow(CHAR, 97)), 17);
        assert_eq!(payload(narrow(CHAR, 97)), 97);
        // A sign-extended payload keeps its 32 bits.
        assert_eq!(payload(narrow(INT, -7i32 as u32)) as i32, -7);
        // Of these words only 16 is a reference.
        assert_eq!(
            [0, 5, 16, 0x0000_0061_0000_0011].map(is_reference),
            [false, false, true, false]
        );
        assert!(!is_immediate(0) && !is_immediate(16) && is_immediate(5));
        // A word with bit 1 set is an immediate that is not narrow: nothing reads its tag.
        assert!(is_immediate(0b111) && !is_narrow(0b111) && !is_reference(0b111));
        assert!(is_narrow(5));
        assert_eq!(
            (IMMEDIATE_BIT, WIDE_BIT, TAG_SHIFT, PAYLOAD_SHIFT),
            (1, 2, 2, 32)
        );
        // The largest id fits a tag, and a tag is always odd, so no tag is the low half of
        // a reference.
        assert_eq!(id_of(tag(ID_LIMIT - 1)), ID_LIMIT - 1);
        assert_eq!(tag(ID_LIMIT - 1) & 3, 1);
    }

    #[test]
    fn the_count_words_constants() {
        assert_eq!(ONE_REFERENCE, 65536);
        assert_eq!(NEW_COUNT_WORD, 65536);
        assert_eq!(NEW_PART_COUNT_WORD, (1 << 63) | 65536 | PART_FLAG);
        assert_eq!(DESTROYING_COUNT_WORD, 65544);
        assert_eq!(STATIC_COUNT_WORD, 0x4000_0000_0000_0001);
        assert_eq!(reference_count(STATIC_COUNT_WORD), 1 << 46);
        assert_eq!(reference_count(NEW_COUNT_WORD), 1);
        assert_eq!(reference_count(NEW_PART_COUNT_WORD), 1);
        assert_eq!(reference_count(DESTROYING_COUNT_WORD), 1);
        assert_eq!(reference_count((3 * ONE_REFERENCE) | FLAGS_MASK), 3);
        // The low flags sit below the count, and `PART_BIT` occupies bit 63.
        assert_eq!(
            STATIC_BIT
                | WEAK_BIT
                | SHARED_BIT
                | DESTROYING_BIT
                | COLLECTOR_MASK
                | FRAME_BIT
                | PART_FLAG,
            LOW_FLAGS_MASK
        );
        assert_eq!(FRAME_BIT | PART_FLAG, 0x300);
        assert_eq!(LOW_FLAGS_MASK | PART_BIT, FLAGS_MASK);
        // A closure object in a frame is released like a static object: no release ever
        // brings its count to zero, and none changes its flags (D3 of
        // `shared-function-values`).
        assert_eq!(FRAME_COUNT_WORD, 0x4000_0000_0000_0101);
        assert_eq!(reference_count(FRAME_COUNT_WORD), 1 << 46);
        assert_eq!(
            (FRAME_COUNT_WORD - 3 * ONE_REFERENCE) & FLAGS_MASK,
            STATIC_BIT | FRAME_BIT
        );
        assert!((FRAME_COUNT_WORD as i64) >= (2 * ONE_REFERENCE) as i64);
        assert!((NEW_PART_COUNT_WORD as i64) < 0);
        const { assert!(LOW_FLAGS_MASK < ONE_REFERENCE) };
        // Three releases of a static object leave its flag (the scenario "A static object
        // survives its releases").
        assert_eq!(STATIC_COUNT_WORD - 3 * ONE_REFERENCE, 0x3FFF_FFFF_FFFD_0001);
    }

    #[test]
    fn names_matching_and_object_sizes() {
        static FILE: &str = "src/store.rs";
        let location = Location::new(FILE, 3, 9);
        assert_eq!(location.file(), "src/store.rs");
        assert_eq!((location.line, location.column), (3, 9));

        let store = TypeDescriptor::new("demo::Store", 24, 8, [7; 32]);
        assert_eq!(store.name(), "demo::Store");
        assert_eq!(store.flags, 0);
        assert!(store.drop.is_none() && store.trace.is_none() && store.equals.is_none());
        assert!(store.hash.is_none() && store.text.is_none() && store.directory == 0);
        assert_eq!((store.tag, store.variable_kind), (0, 0));
        // An object of it: 16 bytes of header, then the contents.
        assert_eq!(store.object_alignment(), 16);
        assert_eq!(store.object_size(), 40);
        // A type aligned to more than 16 pads before the header.
        let wide = TypeDescriptor::new("Wide", 64, 32, [8; 32]);
        assert_eq!(wide.object_alignment(), 32);
        assert_eq!(wide.object_size(), 96);

        // The same record, or another one of the same fingerprint, size and alignment.
        let again = TypeDescriptor::new("another name", 24, 8, [7; 32]);
        assert!(store.matches(&store));
        assert!(store.matches(&again));
        assert!(!store.matches(&TypeDescriptor::new("demo::Store", 24, 8, [9; 32])));
        assert!(!store.matches(&TypeDescriptor::new("demo::Store", 32, 8, [7; 32])));
        assert!(!store.matches(&TypeDescriptor::new("demo::Store", 24, 4, [7; 32])));

        let empty = TypeDescriptor {
            name: core::ptr::null(),
            name_length: 0,
            ..TypeDescriptor::new("", 0, 1, [0; 32])
        };
        assert_eq!(empty.name(), "");
    }

    #[test]
    fn headers_and_references() {
        #[repr(C, align(16))]
        struct Object {
            header: ObjectHeader,
            contents: u64,
        }
        let descriptor = TypeDescriptor::new("Int", 8, 8, [1; 32]);
        let mut object = Object {
            header: ObjectHeader {
                count: NEW_COUNT_WORD,
                descriptor: &descriptor,
            },
            contents: 7,
        };
        // The reference is taken from a pointer to the whole object: the header is reached
        // from it.
        let whole = &mut object as *mut Object;
        let reference = (whole as *mut u8).wrapping_add(core::mem::offset_of!(Object, contents));
        assert_eq!(reference as usize % OBJECT_ALIGNMENT, 0);
        // SAFETY: `reference` is the contents of `object`.
        unsafe {
            let header = ObjectHeader::of(reference);
            assert_eq!(header, whole as *mut ObjectHeader);
            assert_eq!((*header).count, 65536);
            assert_eq!((*(*header).descriptor).name(), "Int");
            assert_eq!(ObjectHeader::contents(header), reference);
            assert_eq!(*(reference as *const u64), 7);
        }
    }

    #[test]
    fn a_table_is_compatible_with_older_libraries_of_its_layout() {
        unsafe extern "C" fn allocate(_: *const TypeDescriptor, _: *const Location) -> *mut u8 {
            core::ptr::null_mut()
        }
        unsafe extern "C" fn count(_: *mut u8) {}
        unsafe extern "C" fn label(_: *mut u8, _: *const u8, _: usize) {}
        unsafe extern "C" fn make(_: *const u8, _: usize) -> *mut u8 {
            core::ptr::null_mut()
        }
        unsafe extern "C" fn make_wide(_: *const u16, _: usize) -> *mut u8 {
            core::ptr::null_mut()
        }
        unsafe extern "C" fn lend(_: *const u8, _: *mut usize) -> *const u8 {
            core::ptr::null()
        }
        unsafe extern "C" fn copy(_: *const u8, _: *mut u8, _: usize) -> usize {
            0
        }
        unsafe extern "C" fn raise(_: *mut u8, _: *const Location) -> ! {
            panic!("not called")
        }
        let table = RuntimeTable {
            version: 3,
            object_layout: OBJECT_LAYOUT_VERSION,
            allocate,
            retain: count,
            release: count,
            hold: label,
            unhold: label,
            string_from_utf8: make,
            string_from_utf16: make_wide,
            string_utf8: lend,
            string_to_utf8: copy,
            raise_foreign_panic: raise,
        };
        assert!(table.is_compatible(1, OBJECT_LAYOUT_VERSION));
        assert!(table.is_compatible(3, OBJECT_LAYOUT_VERSION));
        assert!(!table.is_compatible(4, OBJECT_LAYOUT_VERSION));
        assert!(!table.is_compatible(1, OBJECT_LAYOUT_VERSION + 1));
        assert!(!table.is_compatible(1, OBJECT_LAYOUT_VERSION - 1));
    }

    /// `code-generation`, "Variable-Size Objects Are Freed by Their Contents": the size of a
    /// string's contents for every byte length from 0 to 300, ASCII and not, with and without
    /// the surrogate bit, against the layout written out by hand.
    #[test]
    fn the_size_of_every_string() {
        for bytes in 0u32..=300 {
            let padded = (bytes as usize).div_ceil(4) * 4;
            // ASCII: as many units as bytes, no index.
            assert_eq!(string_index_count(bytes, bytes), 0);
            assert_eq!(string_contents_size(bytes, bytes), 8 + padded);
            assert_eq!(string_index_offset(bytes), 8 + padded);
            // Text that is not ASCII: from a quarter to all but one of its bytes as units.
            for length in [bytes / 4, bytes / 3, bytes / 2, bytes.saturating_sub(1)] {
                for surrogate in [0, STRING_SURROGATE_BIT] {
                    let word = bytes | surrogate;
                    if word == length {
                        continue;
                    }
                    let index = if length > STRING_STRIDE {
                        ((length - 1) / STRING_STRIDE) as usize
                    } else {
                        0
                    };
                    assert_eq!(string_byte_length(word), bytes as usize);
                    assert_eq!(string_index_count(word, length), index);
                    assert_eq!(string_contents_size(word, length), 8 + padded + 4 * index);
                }
            }
        }
        // Units 64 and 65 of text that is not ASCII: the first needs no entry, the second one.
        assert_eq!(string_index_count(130, 64), 0);
        assert_eq!(string_index_count(130, 65), 1);
        assert_eq!(string_index_count(260, 128), 1);
        assert_eq!(string_index_count(260, 129), 2);
    }

    /// `strings`, "A String Holds at Most 2,147,483,647 Bytes": the size of the largest string
    /// is computed without overflow, whatever its bits.
    #[test]
    fn the_largest_string() {
        let bytes = STRING_MAXIMUM_BYTES as u32;
        assert_eq!(bytes & STRING_SURROGATE_BIT, 0);
        assert_eq!(
            string_byte_length(bytes | STRING_SURROGATE_BIT),
            STRING_MAXIMUM_BYTES
        );
        assert_eq!(string_contents_size(bytes, bytes), 8 + 0x8000_0000);
        let units = bytes / 3;
        assert_eq!(
            string_contents_size(bytes | STRING_SURROGATE_BIT, units),
            8 + 0x8000_0000 + 4 * ((units as usize - 1) / 64)
        );
        assert_eq!(core::mem::size_of::<StringContents>(), STRING_TEXT_OFFSET);
    }

    /// `code-generation`, "The Runtime's Arrays": the size of an array of each kind from 0 to
    /// 300 elements, its two words before its elements, and every size a multiple of 8.
    #[test]
    fn array_sizes() {
        assert_eq!(size_of::<ArrayContents>(), ARRAY_ELEMENTS_OFFSET);
        assert_eq!(offset_of!(ArrayContents, length), ARRAY_LENGTH_OFFSET);
        for length in 0..=300u32 {
            let words = array_contents_size(ARRAY_WORD_KIND, length);
            assert_eq!(words, 8 + 8 * length as usize);
            let integers = array_contents_size(ARRAY_INT_KIND, length);
            assert_eq!(integers, 8 + (4 * length as usize).div_ceil(8) * 8);
            assert!(integers >= 8 + 4 * length as usize && integers.is_multiple_of(8));
        }
        assert_eq!(array_contents_size(ARRAY_INT_KIND, 1), 16);
        assert_eq!(array_contents_size(ARRAY_INT_KIND, 2), 16);
        assert_eq!(array_contents_size(ARRAY_INT_KIND, 3), 24);
        assert_eq!(array_element_size(ARRAY_WORD_KIND), 8);
        assert_eq!(array_element_size(ARRAY_INT_KIND), 4);
    }

    /// The largest array, 2^31 - 1 elements of either kind, has a size computed without
    /// overflow.
    #[test]
    fn the_largest_array() {
        let length = ARRAY_MAXIMUM_LENGTH as u32;
        assert_eq!(
            array_contents_size(ARRAY_WORD_KIND, length),
            8 + 8 * 0x7FFF_FFFF
        );
        assert_eq!(
            array_contents_size(ARRAY_INT_KIND, length),
            8 + 4 * 0x8000_0000
        );
        assert_eq!(align_of::<ArrayListContents>(), 8);
        assert_eq!(size_of::<ArrayListContents>(), 16);
        assert_eq!(
            (
                ARRAY_LIST_STORAGE_OFFSET,
                ARRAY_LIST_LENGTH_OFFSET,
                ARRAY_LIST_MODIFICATIONS_OFFSET
            ),
            (0, 8, 12)
        );
    }

    /// Two distinct closure descriptors leave their fingerprints zeroed and must never match
    /// each other (or any non-closure descriptor) even with the same size and alignment.
    #[test]
    fn closure_descriptors_match_only_by_identity() {
        let mut first = TypeDescriptor::new("() -> Unit", 8, 8, [0; 32]);
        first.flags = CLOSURE_FLAG;
        let mut second = TypeDescriptor::new("() -> Unit", 8, 8, [0; 32]);
        second.flags = CLOSURE_FLAG;
        let non_closure = TypeDescriptor::new("Plain", 8, 8, [0; 32]);

        assert!(first.matches(&first));
        assert!(!first.matches(&second));
        assert!(!second.matches(&first));
        assert!(!first.matches(&non_closure));
        assert!(!non_closure.matches(&first));
    }

    /// The layout of [`TraceFieldTable`] and [`TraceField`] matches the byte offsets written by
    /// `prism-codegen` (D4 of `cycle-reports`).
    #[test]
    fn trace_field_table_layout() {
        assert_eq!(size_of::<TraceFieldTable>(), TRACE_FIELD_TABLE_HEADER_SIZE);
        assert_eq!(align_of::<TraceFieldTable>(), 8);
        assert_eq!(
            offset_of!(TraceFieldTable, super_table),
            TRACE_FIELD_TABLE_SUPER_TABLE_OFFSET
        );
        assert_eq!(
            offset_of!(TraceFieldTable, super_trace_slot),
            TRACE_FIELD_TABLE_SUPER_TRACE_SLOT_OFFSET
        );
        assert_eq!(
            offset_of!(TraceFieldTable, base_offset),
            TRACE_FIELD_TABLE_BASE_OFFSET_OFFSET
        );
        assert_eq!(
            offset_of!(TraceFieldTable, field_count),
            TRACE_FIELD_TABLE_FIELD_COUNT_OFFSET
        );
        assert_eq!(size_of::<TraceField>(), TRACE_FIELD_SIZE);
        assert_eq!(align_of::<TraceField>(), 8);
        assert_eq!(offset_of!(TraceField, name), 0);
        assert_eq!(offset_of!(TraceField, name_length), 8);
        assert_eq!(offset_of!(TraceField, offset), 16);
        assert_eq!(offset_of!(TraceField, flags), 20);
        assert_eq!(offset_of!(TraceField, sub_trace), 24);
    }
}
