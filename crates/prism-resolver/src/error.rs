//! Error catalog and diagnostics for package resolution.
//!
//! Codes follow the catalog in the `diagnostics` spec (`openspec/specs/diagnostics/spec.md`).

use prism_ast::Span;
use prism_parser::ParseError;
use std::fmt;
use std::path::{Path, PathBuf};

/// Structured diagnostics for package and import resolution.
#[derive(Debug)]
pub enum ResolveError {
    /// E1001: Declared package path does not match the filesystem directory suffix.
    PackagePathMismatch {
        file: PathBuf,
        declared_package: String,
        expected_suffix: String,
        actual_dir: PathBuf,
    },
    /// E1002: Imported file cannot be found or does not match exact disk casing.
    FileNotFound {
        import_path: String,
        target_path: PathBuf,
        /// Where the import is written, once the resolver walking the file's imports knows it.
        site: Option<Box<ImportSite>>,
    },
    /// E1003: Multiple files in the same directory declare different packages.
    PackageHeterogeneity {
        file: PathBuf,
        package_dir: PathBuf,
        declared_package: String,
        expected_package: String,
    },
    /// E1004: A dependency resolves to a different workspace root than the entry file.
    InconsistentWorkspaceRoot {
        file: PathBuf,
        file_root: PathBuf,
        workspace_root: PathBuf,
    },
    /// E1005: An import resolves to a path escaping the workspace boundary.
    WorkspaceBoundaryViolation {
        import_path: String,
        target_path: PathBuf,
        workspace_root: PathBuf,
        site: Option<Box<ImportSite>>,
    },
    /// E1006: An import path syntax is invalid (e.g. contains `..` or relative parent traversal).
    InvalidImportPath {
        import_path: String,
        reason: String,
        site: Option<Box<ImportSite>>,
    },
    /// E1002: An import of the bundled library names no module of it, or a library file
    /// imports something other than a library module (D2 of `standard-library`). `reason`
    /// says which.
    LibraryImportNotFound {
        import_path: String,
        reason: String,
        /// When the import names a directory of the library: the root-anchored paths of the
        /// files directly in it (`/prism/compose/material3/button`), sorted, which are the
        /// imports to choose from. Empty otherwise.
        files: Vec<String>,
        site: Option<Box<ImportSite>>,
    },
    /// E1008: A workspace file declares the package `prism`, or one below it, which names the
    /// bundled library (D2 of `standard-library`).
    ReservedPackage { file: PathBuf, package: String },
    /// E1000: IO error during resolution.
    Io { path: PathBuf, message: String },
    /// E1011: The Rust module of the directory `directory` cannot be used: its crate does not
    /// build, or its library holds no readable records (D1 and D4 of `rust-packages`).
    /// `message` says why; for a failed build it is cargo's output, as cargo wrote it.
    RustModule {
        import_path: String,
        directory: PathBuf,
        message: String,
        site: Option<Box<ImportSite>>,
    },
    /// E2xxx: Lexer or parser error in a file; the code comes from `error`. `source` is the
    /// text that was parsed, which diagnostics show: a library module's embedded source or a
    /// watch session's overlay is not what the disk holds.
    Parse {
        path: PathBuf,
        source: String,
        error: ParseError,
    },
}

/// Where an import is written: the importing file, the import's span (its name, in a group)
/// and the file's text, which the diagnostic quotes. A grouped name's path is not written whole
/// in the file, so an import error shows its place (D5 of `grouped-imports`).
#[derive(Debug, Clone)]
pub struct ImportSite {
    pub file: PathBuf,
    pub span: Span,
    pub source: String,
}

impl ResolveError {
    /// This error located at the import `span` of `file`, whose text is `source`, when it is an
    /// error of one import that has no place yet; any other error unchanged. Called only on an
    /// error, by the code that walks a file's imports.
    pub fn at_import(mut self, file: &Path, span: Span, source: &str) -> Self {
        if let ResolveError::FileNotFound { site, .. }
        | ResolveError::WorkspaceBoundaryViolation { site, .. }
        | ResolveError::InvalidImportPath { site, .. }
        | ResolveError::LibraryImportNotFound { site, .. }
        | ResolveError::RustModule { site, .. } = &mut self
        {
            if site.is_none() {
                *site = Some(Box::new(ImportSite {
                    file: file.to_path_buf(),
                    span,
                    source: source.to_string(),
                }));
            }
        }
        self
    }

    /// Where the import this error is about is written, when known.
    pub fn import_site(&self) -> Option<&ImportSite> {
        match self {
            ResolveError::FileNotFound { site, .. }
            | ResolveError::WorkspaceBoundaryViolation { site, .. }
            | ResolveError::InvalidImportPath { site, .. }
            | ResolveError::LibraryImportNotFound { site, .. }
            | ResolveError::RustModule { site, .. } => site.as_deref(),
            _ => None,
        }
    }

    /// Returns the standardized error code (e.g. `E1001`).
    pub fn code(&self) -> &'static str {
        match self {
            ResolveError::PackagePathMismatch { .. } => "E1001",
            ResolveError::FileNotFound { .. } => "E1002",
            ResolveError::PackageHeterogeneity { .. } => "E1003",
            ResolveError::InconsistentWorkspaceRoot { .. } => "E1004",
            ResolveError::WorkspaceBoundaryViolation { .. } => "E1005",
            ResolveError::InvalidImportPath { .. } => "E1006",
            ResolveError::LibraryImportNotFound { .. } => "E1002",
            ResolveError::ReservedPackage { .. } => "E1008",
            ResolveError::Io { .. } => "E1000",
            ResolveError::RustModule { .. } => "E1011",
            ResolveError::Parse { error, .. } => error.code,
        }
    }

    /// Returns a resolution suggestion for this error.
    pub fn suggestion(&self) -> Option<&'static str> {
        match self {
            ResolveError::PackagePathMismatch { .. } => {
                Some("Rename directory to match package or update package statement.")
            }
            ResolveError::FileNotFound { .. } => {
                Some("Check spelling or verify target file exists at root.")
            }
            ResolveError::PackageHeterogeneity { .. } => {
                Some("Ensure all files in a folder share the same package.")
            }
            ResolveError::InconsistentWorkspaceRoot { .. } => {
                Some("Ensure all project dependencies reside within the same workspace root.")
            }
            ResolveError::WorkspaceBoundaryViolation { .. } => {
                Some("Remove symlink or relative path escaping the workspace.")
            }
            ResolveError::InvalidImportPath { .. } => {
                Some("Use sibling import 'name' or root-anchored import '/path'.")
            }
            ResolveError::ReservedPackage { .. } => {
                Some("Rename the package: the root package 'prism' names the bundled library.")
            }
            _ => None,
        }
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResolveError::PackagePathMismatch {
                file,
                declared_package,
                expected_suffix,
                actual_dir,
            } => {
                write!(
                    f,
                    "{}: Package path '{}' does not match directory '{}' (expected directory suffix: '{}') in '{}'",
                    self.code(),
                    declared_package,
                    actual_dir.display(),
                    expected_suffix,
                    file.display()
                )
            }
            ResolveError::FileNotFound {
                import_path,
                target_path,
                ..
            } => {
                write!(
                    f,
                    "{}: Cannot resolve import '{}': file '{}' not found",
                    self.code(),
                    import_path,
                    target_path.display()
                )
            }
            ResolveError::PackageHeterogeneity {
                file,
                package_dir,
                declared_package,
                expected_package,
            } => {
                write!(
                    f,
                    "{}: File '{}' in package directory '{}' declares conflicting package '{}' (expected '{}')",
                    self.code(),
                    file.display(),
                    package_dir.display(),
                    declared_package,
                    expected_package
                )
            }
            ResolveError::InconsistentWorkspaceRoot {
                file,
                file_root,
                workspace_root,
            } => {
                write!(
                    f,
                    "{}: File '{}' resolves to root '{}', conflicting with workspace root '{}'",
                    self.code(),
                    file.display(),
                    file_root.display(),
                    workspace_root.display()
                )
            }
            ResolveError::WorkspaceBoundaryViolation {
                import_path,
                target_path,
                workspace_root,
                ..
            } => {
                write!(
                    f,
                    "{}: Import '{}' resolves to path outside workspace root '{}': '{}'",
                    self.code(),
                    import_path,
                    workspace_root.display(),
                    target_path.display()
                )
            }
            ResolveError::InvalidImportPath {
                import_path,
                reason,
                ..
            } => {
                write!(
                    f,
                    "{}: Invalid import path '{}': {}",
                    self.code(),
                    import_path,
                    reason
                )
            }
            ResolveError::LibraryImportNotFound {
                import_path,
                reason,
                ..
            } => {
                write!(
                    f,
                    "{}: Cannot resolve import '{}': {}",
                    self.code(),
                    import_path,
                    reason
                )
            }
            ResolveError::ReservedPackage { file, package } => {
                write!(
                    f,
                    "{}: File '{}' declares the package '{}', which the bundled library reserves",
                    self.code(),
                    file.display(),
                    package
                )
            }
            ResolveError::RustModule {
                import_path,
                message,
                ..
            } => {
                write!(
                    f,
                    "{}: Cannot use the Rust module '{}': {}",
                    self.code(),
                    import_path,
                    message
                )
            }
            ResolveError::Io { path, message } => {
                write!(
                    f,
                    "{}: IO error at '{}': {}",
                    self.code(),
                    path.display(),
                    message
                )
            }
            ResolveError::Parse { path, error, .. } => {
                write!(
                    f,
                    "{}: Parse error in '{}' at {}:{}: {}",
                    self.code(),
                    path.display(),
                    error.span.line,
                    error.span.column,
                    error.message
                )
            }
        }
    }
}

impl std::error::Error for ResolveError {}
