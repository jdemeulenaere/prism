//! Sibling and root-anchored import resolution.
//!
//! Implements the "Import Resolution and Workspace Anchoring" requirement of the
//! `package-resolution` spec, and upholds the zero-marker invariant.

use crate::error::ResolveError;
use crate::root::{normalize_path, DirectoryListings};
use prism_ast::ImportDecl;
use std::path::{Path, PathBuf};

/// Resolves an import statement to a concrete `.prism` file target on disk.
///
/// Rules:
/// - Root-anchored import (`is_root == true`): Target is `<workspace_root>/<path>.prism`.
/// - Sibling import (`is_root == false`): Target is `<parent(source_file)>/<name>.prism`.
/// - Rejects parent navigation (`..` or `.`) with `E1006: InvalidImportPath`.
/// - Rejects targets outside the workspace with `E1005: WorkspaceBoundaryViolation`.
/// - Verifies case-exact existence with `E1002: FileNotFound`.
pub fn resolve_import(
    source_file: &Path,
    import: &ImportDecl,
    workspace_root: &Path,
) -> Result<PathBuf, ResolveError> {
    resolve_import_with(
        source_file,
        import,
        workspace_root,
        &mut DirectoryListings::new(),
    )
}

/// [`resolve_import`], reading each directory's entries through `listings`, so that resolving
/// every import of a program reads each directory once.
pub fn resolve_import_with(
    source_file: &Path,
    import: &ImportDecl,
    workspace_root: &Path,
    listings: &mut DirectoryListings,
) -> Result<PathBuf, ResolveError> {
    let import_str = import.path_string();

    // 1. Validation of import path components
    if import.path.is_empty() {
        return Err(ResolveError::InvalidImportPath {
            import_path: import_str,
            site: None,
            reason: "import path cannot be empty".to_string(),
        });
    }

    for component in &import.path {
        if component.is_empty()
            || component == ".."
            || component == "."
            || component.contains('/')
            || component.contains('\\')
        {
            return Err(ResolveError::InvalidImportPath {
                import_path: import_str,
                site: None,
                reason: if component.is_empty() {
                    "empty import path components are forbidden".to_string()
                } else {
                    "relative parent traversal is forbidden".to_string()
                },
            });
        }
    }

    // Sibling import validation: exactly one identifier
    if !import.is_root && import.path.len() != 1 {
        return Err(ResolveError::InvalidImportPath {
            import_path: import_str,
            site: None,
            reason: "sibling imports must specify a single identifier".to_string(),
        });
    }

    // 2. Base directory and candidate path construction
    let (base_dir, relative_dirs, file_name) = if import.is_root {
        let (dirs, last) = import.path.split_at(import.path.len() - 1);
        (
            workspace_root.to_path_buf(),
            dirs,
            format!("{}.prism", last[0]),
        )
    } else {
        let parent = source_file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        (parent, &[][..], format!("{}.prism", import.path[0]))
    };

    let mut candidate = base_dir.clone();
    for dir in relative_dirs {
        candidate.push(dir);
    }
    candidate.push(&file_name);
    let normalized_candidate = normalize_path(&candidate);

    // Disallow self-imports (ADV-04)
    if normalized_candidate == normalize_path(source_file) {
        return Err(ResolveError::InvalidImportPath {
            import_path: import_str,
            site: None,
            reason: "a file cannot import itself".to_string(),
        });
    }

    // 3. Workspace Jail Enforcement:
    // If the candidate file exists or base_dir exists, verify against workspace_root
    let effective_root = if workspace_root.as_os_str().is_empty() {
        std::path::Path::new(".")
    } else {
        workspace_root
    };

    // One status of the candidate serves the boundary check and the existence check.
    let candidate_metadata = std::fs::metadata(&normalized_candidate).ok();
    if candidate_metadata.is_some() {
        if let (Ok(canon_target), Some(canon_root)) = (
            normalized_candidate.canonicalize(),
            listings.canonical_root(effective_root),
        ) {
            if !canon_target.starts_with(&canon_root) {
                return Err(ResolveError::WorkspaceBoundaryViolation {
                    import_path: import_str,
                    site: None,
                    target_path: canon_target,
                    workspace_root: effective_root.to_path_buf(),
                });
            }
        }
    }

    // A file that exists only in a watch session's overlay resolves as if it were on disk.
    if listings.is_virtual_file(&normalized_candidate) {
        return Ok(normalized_candidate);
    }

    // 4. Candidate existence, regular file check and strict case-sensitivity enforcement.
    // An exact-case `.prism` file wins over a crate directory of the same path; on
    // case-insensitive filesystems (such as APFS), a case-mismatched file (e.g. `Core.prism`
    // beside `core/Cargo.toml`) must not shadow the exact-case crate directory.
    if candidate_metadata
        .as_ref()
        .is_some_and(|metadata| metadata.is_file())
    {
        let mut curr = base_dir.clone();
        let mut exact_case = true;
        for dir in relative_dirs {
            if !listings.contains(&curr, dir) {
                exact_case = false;
                break;
            }
            curr = curr.join(dir);
        }
        if exact_case && listings.contains(&curr, &file_name) {
            return Ok(normalized_candidate);
        }
    }

    // 5. With no exact-case `.prism` file of that path, a directory of that path holding a
    // `Cargo.toml` is a Rust module (D1 of `rust-packages`): one more status, only when no
    // exact-case file matched.
    let directory = normalized_candidate.with_extension("");
    if directory.join("Cargo.toml").is_file() {
        return crate_directory(
            import_str,
            directory,
            &base_dir,
            relative_dirs,
            effective_root,
            listings,
        );
    }

    Err(ResolveError::FileNotFound {
        import_path: import_str,
        site: None,
        target_path: normalized_candidate,
    })
}

/// The crate directory `directory` an import names, checked as a file target is: inside the
/// workspace, and listed with the exact case of each of its segments.
fn crate_directory(
    import_path: String,
    directory: PathBuf,
    base_dir: &Path,
    relative_dirs: &[String],
    workspace_root: &Path,
    listings: &mut DirectoryListings,
) -> Result<PathBuf, ResolveError> {
    if let (Ok(canonical), Some(root)) = (
        directory.canonicalize(),
        listings.canonical_root(workspace_root),
    ) {
        if !canonical.starts_with(&root) {
            return Err(ResolveError::WorkspaceBoundaryViolation {
                import_path,
                site: None,
                target_path: canonical,
                workspace_root: workspace_root.to_path_buf(),
            });
        }
    }
    let name = directory
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string();
    let mut current = base_dir.to_path_buf();
    for segment in relative_dirs.iter().chain(std::iter::once(&name)) {
        if !listings.contains(&current, segment) {
            return Err(ResolveError::FileNotFound {
                import_path,
                site: None,
                target_path: directory.with_extension("prism"),
            });
        }
        current = current.join(segment);
    }
    Ok(directory)
}

/// Whether `target`, a resolved import, is a Rust module's crate directory rather than a
/// `.prism` file or a library module's key.
pub fn is_crate_directory(target: &Path) -> bool {
    target
        .extension()
        .is_none_or(|extension| extension != "prism")
}

/// Computes the unverified target candidate path for an import declaration.
pub fn candidate_target_path(
    source_file: &Path,
    import: &ImportDecl,
    workspace_root: &Path,
) -> Result<PathBuf, ResolveError> {
    let import_str = import.path_string();

    if import.path.is_empty() {
        return Err(ResolveError::InvalidImportPath {
            import_path: import_str,
            site: None,
            reason: "import path cannot be empty".to_string(),
        });
    }

    for component in &import.path {
        if component.is_empty()
            || component == ".."
            || component == "."
            || component.contains('/')
            || component.contains('\\')
        {
            return Err(ResolveError::InvalidImportPath {
                import_path: import_str,
                site: None,
                reason: if component.is_empty() {
                    "empty import path components are forbidden".to_string()
                } else {
                    "relative parent traversal is forbidden".to_string()
                },
            });
        }
    }

    if !import.is_root && import.path.len() != 1 {
        return Err(ResolveError::InvalidImportPath {
            import_path: import_str,
            site: None,
            reason: "sibling imports must specify a single identifier".to_string(),
        });
    }

    let (base_dir, relative_dirs, file_name) = if import.is_root {
        let (dirs, last) = import.path.split_at(import.path.len() - 1);
        (
            workspace_root.to_path_buf(),
            dirs,
            format!("{}.prism", last[0]),
        )
    } else {
        let parent = source_file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        (parent, &[][..], format!("{}.prism", import.path[0]))
    };

    let mut candidate = base_dir;
    for dir in relative_dirs {
        candidate.push(dir);
    }
    candidate.push(&file_name);
    Ok(normalize_path(&candidate))
}

/// What [`resolve_library_import`] found for an import.
pub enum LibraryImport {
    /// The import names the library module with this key (`prism/system.prism`).
    Module(PathBuf),
    /// The import names the library, which has no such module (`E1002`).
    Missing(ResolveError),
    /// The import does not name the library.
    NotLibrary,
}

/// Resolves a root-anchored import of two or more segments whose first segment is `prism` to
/// the module of the bundled library with that path, whatever the workspace root holds (D2 of
/// `standard-library`). `import /prism` alone stays a workspace import, so a root file named
/// `prism.prism` keeps working.
pub fn resolve_library_import(
    import: &ImportDecl,
    library: &prism_library::Library,
) -> LibraryImport {
    if !import.is_root || import.path.len() < 2 || import.path[0] != prism_library::ROOT_PACKAGE {
        return LibraryImport::NotLibrary;
    }
    let module = import.path.join("/");
    if library.module(&module).is_some() {
        return LibraryImport::Module(crate::graph::library_key(&module));
    }
    // A directory of the library is no file (`import /prism/compose/material3`): an import
    // names one file, so the error lists the directory's files to choose from.
    let directory = format!("{}/", module);
    let mut files: Vec<String> = library
        .modules()
        .iter()
        .filter_map(|file| file.path.strip_prefix(&directory))
        .filter(|rest| !rest.contains('/'))
        .map(|rest| format!("/{}{}", directory, rest))
        .collect();
    files.sort();
    let reason = match files.is_empty() {
        true => format!("the bundled library has no module '{}'", module),
        false => format!(
            "'{}' is a directory of the bundled library, and an import names one file",
            module
        ),
    };
    LibraryImport::Missing(ResolveError::LibraryImportNotFound {
        import_path: import.path_string(),
        site: None,
        reason,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_ast::Span;

    #[test]
    fn case_mismatched_prism_file_does_not_shadow_exact_case_crate_directory() {
        let root =
            std::env::temp_dir().join(format!("prism-resolver-case-crate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ui")).unwrap();
        std::fs::create_dir_all(root.join("core")).unwrap();
        std::fs::write(root.join("Core.prism"), "package root\n").unwrap();
        std::fs::write(root.join("core/Cargo.toml"), "[package]\nname = \"core\"\n").unwrap();
        let source = root.join("ui/main.prism");
        std::fs::write(&source, "package ui\nimport /core\n").unwrap();

        let import = ImportDecl {
            is_root: true,
            path: vec!["core".to_string()],
            span: Span::new(0, 0, 1, 1),
            group: None,
        };
        let resolved = resolve_import(&source, &import, &root).unwrap();
        assert_eq!(resolved, root.join("core"));
        assert!(is_crate_directory(&resolved));

        let _ = std::fs::remove_dir_all(&root);
    }
}
