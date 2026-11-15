//! Error catalog and diagnostics for package resolution.
//!
//! Codes follow the catalog in the `diagnostics` spec (`openspec/specs/diagnostics/spec.md`).

use prism_parser::ParseError;
use std::fmt;
use std::path::PathBuf;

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
    },
    /// E1006: An import path syntax is invalid (e.g. contains `..` or relative parent traversal).
    InvalidImportPath { import_path: String, reason: String },
    /// E1002: An import of the bundled library names no module of it, or a library file
    /// imports something other than a library module (D2 of `standard-library`). `reason`
    /// says which.
    LibraryImportNotFound { import_path: String, reason: String },
    /// E1008: A workspace file declares a package under one of the reserved roots (`kotlin`,
    /// `kotlinx`, `androidx`, `prism`), which name the bundled library (D2 of
    /// `standard-library`, D13 of `packages-and-imports`).
    ReservedPackage { file: PathBuf, package: String },
    /// E1009: Two files of a package declare one name that is not private (D17 of
    /// `packages-and-imports`): a function, value or type, or an extension of one receiver
    /// type name (`extension_of`) and context.
    ConflictingPackageDeclarations {
        name: String,
        /// The package, with dots; empty for the root package.
        package: String,
        extension_of: Option<String>,
        first: PathBuf,
        second: PathBuf,
    },
    /// E1010: A package import or a star import names nothing (D2 of `packages-and-imports`):
    /// no such package, no such name in it, or a name private to its file. `reason` says
    /// which.
    UnresolvedImport {
        file: PathBuf,
        /// The line and column of the import in `file`.
        line: u32,
        column: u32,
        import_path: String,
        reason: String,
        /// The directory of the workspace that is, or would be, the import's package: a file
        /// created or changed there may resolve the import, so a watch session awaits it
        /// (D10). `None` for a package of the bundled library, which never changes.
        package_directory: Option<PathBuf>,
    },
    /// E1000: IO error during resolution.
    Io { path: PathBuf, message: String },
    /// E2xxx: Lexer or parser error in a file; the code comes from `error`. `source` is the
    /// text that was parsed, which diagnostics show: a library module's embedded source or a
    /// watch session's overlay is not what the disk holds.
    Parse {
        path: PathBuf,
        source: String,
        error: ParseError,
    },
}

impl ResolveError {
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
            ResolveError::ConflictingPackageDeclarations { .. } => "E1009",
            ResolveError::UnresolvedImport { .. } => "E1010",
            ResolveError::Io { .. } => "E1000",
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
            ResolveError::ConflictingPackageDeclarations { .. } => Some(
                "Rename one of the two, or make one private: the files of a package share its names.",
            ),
            ResolveError::ReservedPackage { .. } => {
                Some("Rename the package: the root packages 'kotlin', 'kotlinx', 'androidx' and 'prism' name the bundled library.")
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
            ResolveError::ConflictingPackageDeclarations {
                name,
                package,
                extension_of,
                first,
                second,
            } => {
                write!(
                    f,
                    "{}: '{}' and '{}', files of {}, both declare {}",
                    self.code(),
                    first.display(),
                    second.display(),
                    package_name(package),
                    declared_name(name, extension_of.as_deref())
                )
            }
            ResolveError::UnresolvedImport {
                file,
                import_path,
                reason,
                ..
            } => {
                write!(
                    f,
                    "{}: Cannot resolve import '{}' in '{}': {}",
                    self.code(),
                    import_path,
                    file.display(),
                    reason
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

/// How a message names the package `package`, written with dots.
pub fn package_name(package: &str) -> String {
    if package.is_empty() {
        "the root package".to_string()
    } else {
        format!("the package '{}'", package)
    }
}

/// How a message names a declaration two files share: `'helper'`, or an extension by its
/// receiver.
pub fn declared_name(name: &str, extension_of: Option<&str>) -> String {
    match extension_of {
        Some(receiver) => format!("the extension '{}' of '{}'", name, receiver),
        None => format!("'{}'", name),
    }
}
