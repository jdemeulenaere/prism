//! Task 2.2 of `rust-packages`: a crate's records read back from its own section, and its shims
//! called by hand with the runtime's table, as the JIT calls them.

use prism_object::foreign::{ForeignType, LibraryInfo};
use prism_object::{Location, RuntimeTable};
use prism_runtime::errors::ErrorWord;

#[prism::export]
pub fn add_all(first_value: i32, second: i64, scale: f64, loud: bool) -> usize {
    let total = (i64::from(first_value) + second) as f64 * scale;
    if loud {
        total as usize * 10
    } else {
        total as usize
    }
}

#[prism::export]
pub fn greet(name: &str) -> String {
    format!("Hello, {name}!")
}

#[prism::export]
pub fn shout(text: String) {
    assert!(!text.is_empty());
}

#[prism::export]
pub fn fail(user: i32) -> i32 {
    if user == 0 {
        panic!("no such user");
    }
    if user == 1 {
        std::panic::panic_any(7);
    }
    user
}

#[prism::export]
pub fn location() -> i32 {
    7
}

#[prism::export]
pub fn p0(x: i32) -> i32 {
    x + 1
}

#[prism::export]
pub fn h0(x: i32) -> i32 {
    x * 2
}

#[prism::export]
pub fn outcome() -> i32 {
    11
}

#[prism::export]
pub fn value() -> i32 {
    13
}

type Shim1 = unsafe extern "C" fn(*const *const u8, *const Location) -> *mut u8;

fn table() -> &'static RuntimeTable {
    static INIT: std::sync::Once = std::sync::Once::new();
    // SAFETY: the runtime's table is a static of this process.
    let table = unsafe { &*prism_runtime::prism_rt_runtime_table() };
    INIT.call_once(|| {
        let mut info = LibraryInfo::default();
        // SAFETY: a valid table and a writable info.
        assert!(unsafe { prism::prism_library_init(table, &mut info) });
        assert_eq!(info.record_version, 1);
        assert_eq!(info.unwinds, 1);
    });
    table
}

static LOCATION: Location = Location::new("ui/main.prism", 3, 5);

/// rust-interop: "What Prism sees", from the test executable's own section.
#[test]
fn the_records_are_read_back_from_the_section() {
    let executable = std::env::current_exe().unwrap();
    let module = prism_bindings::BindingModule::read_library(&executable).unwrap();
    let names: Vec<&str> = module
        .items
        .iter()
        .map(|item| item.prism_name.as_str())
        .collect();
    assert_eq!(
        names,
        ["addAll", "fail", "greet", "h0", "location", "outcome", "p0", "shout", "value"]
    );
    let add_all = module.item("addAll").unwrap();
    assert_eq!(
        add_all.declaration(),
        "public fun addAll(firstValue: Int, second: Long, scale: Double, loud: Boolean): Long"
    );
    assert_eq!(add_all.symbol, "prism_export_exports__add_all");
    assert_eq!(module.item("shout").unwrap().result, ForeignType::Unit);
    // The exported static is the record the section holds.
    assert_eq!(add_all.record, prism_record_exports__add_all.to_vec());
}

#[test]
fn a_shim_over_numbers() {
    table();
    // SAFETY: the shim's arguments are what Prism passes.
    let total = unsafe { prism_export_exports__add_all(2, 40, 1.5, 1, &LOCATION) };
    assert_eq!(total, 630);
    // Exported functions named after shim internals (`location`, `p0`, `h0`, `outcome`, `value`).
    // SAFETY: same as above.
    unsafe {
        assert_eq!(prism_export_exports__location(&LOCATION), 7);
        assert_eq!(prism_export_exports__p0(4, &LOCATION), 5);
        assert_eq!(prism_export_exports__h0(4, &LOCATION), 8);
        assert_eq!(prism_export_exports__outcome(&LOCATION), 11);
        assert_eq!(prism_export_exports__value(&LOCATION), 13);
    }
}

/// rust-interop: "Strings cross without a copy when they can".
#[test]
fn a_lent_string_and_a_returned_string() {
    let table = table();
    let shim: Shim1 = prism_export_exports__greet;
    for (text, expected) in [
        ("Ada", "Hello, Ada!"),
        ("", "Hello, !"),
        ("héllo ✓", "Hello, héllo ✓!"),
    ] {
        // SAFETY: the strings are made and released through the table; the shim lends `name`.
        unsafe {
            let name = (table.string_from_utf8)(text.as_ptr(), text.len());
            let result = shim(&name.cast_const(), &LOCATION);
            let mut length = 0;
            let bytes = (table.string_utf8)(result, &mut length);
            let greeting = std::str::from_utf8(std::slice::from_raw_parts(bytes, length)).unwrap();
            assert_eq!(greeting, expected);
            (table.release)(result);
            (table.release)(name);
        }
    }
    // A lone surrogate is copied with U+FFFD.
    let units = [u16::from(b'a'), 0xD800, u16::from(b'b')];
    // SAFETY: as above.
    unsafe {
        let name = (table.string_from_utf16)(units.as_ptr(), units.len());
        let result = shim(&name.cast_const(), &LOCATION);
        let mut length = 0;
        let bytes = (table.string_utf8)(result, &mut length);
        let greeting = std::str::from_utf8(std::slice::from_raw_parts(bytes, length)).unwrap();
        assert_eq!(greeting, "Hello, a\u{FFFD}b!");
        (table.release)(result);
        (table.release)(name);
        let shout: unsafe extern "C" fn(*const *const u8, *const Location) =
            prism_export_exports__shout;
        let text = (table.string_from_utf8)(b"x".as_ptr(), 1);
        shout(&text.cast_const(), &LOCATION);
        (table.release)(text);
    }
}

/// rust-interop: "A panic in main", at the level of the shim: the panic is raised at the
/// location Prism passed, through the trampoline as generated code is called.
#[test]
fn a_panic_is_raised_at_the_prism_call() {
    table();
    let _lock = prism_runtime::test_lock();
    let shim = prism_export_exports__fail as *const () as usize;
    let location = std::ptr::addr_of!(LOCATION) as u64;
    for (user, message) in [(0u64, "no such user"), (1, "Box<dyn Any>")] {
        // SAFETY: the shim holds nothing when it raises; the error is released below.
        unsafe {
            let (error, _) = prism_runtime::unwind::protected_call2(shim, user, location);
            assert!(error.is_error());
            let report = prism_runtime::errors::report_text(error);
            assert_eq!(
                report,
                format!(
                    "panic: RustPanicException: {}\n  at ui/main.prism:3:5\n",
                    message
                )
            );
            prism_runtime::prism_rt_object_release(error.0 as *mut u8);
        }
    }
    // SAFETY: as above; a call that returns gives no error.
    let (error, result) = unsafe { prism_runtime::unwind::protected_call2(shim, 9, location) };
    assert_eq!((error, result as i32), (ErrorWord::NONE, 9));
}
