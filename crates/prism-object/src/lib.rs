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
//! | 63 | zero, reserved |
//! | 16 to 62 | the number of references; one reference is [`ONE_REFERENCE`] |
//! | 8 to 15 | zero, reserved |
//! | 4 to 7 | the cycle collector's marks ([`COLLECTOR_MASK`]), reserved |
//! | 3 | [`DESTROYING_BIT`]: the object's drop entry is running |
//! | 2 | [`SHARED_BIT`]: immutable and shared between threads, reserved |
//! | 1 | [`WEAK_BIT`]: a weak reference to the object exists, reserved |
//! | 0 | [`STATIC_BIT`]: static data, never destroyed and never freed |
//!
//! Taking a reference adds [`ONE_REFERENCE`]; giving one up subtracts it, and the object is
//! destroyed when the word is then below [`ONE_REFERENCE`], one unsigned comparison that
//! ignores the flags. Counting never changes a flag. The word is read and written only on the
//! thread that allocated the object.
//!
//! # Versions
//!
//! [`OBJECT_LAYOUT_VERSION`] changes whenever the header, the count word or an existing field
//! of the descriptor changes; [`RUNTIME_TABLE_VERSION`] rises with each entry appended to the
//! [`RuntimeTable`]. A library built against table version `v` and layout `l` accepts a table
//! whose `version` is at least `v` and whose `object_layout` is `l`
//! ([`RuntimeTable::is_compatible`]).

#![cfg_attr(not(test), no_std)]

/// The version of the object layout: the header, the count word and the fields of
/// [`TypeDescriptor`], [`Location`] and [`RuntimeTable`] that exist. It changes with any
/// incompatible change to one of them.
pub const OBJECT_LAYOUT_VERSION: u32 = 1;

/// The version of the [`RuntimeTable`]: it rises by one with each entry appended.
pub const RUNTIME_TABLE_VERSION: u32 = 1;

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

/// The flag of an object a weak reference refers to. Reserved: nothing sets it yet.
pub const WEAK_BIT: u64 = 1 << 1;

/// The flag of an immutable object shared between threads. Reserved: nothing sets it yet.
pub const SHARED_BIT: u64 = 1 << 2;

/// The flag of an object whose drop entry is running: its count is one meanwhile, so that a
/// reference taken and given up during its own destruction does not destroy it again.
pub const DESTROYING_BIT: u64 = 1 << 3;

/// The cycle collector's marks: two colour bits, "in the candidate buffer" and "can be in no
/// cycle". Reserved: nothing sets them yet.
pub const COLLECTOR_MASK: u64 = 0xF0;

/// The bits of a count word that are flags. Bits 8 to 15 and bit 63 are zero.
pub const FLAGS_MASK: u64 = 0xFF;

/// The count word a static object starts with: a count of 2 to the power 46 and
/// [`STATIC_BIT`], so that taking and giving up references to it needs no test.
pub const STATIC_COUNT_WORD: u64 = (1 << 62) | STATIC_BIT;

/// The count word of a new object: one reference and no flag.
pub const NEW_COUNT_WORD: u64 = ONE_REFERENCE;

/// The count word of an object while its drop entry runs: one reference and
/// [`DESTROYING_BIT`].
pub const DESTROYING_COUNT_WORD: u64 = ONE_REFERENCE | DESTROYING_BIT;

/// The number of references a count word holds.
pub const fn reference_count(word: u64) -> u64 {
    (word & !(1 << 63)) >> COUNT_SHIFT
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

/// The flag of a descriptor whose values can be part of no reference cycle: they hold neither
/// a reference nor a function value, so nothing needs to trace them.
pub const NO_CYCLE_FLAG: u32 = 1 << 0;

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
    /// [`NO_CYCLE_FLAG`]; the other bits are zero, reserved.
    pub flags: u32,
    /// Drops a value in place; `None` when the type needs no drop.
    pub drop: Option<DropEntry>,
    /// Enumerates the references a value holds; `None` when the type holds none it can trace.
    pub trace: Option<TraceEntry>,
    /// The type's `==`; `None` when its definer needs none.
    pub equals: Option<EqualsEntry>,
    /// Reserved for a hash entry: null.
    pub hash: *const (),
    /// Reserved for a text entry: null.
    pub text: *const (),
    /// Reserved for method tables: null.
    pub methods: *const (),
    /// The type's name as dumps and reports print it, UTF-8, and its length in bytes.
    pub name: *const u8,
    pub name_length: usize,
    /// The 256-bit fingerprint of the type: the same in every unit and every load that uses the
    /// type, and another when the type's definition changes.
    pub fingerprint: [u8; 32],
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
            hash: core::ptr::null(),
            text: core::ptr::null(),
            methods: core::ptr::null(),
            name: name.as_ptr(),
            name_length: name.len(),
            fingerprint,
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
    /// or in two loads of a module are.
    pub fn matches(&self, other: &TypeDescriptor) -> bool {
        core::ptr::eq(self, other)
            || (self.fingerprint == other.fingerprint
                && self.size == other.size
                && self.alignment == other.alignment)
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
    fn the_layout_crates_types() {
        assert_eq!(size_of::<ObjectHeader>(), 16);
        assert_eq!(size_of::<ObjectHeader>(), HEADER_SIZE);
        assert_eq!(offset_of!(ObjectHeader, count), 0);
        assert_eq!(offset_of!(ObjectHeader, descriptor), 8);

        // The offsets of "Type Descriptors Describe a Type to the Runtime".
        assert_eq!(size_of::<TypeDescriptor>(), 112);
        assert_eq!(align_of::<TypeDescriptor>(), 8);
        assert_eq!(offset_of!(TypeDescriptor, size), 0);
        assert_eq!(offset_of!(TypeDescriptor, alignment), 8);
        assert_eq!(offset_of!(TypeDescriptor, flags), 12);
        assert_eq!(offset_of!(TypeDescriptor, drop), 16);
        assert_eq!(offset_of!(TypeDescriptor, trace), 24);
        assert_eq!(offset_of!(TypeDescriptor, equals), 32);
        assert_eq!(offset_of!(TypeDescriptor, hash), 40);
        assert_eq!(offset_of!(TypeDescriptor, text), 48);
        assert_eq!(offset_of!(TypeDescriptor, methods), 56);
        assert_eq!(offset_of!(TypeDescriptor, name), 64);
        assert_eq!(offset_of!(TypeDescriptor, name_length), 72);
        assert_eq!(offset_of!(TypeDescriptor, fingerprint), 80);
        // An absent entry is a null word.
        assert_eq!(size_of::<Option<DropEntry>>(), 8);
        assert_eq!(size_of::<Option<TraceEntry>>(), 8);
        assert_eq!(size_of::<Option<EqualsEntry>>(), 8);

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
        assert_eq!(size_of::<RuntimeTable>(), 48);

        assert_eq!(OBJECT_LAYOUT_VERSION, 1);
        assert_eq!(RUNTIME_TABLE_VERSION, 1);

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

    #[test]
    fn the_count_words_constants() {
        assert_eq!(ONE_REFERENCE, 65536);
        assert_eq!(NEW_COUNT_WORD, 65536);
        assert_eq!(DESTROYING_COUNT_WORD, 65544);
        assert_eq!(STATIC_COUNT_WORD, 0x4000_0000_0000_0001);
        assert_eq!(reference_count(STATIC_COUNT_WORD), 1 << 46);
        assert_eq!(reference_count(NEW_COUNT_WORD), 1);
        assert_eq!(reference_count(DESTROYING_COUNT_WORD), 1);
        assert_eq!(reference_count((3 * ONE_REFERENCE) | FLAGS_MASK), 3);
        // The flags are distinct bits below the count, and the collector's four are together.
        assert_eq!(
            STATIC_BIT | WEAK_BIT | SHARED_BIT | DESTROYING_BIT | COLLECTOR_MASK,
            FLAGS_MASK
        );
        const { assert!(FLAGS_MASK < ONE_REFERENCE) };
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
        assert!(store.hash.is_null() && store.text.is_null() && store.methods.is_null());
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
        let table = RuntimeTable {
            version: 3,
            object_layout: 1,
            allocate,
            retain: count,
            release: count,
            hold: label,
            unhold: label,
        };
        assert!(table.is_compatible(1, 1));
        assert!(table.is_compatible(3, 1));
        assert!(!table.is_compatible(4, 1));
        assert!(!table.is_compatible(1, 2));
    }
}
