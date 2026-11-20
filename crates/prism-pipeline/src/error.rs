//! The errors of every stage of the pipeline, and how each is rendered.

use crate::diagnostics;
use prism_abi::AbiError;
use prism_parser::ParseError;
use prism_resolver::ResolveError;
use std::path::PathBuf;

/// Errors encountered while driving workspace analysis.
#[derive(Debug)]
pub enum WorkspaceError {
    Resolve(ResolveError),
    Parse {
        path: PathBuf,
        source: String,
        error: ParseError,
    },
    Abi {
        path: PathBuf,
        source: String,
        error: AbiError,
    },
    Type {
        path: PathBuf,
        source: String,
        errors: Vec<prism_typechecker::TypeError>,
    },
    /// The borrow checker's errors in one file, which typechecks.
    Borrow {
        path: PathBuf,
        source: String,
        errors: Vec<prism_borrowck::BorrowError>,
    },
    /// The code generator's errors (`E6xxx`) in one file, which passed Phase 2.
    Codegen {
        path: PathBuf,
        source: String,
        errors: Vec<prism_codegen::CodegenError>,
    },
    /// A failure inside the backend, which a checked program never causes.
    Backend(prism_codegen::BackendError),
    /// Errors of several files, rendered in order: the instances of a program may be rejected
    /// in the sources of several generics (D10 of `monomorphization`).
    Several(Vec<WorkspaceError>),
    Io {
        path: PathBuf,
        message: String,
    },
    InvalidTarget(String),
    /// E6006: the library of the program's Rust modules cannot be loaded or does not match the
    /// records the program was checked against (D16 of `rust-packages`).
    ForeignLibrary {
        library: PathBuf,
        reason: String,
    },
}

impl WorkspaceError {
    /// Renders this error as a formatted compiler diagnostic.
    pub fn render(&self) -> String {
        match self {
            WorkspaceError::Resolve(err) => diagnostics::format_resolve_error(err),
            WorkspaceError::Parse {
                path,
                source,
                error,
            } => diagnostics::format_parse_error(path, Some(source), error),
            WorkspaceError::Abi {
                path,
                source,
                error,
            } => diagnostics::format_abi_error(path, Some(source), error),
            WorkspaceError::Type {
                path,
                source,
                errors,
            } => diagnostics::format_type_errors(path, Some(source), errors),
            WorkspaceError::Borrow {
                path,
                source,
                errors,
            } => diagnostics::format_borrow_errors(path, Some(source), errors),
            WorkspaceError::Codegen {
                path,
                source,
                errors,
            } => diagnostics::format_codegen_errors(path, Some(source), errors),
            WorkspaceError::Backend(error) => {
                format!("error: internal compiler error in the backend: {}\n", error)
            }
            WorkspaceError::Several(errors) => errors
                .iter()
                .map(WorkspaceError::render)
                .collect::<String>(),
            WorkspaceError::Io { path, message } => {
                format!(
                    "error[E1000]: IO error at '{}': {}\n",
                    diagnostics::display_path(path),
                    message
                )
            }
            WorkspaceError::InvalidTarget(msg) => format!("error: {}\n", msg),
            WorkspaceError::ForeignLibrary { library, reason } => format!(
                "error[E6006]: the library of the program's Rust modules is refused\n   = note: {}: {}\n",
                diagnostics::display_path(library),
                reason
            ),
        }
    }
}

impl From<ResolveError> for WorkspaceError {
    fn from(err: ResolveError) -> Self {
        WorkspaceError::Resolve(err)
    }
}
