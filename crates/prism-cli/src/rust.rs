//! Rust modules for the `prism` command (D4, D5, D15 and D16 of `rust-packages`): the provider
//! that builds a graph's crates through `prism-bindings`' umbrella crate, and the loading of the
//! library before a program's code is linked.

// Like the rest of the pipeline, these functions return the pipeline's error itself.
#![allow(clippy::result_large_err)]

use prism_bindings::umbrella::{BuildError, BuiltLibrary, RustBuild};
use prism_bindings::{BindingItem, BindingModule};
use prism_codegen::ForeignFunction;
use prism_object::foreign::{ForeignType, LibraryInfo, LIBRARY_INIT_SYMBOL, RECORD_VERSION};
use prism_pipeline::WorkspaceError;
use prism_resolver::{DependencyGraph, RustModuleError, RustModuleSource, RustModules};
use prism_runtime::RuntimeType;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The environment variable naming the directory Rust modules are built in.
pub const RUST_BUILD_VARIABLE: &str = "PRISM_RUST_BUILD";

/// The libraries this process built or found up to date, by the crate directories they hold.
struct CargoModules {
    built: Mutex<Vec<(Vec<PathBuf>, BuiltLibrary)>>,
}

static MODULES: CargoModules = CargoModules {
    built: Mutex::new(Vec::new()),
};

/// Makes every graph of the process build its Rust modules with cargo.
pub fn install() {
    prism_resolver::install_rust_modules(&MODULES);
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
    let directory = build_directory().ok_or_else(|| RustModuleError {
        index: None,
        message: "no directory to build Rust modules in: set PRISM_RUST_BUILD".to_string(),
    })?;
    let build = RustBuild { directory };
    let library = build
        .library(directories, &mut |output| eprint!("{}", output))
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
        })?;
    // A check compares the modules' externals with these entries; a run fills their addresses
    // once the library is loaded (`load`).
    prism_codegen::register_foreign_functions(
        library
            .modules
            .iter()
            .flat_map(|module| &module.items)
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

impl RustModules for CargoModules {
    fn modules(&self, directories: &[PathBuf]) -> Result<Vec<RustModuleSource>, RustModuleError> {
        let library = library_of(directories)?;
        Ok(library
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
            .collect())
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

/// The libraries this process loaded, by path, kept loaded until it exits: a library is never
/// unloaded or replaced in place (D7).
static LOADED: Mutex<Vec<(PathBuf, &'static libloading::Library)>> = Mutex::new(Vec::new());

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
        match loaded.iter().find(|(known, _)| known == path) {
            Some((_, library)) => *library,
            None => {
                // SAFETY: loading runs the library's initializers, Rust code built from the
                // crates the program imports, which is what running the program means.
                let library = unsafe { libloading::Library::new(path) }
                    .map_err(|error| refuse(format!("it cannot be loaded: {}", error)))?;
                let library: &'static libloading::Library = Box::leak(Box::new(library));
                initialize(library).map_err(refuse)?;
                loaded.push((path.to_path_buf(), library));
                library
            }
        }
    };
    let mut functions = Vec::new();
    for module in modules {
        for item in &module.items {
            // SAFETY: the record is an exported `[u8; N]` static; its address is read as bytes
            // of the length the checked record has, and only compared.
            let exported = unsafe {
                library
                    .get::<*const u8>(item.record_symbol().as_bytes())
                    .ok()
                    .map(|symbol| std::slice::from_raw_parts(*symbol, item.record.len()))
            };
            if exported != Some(item.record.as_slice()) {
                return Err(refuse(format!(
                    "it does not export the record of '{}' the program was checked against: \
                     the library changed after the check",
                    item.prism_name
                )));
            }
            // SAFETY: only the address of the shim is read.
            let shim =
                unsafe { library.get::<*const u8>(item.symbol.as_bytes()) }.map_err(|error| {
                    refuse(format!(
                        "it has no shim for '{}': {}",
                        item.prism_name, error
                    ))
                })?;
            let address = *shim;
            functions.push(foreign_function(item, address));
        }
    }
    prism_codegen::register_foreign_functions(functions);
    Ok(())
}

/// Calls the library's initialization entry with the runtime table and checks what it was built
/// against.
fn initialize(library: &libloading::Library) -> Result<(), String> {
    // SAFETY: the entry has the `LibraryInit` signature, which the `prism` crate defines.
    let init = unsafe {
        library.get::<prism_object::foreign::LibraryInit>(LIBRARY_INIT_SYMBOL.as_bytes())
    }
    .map_err(|_| {
        "it has no initialization entry: its crates do not depend on the `prism` crate".to_string()
    })?;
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
}
