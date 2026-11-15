//! Pure-path workspace root discovery algorithm and path normalization.
//!
//! Implements the "Pure Path Workspace Root Discovery" requirement of the `package-resolution`
//! spec, and upholds the zero-marker invariant.

use crate::error::ResolveError;
use prism_ast::PackageDecl;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Representation of a parsed path with normalized separators and resolved relative components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedPath {
    pub prefix: String,
    pub drive: String,
    pub has_root: bool,
    pub segments: Vec<String>,
    pub uses_backslash: bool,
}

impl NormalizedPath {
    /// Parses and normalizes a path across POSIX and Windows.
    pub fn parse(path: &Path) -> Self {
        let path_str = path.to_string_lossy();
        let uses_backslash = path_str.contains('\\');
        let standardized = path_str.replace('\\', "/");

        let mut prefix = String::new();
        let mut drive = String::new();
        let mut rest = standardized.as_str();

        // Check Windows verbatim prefix (e.g. "\\?\" or "\\?\UNC\")
        if rest.starts_with("//?/") {
            prefix = if uses_backslash {
                r"\\?\".to_string()
            } else {
                "//?/".to_string()
            };
            rest = &rest[4..];
        } else if rest.starts_with("//") {
            prefix = if uses_backslash {
                r"\\".to_string()
            } else {
                "//".to_string()
            };
            rest = &rest[2..];
        }

        // Check Windows drive prefix (e.g. "C:")
        if rest.len() >= 2 {
            let b0 = rest.as_bytes()[0];
            let b1 = rest.as_bytes()[1];
            if b0.is_ascii_alphabetic() && b1 == b':' {
                drive = rest[..2].to_string();
                rest = &rest[2..];
            }
        }

        let has_root = rest.starts_with('/');
        let raw_segments = rest.split('/').filter(|s| !s.is_empty() && *s != ".");
        let mut segments = Vec::new();

        for seg in raw_segments {
            if seg == ".." {
                if let Some(last) = segments.last() {
                    if last != ".." {
                        segments.pop();
                        continue;
                    }
                }
                if !has_root {
                    segments.push(seg.to_string());
                }
            } else {
                segments.push(seg.to_string());
            }
        }

        Self {
            prefix,
            drive,
            has_root,
            segments,
            uses_backslash,
        }
    }

    /// Converts back to a PathBuf preserving original drive prefix and root separators.
    pub fn to_path_buf(&self) -> PathBuf {
        let sep = if self.uses_backslash { "\\" } else { "/" };
        let mut s = String::new();
        if !self.prefix.is_empty() {
            s.push_str(&self.prefix);
        }
        if !self.drive.is_empty() {
            s.push_str(&self.drive);
        }
        if self.has_root && !s.ends_with('/') && !s.ends_with('\\') {
            s.push_str(sep);
        }
        s.push_str(&self.segments.join(sep));
        PathBuf::from(s)
    }
}

/// Normalizes a path by standardizing separators and resolving `.` and `..` components lexically.
pub fn normalize_path(path: &Path) -> PathBuf {
    NormalizedPath::parse(path).to_path_buf()
}

/// Makes `path` absolute by joining a relative path onto the current directory, then normalizes
/// it lexically (symlinks are not resolved, so a symlinked entry keeps the location it was
/// given at).
///
/// Root discovery compares a file's location with its package declaration, which is only
/// meaningful on an absolute path: `main.prism` run from inside `/workspace/app/ui` has no
/// directory segments of its own. Every entry path is made absolute here before discovery, and
/// everything the resolver derives from it (the root, import targets, graph keys) stays absolute
/// and so agrees on one spelling per file. If the current directory is unavailable, the path is
/// only normalized.
pub fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return normalize_path(path);
    }
    match std::env::current_dir() {
        Ok(current_dir) => normalize_path(&current_dir.join(path)),
        Err(_) => normalize_path(path),
    }
}

/// Verifies whether an entry with exact case-matching `segment` exists inside `parent` on disk.
///
/// On case-insensitive filesystems (such as macOS APFS and Windows NTFS), standard existence checks
/// ignore case. This function reads directory entries directly to enforce strict case sensitivity.
pub fn verify_disk_casing_exists(parent: &Path, segment: &str) -> bool {
    DirectoryListings::new().contains(parent, segment)
}

/// The names of the entries of every directory a resolution looked into, each directory read
/// once, so that resolving every import of a program costs time linear in its imports and its
/// directories' sizes rather than their product (a directory of `n` files importing each other
/// would otherwise be read `n` times). A directory that cannot be read has no entries.
#[derive(Debug, Default)]
pub struct DirectoryListings {
    listings: HashMap<PathBuf, Listing>,
    /// Files that exist only in a watch session's overlay (D16 of `hot-reload`), which
    /// resolution treats as present.
    virtual_files: HashSet<PathBuf>,
    /// The directories read so far, in the order they were read.
    read: Vec<PathBuf>,
}

/// What one directory holds: every entry's name, and its source files.
#[derive(Debug, Default)]
struct Listing {
    names: HashSet<OsString>,
    /// The names of the `.prism` files directly in the directory, sorted: no directory, and no
    /// hidden file (D5 of `packages-and-imports`).
    sources: Vec<String>,
}

impl Listing {
    fn read(directory: &Path) -> Self {
        let mut listing = Listing::default();
        let Ok(entries) = std::fs::read_dir(directory) else {
            return listing;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(text) = name.to_str() {
                let is_source = text.ends_with(".prism")
                    && !text.starts_with('.')
                    && !entry.file_type().is_ok_and(|kind| kind.is_dir());
                if is_source {
                    listing.sources.push(text.to_string());
                }
            }
            listing.names.insert(name);
        }
        listing.sources.sort_unstable();
        listing
    }
}

impl DirectoryListings {
    pub fn new() -> Self {
        Self::default()
    }

    /// Listings in which each of `files` exists besides what is on disk.
    pub fn with_virtual_files(files: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            listings: HashMap::new(),
            virtual_files: files.into_iter().collect(),
            read: Vec::new(),
        }
    }

    /// Whether `path` exists only in the overlay these listings were given.
    pub fn is_virtual_file(&self, path: &Path) -> bool {
        self.virtual_files.contains(path)
    }

    /// The directories read so far, each once, in the order they were first looked into.
    pub fn directories_read(&self) -> &[PathBuf] {
        &self.read
    }

    fn listing(&mut self, directory: &Path) -> &Listing {
        if !self.listings.contains_key(directory) {
            self.read.push(directory.to_path_buf());
            self.listings
                .insert(directory.to_path_buf(), Listing::read(directory));
        }
        &self.listings[directory]
    }

    /// Whether an entry named exactly `segment`, with its exact case, exists inside `parent`, as
    /// [`verify_disk_casing_exists`] checks it.
    pub fn contains(&mut self, parent: &Path, segment: &str) -> bool {
        if !self.virtual_files.is_empty() && self.virtual_files.contains(&parent.join(segment)) {
            return true;
        }
        self.listing(parent).names.contains(OsStr::new(segment))
    }

    /// The source file `path` under the name its directory lists it by. A file system that
    /// ignores case opens `app/Main.prism` for a file named `main.prism`; the package's index
    /// lists the file by its real name, so an entry kept under the spelling it was given would
    /// be a second file of its own package, compiled twice with two copies of its top-level
    /// values (D1 of `packages-and-imports`: a declaration is identified by its file). A path
    /// the directory lists as given, or lists under no spelling or several, is returned as it
    /// is.
    pub fn listed_spelling(&mut self, path: &Path) -> PathBuf {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(OsStr::to_str))
        else {
            return path.to_path_buf();
        };
        if self.contains(parent, name) {
            return path.to_path_buf();
        }
        let lowered = name.to_lowercase();
        let mut spellings = self
            .listing(parent)
            .sources
            .iter()
            .filter(|source| source.to_lowercase() == lowered);
        match (spellings.next(), spellings.next()) {
            (Some(listed), None) => parent.join(listed),
            _ => path.to_path_buf(),
        }
    }

    /// The `.prism` files directly in `directory`, by path, in name order: those on disk and
    /// those of the overlay. The files of a package are these (D1 of `packages-and-imports`).
    pub fn source_files(&mut self, directory: &Path) -> Vec<PathBuf> {
        let mut names: Vec<String> = self.listing(directory).sources.clone();
        if !self.virtual_files.is_empty() {
            let mut added = false;
            for file in &self.virtual_files {
                let name = file.file_name().and_then(OsStr::to_str);
                if let (Some(name), true) = (name, file.parent() == Some(directory)) {
                    if name.ends_with(".prism") && !names.iter().any(|known| known == name) {
                        names.push(name.to_string());
                        added = true;
                    }
                }
            }
            if added {
                names.sort_unstable();
            }
        }
        names.into_iter().map(|name| directory.join(name)).collect()
    }
}

/// Discovers the workspace root from a source file path and its parsed package declaration.
pub fn discover_root(
    source_path: &Path,
    package_decl: Option<&PackageDecl>,
) -> Result<PathBuf, ResolveError> {
    discover_root_with(source_path, package_decl, &mut DirectoryListings::new())
}

/// [`discover_root`], reading each directory's entries through `listings`.
pub fn discover_root_with(
    source_path: &Path,
    package_decl: Option<&PackageDecl>,
    listings: &mut DirectoryListings,
) -> Result<PathBuf, ResolveError> {
    let segments: Vec<String> = match package_decl {
        Some(pkg) => pkg.path.clone(),
        None => Vec::new(),
    };
    discover_root_from_segments_with(source_path, &segments, listings)
}

/// Discovers the workspace root from a source file path and package path segments.
///
/// Algorithm ("Pure Path Workspace Root Discovery" in the `package-resolution` spec):
/// 1. Path normalization and absolute directory extraction (`dir = parent(P)`).
/// 2. If package is empty (`n == 0`), workspace root is `dir`.
/// 3. If package is non-empty (`n > 0`):
///    - If `n > m` (more package segments than directory segments), emit `E1001: PackagePathMismatch`.
///    - Compare trailing `n` segments against declared package segments (case-sensitive).
///    - Strip trailing `n` segments from `dir` to obtain `candidate_root`.
/// 4. Strict case-sensitivity verification on disk:
///    - If `candidate_root` exists on disk, verify every trailing segment matches the actual disk entry case.
pub fn discover_root_from_segments(
    source_path: &Path,
    package_segments: &[impl AsRef<str>],
) -> Result<PathBuf, ResolveError> {
    discover_root_from_segments_with(source_path, package_segments, &mut DirectoryListings::new())
}

/// [`discover_root_from_segments`], reading each directory's entries through `listings`.
pub fn discover_root_from_segments_with(
    source_path: &Path,
    package_segments: &[impl AsRef<str>],
    listings: &mut DirectoryListings,
) -> Result<PathBuf, ResolveError> {
    let norm = NormalizedPath::parse(source_path);
    let normalized = norm.to_path_buf();

    // Extract directory segments (all segments excluding the filename)
    let dir_segments = if norm.segments.is_empty() {
        Vec::new()
    } else {
        norm.segments[..norm.segments.len() - 1].to_vec()
    };

    let dir_norm = NormalizedPath {
        prefix: norm.prefix.clone(),
        drive: norm.drive.clone(),
        has_root: norm.has_root,
        segments: dir_segments.clone(),
        uses_backslash: norm.uses_backslash,
    };
    let dir = dir_norm.to_path_buf();

    let n = package_segments.len();
    let m = dir_segments.len();
    let declared_pkg_str = package_segments
        .iter()
        .map(|s| s.as_ref())
        .collect::<Vec<_>>()
        .join(".");
    let expected_suffix = package_segments
        .iter()
        .map(|s| s.as_ref())
        .collect::<Vec<_>>()
        .join("/");

    if n > m {
        return Err(ResolveError::PackagePathMismatch {
            file: normalized,
            declared_package: declared_pkg_str,
            expected_suffix,
            actual_dir: dir,
        });
    }

    // Compare trailing n segments against package_segments
    let start_idx = m - n;
    for (i, pkg_seg) in package_segments.iter().enumerate() {
        if dir_segments[start_idx + i] != pkg_seg.as_ref() {
            return Err(ResolveError::PackagePathMismatch {
                file: normalized,
                declared_package: declared_pkg_str,
                expected_suffix,
                actual_dir: dir,
            });
        }
    }

    // Compute root by stripping n segments from dir_segments
    let root_segments = dir_segments[..start_idx].to_vec();
    let root_norm = NormalizedPath {
        prefix: norm.prefix,
        drive: norm.drive,
        has_root: norm.has_root,
        segments: root_segments,
        uses_backslash: norm.uses_backslash,
    };
    let candidate_root = root_norm.to_path_buf();

    // Strict Case-Sensitivity Enforcement on disk:
    // If candidate_root exists on disk, verify every segment matches on-disk casing exactly.
    // For relative paths where candidate_root is empty (""), use "." as check base (ADV-01).
    let check_base = if candidate_root.as_os_str().is_empty() {
        Path::new(".")
    } else {
        &candidate_root
    };

    if check_base.exists() {
        let mut curr = check_base.to_path_buf();
        for pkg_seg in package_segments {
            let seg_str = pkg_seg.as_ref();
            if !listings.contains(&curr, seg_str) {
                return Err(ResolveError::PackagePathMismatch {
                    file: normalized,
                    declared_package: declared_pkg_str,
                    expected_suffix,
                    actual_dir: dir,
                });
            }
            curr = curr.join(seg_str);
        }
    }

    Ok(candidate_root)
}
