//! The table of a data class (D2 of `data-enum-sealed`): what the runtime's `equals`,
//! `hashCode` and `toString` of data classes read to compare, hash and print an object of one,
//! so that a data class's unit compiles no glue of its own for them, only static data.
//!
//! ```text
//! DataClassTable  { name, name_length, property_count, step_count }
//! DataProperty    [property_count], in the primary constructor's order
//! EqualityStep    [step_count], in the same order
//! ```
//!
//! A property is read at its offset from the object's reference, by its kind. Equality walks
//! the steps: properties compared by their bits that lie next to each other in the object are
//! one step, compared as one range of bytes; any other property is a step of its own.

/// A `Byte`: 1 byte, signed.
pub const DATA_BYTE: u32 = 1;
/// A `Short`: 2 bytes, signed.
pub const DATA_SHORT: u32 = 2;
/// An `Int`: 4 bytes.
pub const DATA_INT: u32 = 3;
/// A `Long`: 8 bytes.
pub const DATA_LONG: u32 = 4;
/// A `Char`: its UTF-16 unit in 4 bytes.
pub const DATA_CHAR: u32 = 5;
/// A `Boolean`: 1 byte, 0 or 1.
pub const DATA_BOOLEAN: u32 = 6;
/// A `Float`: 4 bytes, compared and hashed by its bits with every NaN one value.
pub const DATA_FLOAT: u32 = 7;
/// A `Double`: 8 bytes, as a `Float`.
pub const DATA_DOUBLE: u32 = 8;
/// A `String`: a reference, compared by content (null only while the object is built).
pub const DATA_STRING: u32 = 9;
/// A word: an object, an interface value, an `Any`, a type parameter's value or the nullable
/// of one, compared, hashed and printed by the word's operations.
pub const DATA_WORD: u32 = 10;
/// A `Unit`: nothing to read.
pub const DATA_UNIT: u32 = 11;
/// The flag of the nullable of a scalar kind: a tag byte at the property's offset, 0 for
/// `null`, and the scalar at [`DataProperty::payload`] from it.
pub const DATA_NULLABLE: u32 = 1 << 8;
/// An equality step of bytes compared as they are: [`EqualityStep::length`] bytes.
pub const DATA_BITS: u32 = 1 << 9;

/// The table of a data class, followed by its properties and its equality steps.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DataClassTable {
    /// The class's simple name, UTF-8, which its text starts with.
    pub name: *const u8,
    pub name_length: u32,
    /// How many [`DataProperty`] records follow the table.
    pub property_count: u32,
    /// How many [`EqualityStep`] records follow the properties.
    pub step_count: u32,
    /// Zero, reserved.
    pub reserved: u32,
}

/// One primary constructor property of a data class.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DataProperty {
    /// Its name, UTF-8.
    pub name: *const u8,
    pub name_length: u32,
    /// Its offset from the object's reference.
    pub offset: u32,
    /// One of the `DATA_*` kinds, with [`DATA_NULLABLE`] for the nullable of a scalar.
    pub kind: u32,
    /// For a nullable scalar, the offset of the scalar from the tag; 0 otherwise.
    pub payload: u32,
}

/// One step of a data class's equality.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct EqualityStep {
    /// [`DATA_BITS`], or the kind of the one property the step compares.
    pub kind: u32,
    /// The offset of what it compares from the object's reference.
    pub offset: u32,
    /// For [`DATA_BITS`], how many bytes; 0 otherwise.
    pub length: u32,
    /// For a nullable scalar, the offset of the scalar from the tag; 0 otherwise.
    pub payload: u32,
}

/// The size of a [`DataClassTable`] with `properties` properties and `steps` steps.
pub const fn data_class_table_size(properties: usize, steps: usize) -> usize {
    core::mem::size_of::<DataClassTable>()
        + properties * core::mem::size_of::<DataProperty>()
        + steps * core::mem::size_of::<EqualityStep>()
}

impl DataClassTable {
    /// The properties that follow the table.
    ///
    /// # Safety
    ///
    /// `self` must be a table followed by its `property_count` properties.
    pub unsafe fn properties(&self) -> &[DataProperty] {
        let start = (self as *const DataClassTable)
            .add(1)
            .cast::<DataProperty>();
        core::slice::from_raw_parts(start, self.property_count as usize)
    }

    /// The equality steps that follow the properties.
    ///
    /// # Safety
    ///
    /// As for [`Self::properties`], and followed by its `step_count` steps.
    pub unsafe fn steps(&self) -> &[EqualityStep] {
        let start = (self as *const DataClassTable)
            .add(1)
            .cast::<DataProperty>()
            .add(self.property_count as usize)
            .cast::<EqualityStep>();
        core::slice::from_raw_parts(start, self.step_count as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout generated code writes: the table in 24 bytes, a property in 24, a step in 16,
    /// all aligned to 8.
    #[test]
    fn the_layout_of_a_data_class_table() {
        assert_eq!(core::mem::size_of::<DataClassTable>(), 24);
        assert_eq!(core::mem::size_of::<DataProperty>(), 24);
        assert_eq!(core::mem::size_of::<EqualityStep>(), 16);
        assert_eq!(core::mem::offset_of!(DataClassTable, property_count), 12);
        assert_eq!(core::mem::offset_of!(DataClassTable, step_count), 16);
        assert_eq!(core::mem::offset_of!(DataProperty, offset), 12);
        assert_eq!(core::mem::offset_of!(DataProperty, kind), 16);
        assert_eq!(core::mem::offset_of!(DataProperty, payload), 20);
        assert_eq!(data_class_table_size(2, 1), 24 + 48 + 16);
    }
}
