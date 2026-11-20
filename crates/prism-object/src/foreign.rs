//! The contract between the runtime and a Rust library a program imports (D13 and D16 of
//! `rust-packages`): the binding record's format, the type codes it uses, and what the library's
//! initialization entry gives back. The `prism` crate writes records and answers the entry; the
//! compiler reads both.

/// The first three bytes of every binding record.
pub const RECORD_MAGIC: [u8; 3] = *b"PRB";

/// The version of the record format, the record's fourth byte. It rises with any change of the
/// format.
pub const RECORD_VERSION: u8 = 1;

/// The bytes of a record before its body: the magic, the version and a little-endian `u16`
/// length of the body.
pub const RECORD_HEADER_SIZE: usize = 6;

/// The section that holds the records, as `segment,section` on Mach-O.
pub const MACHO_SECTION: (&str, &str) = ("__DATA", "prism_meta");

/// The section that holds the records on ELF.
pub const ELF_SECTION: &str = "prism_meta";

/// The symbol of the library's initialization entry, [`LibraryInit`].
pub const LIBRARY_INIT_SYMBOL: &str = "prism_library_init";

/// The prefix of the symbol of an item's shim; its record's static is named with
/// [`RECORD_SYMBOL_PREFIX`] in its place.
pub const SHIM_SYMBOL_PREFIX: &str = "prism_export_";

/// The prefix of the symbol of an item's exported record.
pub const RECORD_SYMBOL_PREFIX: &str = "prism_record_";

/// The type of a parameter or a result in a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum ForeignType {
    Unit = 0,
    Byte = 1,
    Short = 2,
    Int = 3,
    Long = 4,
    Float = 5,
    Double = 6,
    Boolean = 7,
    String = 8,
}

impl ForeignType {
    /// The type of code `code`.
    pub const fn from_code(code: u8) -> Option<ForeignType> {
        Some(match code {
            0 => ForeignType::Unit,
            1 => ForeignType::Byte,
            2 => ForeignType::Short,
            3 => ForeignType::Int,
            4 => ForeignType::Long,
            5 => ForeignType::Float,
            6 => ForeignType::Double,
            7 => ForeignType::Boolean,
            8 => ForeignType::String,
            _ => return None,
        })
    }

    /// Its name in Prism source.
    pub const fn prism_name(self) -> &'static str {
        match self {
            ForeignType::Unit => "Unit",
            ForeignType::Byte => "Byte",
            ForeignType::Short => "Short",
            ForeignType::Int => "Int",
            ForeignType::Long => "Long",
            ForeignType::Float => "Float",
            ForeignType::Double => "Double",
            ForeignType::Boolean => "Boolean",
            ForeignType::String => "String",
        }
    }
}

/// What a library's initialization entry writes: what it was built against.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LibraryInfo {
    /// The [`crate::RUNTIME_TABLE_VERSION`] the library was built against.
    pub table_version: u32,
    /// The [`crate::OBJECT_LAYOUT_VERSION`] the library was built against.
    pub object_layout: u32,
    /// The [`RECORD_VERSION`] of its records.
    pub record_version: u32,
    /// 1 when the library unwinds on a panic, 0 when it was built with `panic = "abort"`.
    pub unwinds: u32,
}

/// The library's initialization entry: it keeps `table` for its shims when it can use it, and
/// writes what it was built against through `info` in every case. It returns whether it keeps
/// the table.
pub type LibraryInit =
    unsafe extern "C" fn(table: *const crate::RuntimeTable, info: *mut LibraryInfo) -> bool;
