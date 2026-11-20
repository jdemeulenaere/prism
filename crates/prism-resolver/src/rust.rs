//! Rust modules in a graph (D1 and D11 of `rust-packages`): a crate directory an import names
//! is a node whose source the compiler generates from the crate's binding record. The resolver
//! does not build crates: the process installs what does ([`install_rust_modules`]), the `prism`
//! command its cargo build, and a graph asks it once for all its crates.

use std::path::PathBuf;
use std::sync::RwLock;

/// A Rust module as a graph holds it: the Prism source its binding record gives, and each item's
/// Prism name and hash, which an importing file's check key takes for the names it contains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustModuleSource {
    pub source: String,
    pub items: Vec<(String, [u8; 32])>,
}

/// Why a graph's Rust modules cannot be had: the crate at `index` of the request, or every crate
/// when `index` is `None` (cargo failed), with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustModuleError {
    pub index: Option<usize>,
    pub message: String,
}

/// What builds the crates of a graph and reads their records.
pub trait RustModules: Send + Sync {
    /// The module of each crate directory of `directories` (absolute and sorted), in order,
    /// from one library built for them all.
    fn modules(&self, directories: &[PathBuf]) -> Result<Vec<RustModuleSource>, RustModuleError>;
}

static INSTALLED: RwLock<Option<&'static dyn RustModules>> = RwLock::new(None);

/// Makes `provider` build the Rust modules of every graph the process builds from now on: a
/// store of one reference, with no allocation, so that a process pays nothing for it until a
/// graph meets a crate.
pub fn install_rust_modules(provider: &'static dyn RustModules) {
    *INSTALLED
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(provider);
}

/// The installed provider, if any. Read only by a graph that has a Rust module.
pub(crate) fn installed() -> Option<&'static dyn RustModules> {
    *INSTALLED
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
