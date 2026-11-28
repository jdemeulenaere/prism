//! Rust modules for the `prism` command (D4, D5, D15 and D16 of `rust-packages`): the provider
//! that builds a graph's crates through `prism-bindings`' umbrella crate, and the loading of the
//! library before a program's code is linked.

// Like the rest of the pipeline, these functions return the pipeline's error itself.
#![allow(clippy::result_large_err)]

use prism_bindings::umbrella::{BuildError, BuiltLibrary, RustBuild};
use prism_bindings::{BindingItem, BindingModule};
use prism_codegen::ForeignFunction;
use prism_object::foreign::{
    ForeignType, LibraryInfo, LIBRARY_INIT_SYMBOL, RECORD_HEADER_SIZE, RECORD_MAGIC, RECORD_VERSION,
};
use prism_pipeline::WorkspaceError;
use prism_resolver::{DependencyGraph, RustModuleError, RustModuleSource, RustModules};
use prism_runtime::RuntimeType;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The environment variable naming the directory Rust modules are built in.
pub const RUST_BUILD_VARIABLE: &str = "PRISM_RUST_BUILD";

/// The libraries this process built or found up to date, by the crate directories they hold.
struct CargoModules {
    built: Mutex<Vec<(Vec<PathBuf>, BuiltLibrary)>>,
    /// The crate directories of the most recent failed build, so `--watch` watches all of them.
    failed: Mutex<Vec<PathBuf>>,
}

static MODULES: CargoModules = CargoModules {
    built: Mutex::new(Vec::new()),
    failed: Mutex::new(Vec::new()),
};

type PrebuiltOverride = (Vec<PathBuf>, Result<BuiltLibrary, RustModuleError>);

thread_local! {
    /// A scoped override of `CargoModules::modules` on the calling thread, so `--watch` can
    /// check Prism files against a background-built library (or surface a background build error
    /// at its import site) without starting cargo or touching loaded foreign functions (D7).
    static PREBUILT: RefCell<Option<PrebuiltOverride>> = const { RefCell::new(None) };
}

/// Runs `action` with `CargoModules::modules` returning `result` when asked for `directories`,
/// without running cargo or mutating global foreign-function state (D7 of `rust-packages`).
pub fn with_prebuilt<T>(
    directories: &[PathBuf],
    result: Result<BuiltLibrary, RustModuleError>,
    action: impl FnOnce() -> T,
) -> T {
    struct Guard(Option<PrebuiltOverride>);
    impl Drop for Guard {
        fn drop(&mut self) {
            PREBUILT.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = PREBUILT.with(|slot| slot.borrow_mut().replace((directories.to_vec(), result)));
    let _guard = Guard(previous);
    action()
}

/// Makes every graph of the process build its Rust modules with cargo.
pub fn install() {
    prism_resolver::install_rust_modules(&MODULES);
}

/// The library this process last built or found fresh for `directories`, if any.
pub fn built_library(directories: &[PathBuf]) -> Option<BuiltLibrary> {
    MODULES
        .built
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .find(|(known, _)| known == directories)
        .map(|(_, library)| library.clone())
}

/// The crate directories of the most recent failed build, if any.
pub fn failed_directories() -> Vec<PathBuf> {
    MODULES
        .failed
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Builds or looks up the library of `directories` without touching global process state, safe
/// to run on a background thread while a program runs (D7 of `rust-packages`). Cargo's output
/// goes to `output` as cargo wrote it.
pub fn build_library(
    directories: &[PathBuf],
    output: &mut dyn FnMut(&str),
) -> Result<BuiltLibrary, RustModuleError> {
    let directory = build_directory().ok_or_else(|| RustModuleError {
        index: None,
        message: "no directory to build Rust modules in: set PRISM_RUST_BUILD".to_string(),
    })?;
    let build = RustBuild { directory };
    build
        .library(directories, output)
        .map_err(|error| match error {
            BuildError::Crate { index, message } => RustModuleError {
                index: Some(index),
                message,
            },
            // The crate cargo names first is the one the error is shown at.
            BuildError::Cargo { message } => RustModuleError {
                index: directories
                    .iter()
                    .enumerate()
                    .filter_map(|(index, directory)| {
                        message
                            .find(&directory.display().to_string())
                            .map(|at| (at, index))
                    })
                    .min()
                    .map(|(_, index)| index),
                message,
            },
        })
}

/// Where Rust modules are built: `PRISM_RUST_BUILD`, else `rust/` of the cache directory, the
/// default one when the cache is off (D15).
pub fn build_directory() -> Option<PathBuf> {
    let directory = match std::env::var_os(RUST_BUILD_VARIABLE).filter(|value| !value.is_empty()) {
        Some(directory) => PathBuf::from(directory),
        None => {
            let variable = |name: &str| {
                std::env::var(name)
                    .ok()
                    .filter(|value| !(name == crate::cache::CACHE_VARIABLE && value == "off"))
            };
            crate::cache::cache_directory(std::env::consts::OS, &variable)?.join("rust")
        }
    };
    // Cargo runs in the generated crate's directory, so a relative directory is made absolute.
    std::path::absolute(&directory).ok()
}

/// The library and modules of the crates `directories`, building them if their fingerprint
/// changed; cargo's output goes to stderr as cargo wrote it.
pub fn library_of(directories: &[PathBuf]) -> Result<BuiltLibrary, RustModuleError> {
    let library = match build_library(directories, &mut |output| eprint!("{}", output)) {
        Ok(library) => library,
        Err(error) => {
            *MODULES
                .failed
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = directories.to_vec();
            return Err(error);
        }
    };
    MODULES
        .failed
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clear();
    // A check compares the modules' externals with these entries; a run fills their addresses
    // once the library is loaded (`load`). Never overwrite an already-loaded shim with null.
    let loaded_symbols: HashSet<String> = {
        let loaded = LOADED
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loaded
            .iter()
            .flat_map(|entry| entry.symbols.iter().cloned())
            .collect()
    };
    prism_codegen::register_foreign_functions(
        library
            .modules
            .iter()
            .flat_map(|module| &module.items)
            .filter(|item| !loaded_symbols.contains(&item.symbol))
            .map(|item| foreign_function(item, std::ptr::null())),
    );
    let mut built = MODULES
        .built
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    built.retain(|(known, _)| known != directories);
    built.push((directories.to_vec(), library.clone()));
    Ok(library)
}

fn modules_from_library(library: &BuiltLibrary) -> Vec<RustModuleSource> {
    library
        .modules
        .iter()
        .map(|module| RustModuleSource {
            source: module.prism_source(),
            items: module
                .items
                .iter()
                .map(|item| (item.prism_name.clone(), item.hash().0))
                .collect(),
        })
        .collect()
}

impl RustModules for CargoModules {
    fn modules(&self, directories: &[PathBuf]) -> Result<Vec<RustModuleSource>, RustModuleError> {
        let prebuilt = PREBUILT.with(|slot| {
            let borrowed = slot.borrow();
            match borrowed.as_ref() {
                Some((expected, result)) if expected.as_slice() == directories => {
                    Some(result.clone())
                }
                _ => None,
            }
        });
        if let Some(result) = prebuilt {
            return result.map(|library| modules_from_library(&library));
        }
        let library = library_of(directories)?;
        Ok(modules_from_library(&library))
    }
}

/// What `prism bindings <directory>` prints: the declarations a file that imports the crate in
/// `directory` sees, building it if its fingerprint changed.
pub fn bindings(directory: &Path) -> Result<String, String> {
    let directory = std::path::absolute(directory)
        .map_err(|error| format!("error: cannot read {}: {}\n", directory.display(), error))?;
    if !directory.join("Cargo.toml").is_file() {
        return Err(format!(
            "error: {} holds no Cargo.toml: it is not a Rust crate\n",
            directory.display()
        ));
    }
    let library = library_of(std::slice::from_ref(&directory)).map_err(|error| {
        let mut message = error.message;
        if !message.ends_with('\n') {
            message.push('\n');
        }
        message
    })?;
    Ok(library.modules[0].declarations())
}

/// The machine type of a value of `ty` in the external convention.
fn machine_type(ty: ForeignType) -> Option<RuntimeType> {
    Some(match ty {
        ForeignType::Unit => return None,
        ForeignType::Byte | ForeignType::Boolean => RuntimeType::I8,
        ForeignType::Short => RuntimeType::I16,
        ForeignType::Int => RuntimeType::I32,
        ForeignType::Long => RuntimeType::I64,
        ForeignType::Float => RuntimeType::F32,
        ForeignType::Double => RuntimeType::F64,
        ForeignType::String => RuntimeType::Pointer,
    })
}

/// The entry of `item`'s shim at `address`: its parameters, then the call's location.
fn foreign_function(item: &BindingItem, address: *const u8) -> ForeignFunction {
    let mut parameters: Vec<RuntimeType> = item
        .parameters
        .iter()
        .filter_map(|(_, ty)| machine_type(*ty))
        .collect();
    parameters.push(RuntimeType::Pointer);
    ForeignFunction {
        symbol: item.symbol.clone(),
        parameters,
        result: machine_type(item.result),
        address,
    }
}

/// A library loaded with `dlopen`, never closed: a library is never unloaded or replaced in
/// place (D7). The loader calls the C functions directly (D20): no crate of its own.
#[derive(Clone, Copy)]
struct Library(*mut std::ffi::c_void);

// SAFETY: a `dlopen` handle may be used from any thread.
unsafe impl Send for Library {}

extern "C" {
    fn dlopen(path: *const std::ffi::c_char, mode: i32) -> *mut std::ffi::c_void;
    fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char)
        -> *mut std::ffi::c_void;
    fn dlerror() -> *const std::ffi::c_char;
}

/// `RTLD_NOW | RTLD_LOCAL`.
#[cfg(target_vendor = "apple")]
const OPEN_MODE: i32 = 0x2 | 0x4;
#[cfg(not(target_vendor = "apple"))]
const OPEN_MODE: i32 = 0x2;

impl Library {
    /// The library at `path`, loaded, or the loader's message.
    ///
    /// # Safety
    ///
    /// Loading runs the library's initializers.
    unsafe fn open(path: &Path) -> Result<Library, String> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "its path holds a NUL byte".to_string())?;
        // SAFETY: a C string; the caller accepts running the initializers.
        let handle = unsafe { dlopen(path.as_ptr(), OPEN_MODE) };
        if handle.is_null() {
            // SAFETY: `dlerror` gives the last error of this thread as a C string, or null.
            let message = unsafe { dlerror() };
            return Err(if message.is_null() {
                "dlopen failed".to_string()
            } else {
                // SAFETY: as above.
                unsafe { std::ffi::CStr::from_ptr(message) }
                    .to_string_lossy()
                    .into_owned()
            });
        }
        Ok(Library(handle))
    }

    /// The address of the symbol `name`, if the library exports it.
    fn symbol(self, name: &str) -> Option<*const u8> {
        let name = std::ffi::CString::new(name).ok()?;
        // SAFETY: a handle `dlopen` gave and a C string.
        let address = unsafe { dlsym(self.0, name.as_ptr()) };
        (!address.is_null()).then_some(address as *const u8)
    }
}

struct LoadedLibrary {
    path: PathBuf,
    library: Library,
    symbols: HashSet<String>,
}

/// The libraries this process loaded, by path, kept loaded until it exits.
static LOADED: Mutex<Vec<LoadedLibrary>> = Mutex::new(Vec::new());

/// Loads the library of `graph`'s Rust modules, if it has any, hands it the runtime table, checks
/// that it exports the records the program was checked against, and links each item's external
/// to its shim (D5 and D16). A program without a Rust module does nothing here.
pub fn load(graph: &DependencyGraph) -> Result<(), WorkspaceError> {
    let mut directories: Vec<PathBuf> = graph
        .nodes
        .values()
        .filter(|node| node.is_rust_module())
        .map(|node| node.path.clone())
        .collect();
    if directories.is_empty() {
        return Ok(());
    }
    directories.sort();
    let library = MODULES
        .built
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .find(|(known, _)| *known == directories)
        .map(|(_, library)| library.clone());
    let Some(library) = library else {
        return Err(WorkspaceError::ForeignLibrary {
            library: directories[0].clone(),
            reason: "the program's Rust modules were not built in this process".to_string(),
        });
    };
    // The items the program was checked against: what its graph's modules hold.
    let checked: Vec<&BindingModule> = library.modules.iter().collect();
    load_library(&library.library, &checked)
}

/// [`load`] of the library at `path`, whose items must export the records of `modules`.
pub fn load_library(path: &Path, modules: &[&BindingModule]) -> Result<(), WorkspaceError> {
    let refuse = |reason: String| WorkspaceError::ForeignLibrary {
        library: path.to_path_buf(),
        reason,
    };
    let library = {
        let mut loaded = LOADED
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match loaded.iter().find(|entry| entry.path == path) {
            Some(entry) => entry.library,
            None => {
                // SAFETY: loading runs the library's initializers, Rust code built from the
                // crates the program imports, which is what running the program means.
                let library = unsafe { Library::open(path) }
                    .map_err(|error| refuse(format!("it cannot be loaded: {}", error)))?;
                initialize(library).map_err(refuse)?;
                loaded.push(LoadedLibrary {
                    path: path.to_path_buf(),
                    library,
                    symbols: HashSet::new(),
                });
                library
            }
        }
    };
    let mut functions = Vec::new();
    let mut symbols = Vec::new();
    for module in modules {
        for item in &module.items {
            // SAFETY: every exported `prism_record_*` static starts with the fixed 6-byte
            // header (`PRB`, version, body length). Validate the header's length first before
            // reading the full body so a shorter rebuilt record is never read out of bounds.
            let matches = library
                .symbol(&item.record_symbol())
                .is_some_and(|address| unsafe { exported_record_matches(address, &item.record) });
            if !matches {
                return Err(refuse(format!(
                    "it does not export the record of '{}' the program was checked against: \
                     the library changed after the check",
                    item.prism_name
                )));
            }
            let address = library
                .symbol(&item.symbol)
                .ok_or_else(|| refuse(format!("it has no shim for '{}'", item.prism_name)))?;
            symbols.push(item.symbol.clone());
            functions.push(foreign_function(item, address));
        }
    }
    prism_codegen::register_foreign_functions(functions);
    let mut loaded = LOADED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(entry) = loaded.iter_mut().find(|entry| entry.path == path) {
        entry.symbols.extend(symbols);
    }
    Ok(())
}

/// Whether the exported `prism_record_*` static at `address` equals `expected`, validating its
/// fixed 6-byte header (`RECORD_MAGIC`, `RECORD_VERSION`, `body_len`) before constructing a slice
/// of the full record so a rebuilt library with a shorter record is never read out of bounds.
///
/// # Safety
///
/// `address` must point to a readable `prism_record_*` static of at least `RECORD_HEADER_SIZE`
/// bytes whose declared `RECORD_HEADER_SIZE + body_len` bytes are readable when magic and version
/// match.
unsafe fn exported_record_matches(address: *const u8, expected: &[u8]) -> bool {
    if address.is_null() || expected.len() < RECORD_HEADER_SIZE {
        return false;
    }
    // SAFETY: caller promises at least `RECORD_HEADER_SIZE` readable bytes at `address`.
    let header = unsafe { std::slice::from_raw_parts(address, RECORD_HEADER_SIZE) };
    if header[..3] != RECORD_MAGIC || header[3] != RECORD_VERSION {
        return false;
    }
    let body_length = u16::from_le_bytes([header[4], header[5]]) as usize;
    let Some(total_length) = RECORD_HEADER_SIZE.checked_add(body_length) else {
        return false;
    };
    if total_length != expected.len() {
        return false;
    }
    // SAFETY: magic, version and `total_length == expected.len()` all matched.
    let exported = unsafe { std::slice::from_raw_parts(address, total_length) };
    exported == expected
}

/// Calls the library's initialization entry with the runtime table and checks what it was built
/// against.
fn initialize(library: Library) -> Result<(), String> {
    let address = library.symbol(LIBRARY_INIT_SYMBOL).ok_or_else(|| {
        "it has no initialization entry: its crates do not depend on the `prism` crate".to_string()
    })?;
    // SAFETY: the entry has the `LibraryInit` signature, which the `prism` crate defines.
    let init: prism_object::foreign::LibraryInit = unsafe { std::mem::transmute(address) };
    let mut info = LibraryInfo::default();
    // SAFETY: the table is a static of the runtime, valid for the whole process; `info` is
    // writable.
    let kept = unsafe { init(prism_runtime::prism_rt_runtime_table(), &mut info) };
    accept(&info, kept)
}

/// Whether a library that reports `info` and kept the table (`kept`) can run (D6 and D16).
pub fn accept(info: &LibraryInfo, kept: bool) -> Result<(), String> {
    if info.object_layout != prism_object::OBJECT_LAYOUT_VERSION
        || info.table_version > prism_object::RUNTIME_TABLE_VERSION
        || !kept
    {
        return Err(format!(
            "it was built for runtime table {} and object layout {}, and this runtime has table {} and layout {}: rebuild it with this compiler's `prism` crate",
            info.table_version,
            info.object_layout,
            prism_object::RUNTIME_TABLE_VERSION,
            prism_object::OBJECT_LAYOUT_VERSION
        ));
    }
    if info.record_version != u32::from(RECORD_VERSION) {
        return Err(format!(
            "its records have format version {}, and this compiler reads version {}",
            info.record_version, RECORD_VERSION
        ));
    }
    if info.unwinds == 0 {
        return Err(
            "it was built with panic = \"abort\", so a panic in it would end the program instead of raising an error: build it with panic = \"unwind\"".to_string(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built() -> LibraryInfo {
        LibraryInfo {
            table_version: prism_object::RUNTIME_TABLE_VERSION,
            object_layout: prism_object::OBJECT_LAYOUT_VERSION,
            record_version: u32::from(RECORD_VERSION),
            unwinds: 1,
        }
    }

    /// code-generation: "A Library Is Refused Unless It Matches", for each reason.
    #[test]
    fn a_library_is_accepted_only_when_it_matches() {
        assert_eq!(accept(&built(), true), Ok(()));
        let abort = LibraryInfo {
            unwinds: 0,
            ..built()
        };
        assert!(accept(&abort, true)
            .unwrap_err()
            .contains("panic = \"abort\""));
        let newer = LibraryInfo {
            table_version: prism_object::RUNTIME_TABLE_VERSION + 1,
            ..built()
        };
        assert!(accept(&newer, false).unwrap_err().contains("runtime table"));
        let records = LibraryInfo {
            record_version: 9,
            ..built()
        };
        assert!(accept(&records, true)
            .unwrap_err()
            .contains("format version"));
    }

    #[test]
    fn a_shorter_exported_record_is_rejected_without_reading_past_its_length() {
        let mut expected = vec![b'P', b'R', b'B', RECORD_VERSION, 0, 0];
        let body = b"long expected record body with extra bytes";
        expected[4..6].copy_from_slice(&(body.len() as u16).to_le_bytes());
        expected.extend_from_slice(body);

        // A valid shorter record of only 8 bytes: must fail at the 6-byte header length check
        // without ever reading `expected.len()` bytes from `shorter`.
        let shorter: Vec<u8> = vec![b'P', b'R', b'B', RECORD_VERSION, 2, 0, b'o', b'k'];
        // SAFETY: `shorter` is an 8-byte readable buffer with valid 6-byte header declaring 2 body bytes.
        assert!(!unsafe { exported_record_matches(shorter.as_ptr(), &expected) });

        // Exact match succeeds.
        // SAFETY: `expected` has a valid header matching its full length.
        assert!(unsafe { exported_record_matches(expected.as_ptr(), &expected) });

        // Same length, different body byte fails.
        let mut mutated = expected.clone();
        *mutated.last_mut().unwrap() ^= 1;
        // SAFETY: `mutated` has the same valid length.
        assert!(!unsafe { exported_record_matches(mutated.as_ptr(), &expected) });

        // Wrong magic fails at the 6-byte header.
        let bad_magic = [b'X', b'Y', b'Z', RECORD_VERSION, 0, 0];
        // SAFETY: 6 readable bytes.
        assert!(!unsafe { exported_record_matches(bad_magic.as_ptr(), &expected) });
    }
}
