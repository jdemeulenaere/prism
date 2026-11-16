//! `prism-pipeline`: the per-file pipeline of the compiler, from a dependency graph to a file's
//! summary, records and code (D12 of `precompiled-library`).
//!
//! It holds what both `prism` and the build script of `prism-library-image` run: Phase 1 of a
//! program ([`extract_abis`]), Phase 2 of a file ([`elaborate_file`],
//! [`elaborate_and_summarize`]), the library's own check ([`check_library`]), the errors of
//! every stage ([`WorkspaceError`]) and how they are shown ([`diagnostics`]). `prism-cli` keeps
//! the command line, the build cache, runs and watch sessions, and re-exports what moved here
//! under its old paths.

#![allow(clippy::result_large_err)]

pub mod definitions;
pub mod diagnostics;
mod error;
pub mod image;
mod library_index;
mod phases;
mod unwritten_members;

pub use definitions::{program_types, ProgramDefinitions};
pub use error::WorkspaceError;
pub use phases::{
    check_library, elaborate_and_summarize, elaborate_file, extract_abis, extract_abis_with,
    initializer_hashes, module_path, source_of, typecheck_file, ElaboratedFile, ProgramAbis,
};
