//! The descriptor of a closure (D1, D2 and D9 of `shared-function-values`): what follows a
//! closure's [`TypeDescriptor`](crate::TypeDescriptor), from which generated code calls a
//! function value and the runtime releases, traces, compares and promotes a closure object.
//!
//! A function value is a reference to a closure object: an object like any other, whose
//! contents are the closure's captures at the offsets its code reads them. Its descriptor has
//! [`CLOSURE_FLAG`](crate::CLOSURE_FLAG) and is followed in memory by a [`ClosureTable`] and the
//! table's [`Capture`] records:
//!
//! ```text
//! descriptor + 0     TypeDescriptor   size and alignment of the captures, the entries
//! descriptor + 128   ClosureTable     { slot, site, flags, capture_count }
//! descriptor + 152   Capture          [capture_count], in capture order
//! ```
//!
//! A call loads the descriptor from the object's header, the address of the code's slot from
//! [`SLOT_OFFSET`] of the descriptor and the code from the slot, and passes the object's
//! reference as the code's environment.
//!
//! A closure object is in one of three places, with one layout: static data, for a closure
//! that captures nothing ([`STATIC_COUNT_WORD`](crate::STATIC_COUNT_WORD)); the frame of the
//! function that built it ([`FRAME_COUNT_WORD`](crate::FRAME_COUNT_WORD)); or the heap,
//! counted. Giving up a reference to any of them is the release of an object, which changes
//! nothing but the count of a static or a frame object.

use crate::{Location, TypeDescriptor};

/// The offset of a closure's [`ClosureTable`] from its descriptor: right after it.
pub const TABLE_OFFSET: usize = core::mem::size_of::<TypeDescriptor>();

/// The offset, from a closure's descriptor, of the address of the function-table slot that
/// holds the closure's code: the second load of a call.
pub const SLOT_OFFSET: usize = TABLE_OFFSET;

/// The offset of the first [`Capture`] record from a closure's descriptor.
pub const CAPTURES_OFFSET: usize = TABLE_OFFSET + core::mem::size_of::<ClosureTable>();

/// The flag of a closure whose captures are addresses of places in the frame that built it:
/// its objects live in that frame and are never promoted.
pub const BORROWING: u32 = 1 << 0;

/// The flag of a closure whose capture records describe every capture, so that the runtime
/// releases, traces, compares and promotes its objects from them. Without it the records are
/// absent, the descriptor's own entries are generated code, and its objects are built on the
/// heap: a closure that holds a single-owner value.
pub const DESCRIBED: u32 = 1 << 1;

/// The flag of a part closure (D11 of `shared-function-values`, D-024): a heap closure object
/// whose capture at offset 0 is an uncounted reference to its owner object.
pub const PART: u32 = 1 << 2;

/// A capture of 1 byte compared as it is: a `Boolean`, a `Byte`.
pub const CAPTURE_BITS_8: u32 = 1;
/// A capture of 2 bytes compared as they are: a `Short`.
pub const CAPTURE_BITS_16: u32 = 2;
/// A capture of 4 bytes compared as they are: an `Int`, a `Char`, an enum class's entry.
pub const CAPTURE_BITS_32: u32 = 3;
/// A capture of 8 bytes compared as they are: a `Long`.
pub const CAPTURE_BITS_64: u32 = 4;
/// A `Float`, compared as Kotlin's boxed value (every NaN equal, `-0.0f != 0.0f`; D8).
pub const CAPTURE_FLOAT: u32 = 5;
/// A `Double`, compared as Kotlin's boxed value (every NaN equal, `-0.0 != 0.0`; D8).
pub const CAPTURE_DOUBLE: u32 = 6;
/// A reference to a string, never null: counted, compared by content.
pub const CAPTURE_STRING: u32 = 7;
/// A reference to an object, never null: counted, traced, compared by identity.
pub const CAPTURE_OBJECT: u32 = 8;
/// A uniform word (`null`, an immediate or a reference): counted and traced when it is a
/// reference, compared as a kept word is.
pub const CAPTURE_WORD: u32 = 9;
/// The address of a place the closure does not own: 8 bytes compared as they are, neither
/// counted nor traced.
pub const CAPTURE_ADDRESS: u32 = 10;
/// A reference to a closure object (or null for a nullable function value): counted, traced,
/// promoted via `prism_rt_closure_share`, and compared by `FunctionValue::equals` (D8).
pub const CAPTURE_FUNCTION: u32 = 11;
/// The uncounted owner object of a part closure, always at offset 0 (D11 of
/// `shared-function-values`, D-024): neither released nor traced by the closure's entries, and
/// compared by pointer identity.
pub const CAPTURE_PART_OWNER: u32 = 12;

/// What follows a closure's descriptor.
#[repr(C)]
#[derive(Debug)]
pub struct ClosureTable {
    /// The function-table slot that holds the closure's code, read atomically.
    pub slot: *const usize,
    /// Where the closure's lambda is written, or null: the creation site of an object made by
    /// a promotion.
    pub site: *const Location,
    /// [`BORROWING`] and [`DESCRIBED`]; the other bits are zero, reserved.
    pub flags: u32,
    /// How many [`Capture`] records follow.
    pub capture_count: u32,
}

// SAFETY: a closure table is static, read-only data.
unsafe impl Sync for ClosureTable {}
unsafe impl Send for ClosureTable {}

/// One capture of a closure.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capture {
    /// One of the `CAPTURE_*` kinds.
    pub kind: u32,
    /// Its offset from the object's reference.
    pub offset: u32,
}

impl ClosureTable {
    /// The table of the closure descriptor `descriptor`.
    ///
    /// # Safety
    ///
    /// `descriptor` must be a descriptor with [`CLOSURE_FLAG`](crate::CLOSURE_FLAG), followed
    /// by its table.
    pub const unsafe fn of(descriptor: *const TypeDescriptor) -> *const ClosureTable {
        descriptor.cast::<u8>().add(TABLE_OFFSET).cast()
    }

    /// The capture records that follow the table: none for a closure that is not
    /// [`DESCRIBED`].
    ///
    /// # Safety
    ///
    /// `self` must be a table followed by its `capture_count` records.
    pub unsafe fn captures(&self) -> &[Capture] {
        let start = (self as *const ClosureTable).add(1).cast::<Capture>();
        core::slice::from_raw_parts(start, self.capture_count as usize)
    }
}

/// The size of a closure's descriptor with its table and `captures` capture records.
pub const fn descriptor_size(captures: usize) -> usize {
    CAPTURES_OFFSET + captures * core::mem::size_of::<Capture>()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout generated code writes: the table right after the descriptor, its slot
    /// first, in 24 bytes, and a capture in 8.
    #[test]
    fn the_layout_of_a_closure_table() {
        assert_eq!(TABLE_OFFSET, 128);
        assert_eq!(SLOT_OFFSET, 128);
        assert_eq!(core::mem::size_of::<ClosureTable>(), 24);
        assert_eq!(core::mem::offset_of!(ClosureTable, slot), 0);
        assert_eq!(core::mem::offset_of!(ClosureTable, site), 8);
        assert_eq!(core::mem::offset_of!(ClosureTable, flags), 16);
        assert_eq!(core::mem::offset_of!(ClosureTable, capture_count), 20);
        assert_eq!(core::mem::size_of::<Capture>(), 8);
        assert_eq!(CAPTURES_OFFSET, 152);
        assert_eq!(descriptor_size(3), 152 + 24);
    }
}
