//! The dependency graph of a program, Tarjan's SCC cycle grouping, and topological ordering.
//!
//! Implements the "Import-Directed Compilation Isolation" and "Dependency Graph and SCC Cycle
//! Decomposition" requirements of the `package-resolution` spec, and upholds the single-file
//! compilation unit and zero-marker invariants.
//!
//! A file is reached, and so parsed, checked and compiled, when a reached file mentions a name
//! it declares and that file's scope gives it, or names it in a root-anchored or sibling import
//! (D6 of `packages-and-imports`). Every other file of a referenced package is outlined for its
//! package's index and nothing more.

use crate::error::ResolveError;
use crate::import::{resolve_import_with, resolve_library_import, LibraryImport};
use crate::index::{IndexedFile, PackageIndex};
use crate::root::{absolute_path, discover_root_with, DirectoryListings};
use crate::scope::{FileScope, ResolvedName};
use prism_ast::{ImportDecl, ImportKind, SourceFile};
use prism_library::{is_reserved_root, Library, DEFAULT_PACKAGES};
use prism_parser::Outline;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Where a source file comes from (D2 of `standard-library`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceOrigin {
    /// A file of the workspace, read from disk (or a watch session's overlay).
    Workspace,
    /// A module of the bundled library, embedded in the executable and never read from disk.
    Library,
}

/// The key of the library file `module` (`kotlin/io/Console`) in a graph: the virtual relative
/// path `kotlin/io/Console.prism`, which no workspace file's absolute path can equal and which
/// is how diagnostics, `--explain-cache` and runtime errors show it.
pub fn library_key(module: &str) -> PathBuf {
    PathBuf::from(format!("{}.prism", module))
}

/// A compiled compilation unit in the dependency graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceNode {
    /// Canonical path to this source file; for a library module its virtual key
    /// ([`library_key`]).
    pub path: PathBuf,
    /// Whether the file is the workspace's or the bundled library's.
    pub origin: SourceOrigin,
    /// Discovered workspace root for this compilation graph.
    pub workspace_root: PathBuf,
    /// Declared package segments (e.g. `["foo", "bar"]` or empty for root files).
    pub package: Vec<String>,
    /// The source text that was parsed, so that later stages (the build cache's content key)
    /// see exactly what was checked even if the file changes on disk meanwhile.
    pub source: String,
    /// Parsed AST of the source file, shared with the store or the process's parsed library
    /// that keeps it: a graph is built without copying a syntax tree.
    pub source_file: Arc<SourceFile>,
    /// The names the file's declarations mention, sorted (D6 of `packages-and-imports`).
    pub mentions: Arc<[String]>,
    /// The files of the node's root-anchored and sibling imports, in import order, each once.
    /// They bring every name of their file at the level of star imports, and are part of the
    /// program whether or not one of their names is mentioned (D6 of `packages-and-imports`).
    pub path_imports: Vec<PathBuf>,
    /// What each name the file mentions resolves to through its package imports, its package,
    /// its star imports and the default imports, in name order: the names with a candidate
    /// only. With `path_imports`, everything the file's Phase 2 reads of other files, and so
    /// what its check key covers (D8).
    pub resolved: Vec<ResolvedName>,
    /// Every file the node depends on, each once: `path_imports`, then the files of the
    /// candidates of `resolved` in name order. Every file whose ABI its Phase 2 reads.
    pub dependencies: Vec<PathBuf>,
}

impl SourceNode {
    /// Whether the node is a module of the bundled library.
    pub fn is_library(&self) -> bool {
        self.origin == SourceOrigin::Library
    }

    /// The candidates of the name `name`, in level and then path order; empty when the file
    /// does not mention it or nothing in its scope declares it. A binary search.
    pub fn candidates(&self, name: &str) -> &[crate::scope::Candidate] {
        match self
            .resolved
            .binary_search_by(|resolved| resolved.name.as_str().cmp(name))
        {
            Ok(found) => &self.resolved[found].candidates,
            Err(_) => &[],
        }
    }
}

/// A Strongly Connected Component (SCC) cluster in the dependency graph.
///
/// Files in the same cluster are mutually recursive and must have their Phase 1 ABIs
/// extracted together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SccCluster {
    /// Source file paths in this SCC cluster.
    pub files: Vec<PathBuf>,
}

/// The dependency graph of the files a program reaches, and their SCC compilation order.
#[derive(Debug, Clone)]
pub struct DependencyGraph {
    /// Authoritative workspace root shared across all files in this graph.
    pub workspace_root: PathBuf,
    /// All reachable source nodes indexed by their path.
    pub nodes: HashMap<PathBuf, SourceNode>,
    /// Strongly connected components ordered dependency-first (topological compilation schedule).
    pub sccs: Vec<SccCluster>,
    /// The library the graph's `/prism/...` imports resolved in: the bundled one, or for tests
    /// the bundled one with injected modules. Diagnostics consult it for the modules declaring
    /// an unresolved name (D8 of `explicit-library`).
    pub library: Library,
    /// The index of every package the program references, by its name with dots: the packages
    /// of its reached files and of their imports. The files of these packages that are not
    /// nodes were outlined only.
    pub packages: HashMap<String, Arc<PackageIndex>>,
}

impl DependencyGraph {
    /// Constructs the dependency graph of the program of a single entry file.
    pub fn from_entry(entry_file: &Path) -> Result<Self, ResolveError> {
        Self::from_entries(&[entry_file])
    }

    /// Constructs the dependency graph of the program of one or more entry files.
    ///
    /// Relative entry paths are made absolute against the current directory first, so the root
    /// is discovered from the file's real location; every path in the graph is absolute.
    pub fn from_entries(entry_files: &[impl AsRef<Path>]) -> Result<Self, ResolveError> {
        Self::from_entries_with_library(entry_files, Library::bundled())
    }

    /// [`DependencyGraph::from_entries`] with `library` as the bundled library, which tests use
    /// to add modules to it (D13 of `standard-library`).
    pub fn from_entries_with_library(
        entry_files: &[impl AsRef<Path>],
        library: &Library,
    ) -> Result<Self, ResolveError> {
        Self::from_entries_with(entry_files, &mut SourceStore::new(), library)
    }

    /// The graph of every module of `library`, with no workspace file: what the library's own
    /// tests check (D13 of `standard-library`).
    pub fn from_library(library: &Library) -> Result<Self, ResolveError> {
        let mut nodes = HashMap::new();
        let mut packages = LibraryPackages::new();
        let mut worklist: VecDeque<PathBuf> = library
            .modules()
            .iter()
            .map(|module| library_key(&module.path))
            .collect();
        while let Some(path) = worklist.pop_front() {
            if nodes.contains_key(&path) {
                continue;
            }
            let node = library_node(&path, library, &PathBuf::new(), &mut packages)?;
            worklist.extend(node.dependencies.iter().cloned());
            nodes.insert(path, node);
        }
        let sccs = compute_sccs(&nodes);
        Ok(Self {
            workspace_root: PathBuf::new(),
            nodes,
            sccs,
            library: library.clone(),
            packages: packages
                .into_values()
                .flatten()
                .map(|index| (index.package.clone(), index))
                .collect(),
        })
    }

    /// [`DependencyGraph::from_entry`], reading every file through `store` (D9 of
    /// `hot-reload`): its overlay first, then the content it holds for a file not invalidated
    /// since, then the disk. Only content that changed since the store last read it is parsed
    /// or outlined again, so a watch session that rebuilds the graph after an edit parses the
    /// edited files alone.
    ///
    /// Library modules come from the bundled library, never from the store, so a watch session
    /// never reads, watches or invalidates them.
    pub fn from_entry_with(
        entry_file: &Path,
        store: &mut SourceStore,
    ) -> Result<Self, ResolveError> {
        Self::from_entries_with(&[entry_file], store, Library::bundled())
    }

    /// The graph of the program of `entry_files`, read through `store`, with `library` as the
    /// bundled library.
    pub fn from_entries_with(
        entry_files: &[impl AsRef<Path>],
        store: &mut SourceStore,
        library: &Library,
    ) -> Result<Self, ResolveError> {
        Self::from_entries_cached(entry_files, store, library, None)
    }

    /// [`DependencyGraph::from_entries_with`], taking the outlines of a package's files from
    /// `outlines` when it holds them and `store` does not, and recording there the ones it
    /// reads from tokens (D5 of `packages-and-imports`).
    pub fn from_entries_cached(
        entry_files: &[impl AsRef<Path>],
        store: &mut SourceStore,
        library: &Library,
        outlines: Option<&dyn OutlineCache>,
    ) -> Result<Self, ResolveError> {
        if entry_files.is_empty() {
            return Err(ResolveError::Io {
                path: PathBuf::new(),
                message: "No entry files provided to build dependency graph".to_string(),
            });
        }
        if let Some(cache) = outlines {
            prime_bundled_outlines(library, cache);
        }
        // Every directory the resolution looks into is read once (compile speed).
        store.listings = DirectoryListings::with_virtual_files(store.overlay.keys().cloned());
        // An entry is known by the name its directory lists it under, as its package's index
        // knows it: on a file system that ignores case it may have been given under another.
        let entries: Vec<PathBuf> = entry_files
            .iter()
            .map(|entry| {
                store
                    .listings
                    .listed_spelling(&absolute_path(entry.as_ref()))
            })
            .collect();
        let first_entry = entries[0].clone();
        let first = store.read(&first_entry)?;
        let workspace_root = discover_root_with(
            &first_entry,
            first.file.package.as_ref(),
            &mut store.listings,
        )?;
        let mut builder = Builder {
            store,
            outlines,
            library,
            workspace_root,
            workspace_packages: HashMap::new(),
            library_packages: HashMap::new(),
            nodes: HashMap::new(),
        };
        builder.reach(entries.into_iter())?;
        let Builder {
            workspace_root,
            workspace_packages,
            library_packages,
            nodes,
            ..
        } = builder;
        let sccs = compute_sccs(&nodes);
        let packages = workspace_packages
            .into_values()
            .chain(library_packages.into_values())
            .flatten()
            .map(|index| (index.package.clone(), index))
            .collect();
        Ok(Self {
            workspace_root,
            nodes,
            sccs,
            library: library.clone(),
            packages,
        })
    }

    /// Returns a reference to the source node at the given path, if present.
    pub fn get_node(&self, path: &Path) -> Option<&SourceNode> {
        self.nodes.get(path)
    }

    /// Returns the topologically sorted Strongly Connected Components (dependency-first order).
    pub fn sccs(&self) -> &[SccCluster] {
        &self.sccs
    }

    /// Alias for `sccs()`, returning the dependency-first topological compilation schedule.
    pub fn topological_order(&self) -> &[SccCluster] {
        &self.sccs
    }

    /// Returns true if the dependency graph contains any cyclic SCC clusters or self-loops.
    pub fn is_cyclic(&self) -> bool {
        self.sccs.iter().any(|c| {
            if c.files.len() > 1 {
                true
            } else if let Some(single_file) = c.files.first() {
                if let Some(node) = self.nodes.get(single_file) {
                    node.dependencies.contains(single_file)
                } else {
                    false
                }
            } else {
                false
            }
        })
    }

    /// Returns the total number of files in the dependency graph.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns true if the dependency graph contains no files.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Every file of the workspace that the program read without reaching it: the files of
    /// its referenced packages that were outlined only, in no particular order.
    pub fn outlined_files(&self) -> impl Iterator<Item = &Path> {
        self.packages
            .values()
            .filter(|index| index.origin == SourceOrigin::Workspace)
            .flat_map(|index| &index.files)
            .map(|file| file.path.as_path())
            .filter(|path| !self.nodes.contains_key(*path))
    }
}

/// The state of one graph build: what it has reached, and the index of every package it has
/// referenced.
struct Builder<'a> {
    store: &'a mut SourceStore,
    /// The outlines other runs recorded, if a build cache is in use.
    outlines: Option<&'a dyn OutlineCache>,
    library: &'a Library,
    workspace_root: PathBuf,
    /// The index of each workspace package referenced so far, by its segments; `None` for a
    /// package that has no directory or no source file.
    workspace_packages: HashMap<Vec<String>, Option<Arc<PackageIndex>>>,
    /// Likewise for the packages of the library.
    library_packages: LibraryPackages,
    nodes: HashMap<PathBuf, SourceNode>,
}

impl Builder<'_> {
    /// Reaches `entries` and everything they depend on, breadth first.
    fn reach(&mut self, entries: impl Iterator<Item = PathBuf>) -> Result<(), ResolveError> {
        let mut worklist: VecDeque<PathBuf> = entries.collect();
        let mut visited: HashSet<PathBuf> = HashSet::new();
        while let Some(path) = worklist.pop_front() {
            if !visited.insert(path.clone()) {
                continue;
            }
            // A library file is loaded from the library, under its virtual key (D2 of
            // `standard-library`), which is relative as no workspace file's path is.
            let node = if path.is_relative() {
                library_node(
                    &path,
                    self.library,
                    &self.workspace_root,
                    &mut self.library_packages,
                )?
            } else {
                self.workspace_node(&path)?
            };
            for dependency in &node.dependencies {
                if !visited.contains(dependency) {
                    worklist.push_back(dependency.clone());
                }
            }
            self.nodes.insert(path, node);
        }
        Ok(())
    }

    /// The node of the workspace file at `path`: parsed, with its scope computed and the names
    /// it mentions looked up in it.
    fn workspace_node(&mut self, path: &Path) -> Result<SourceNode, ResolveError> {
        let parsed = self.store.read(path)?;
        let source_file = &parsed.file;

        // The reserved root packages name the bundled library (D2 of `standard-library`, D13 of
        // `packages-and-imports`).
        if let Some(package) = &source_file.package {
            if package
                .path
                .first()
                .is_some_and(|root| is_reserved_root(root))
            {
                return Err(ResolveError::ReservedPackage {
                    file: path.to_path_buf(),
                    package: package.package_string(),
                });
            }
        }

        let current_root =
            discover_root_with(path, source_file.package.as_ref(), &mut self.store.listings)?;
        // Root consistency check (E1004 InconsistentWorkspaceRoot)
        let roots_differ = if current_root == self.workspace_root {
            false
        } else if let (Ok(c1), Ok(c2)) = (
            current_root.canonicalize(),
            self.workspace_root.canonicalize(),
        ) {
            c1 != c2
        } else {
            true
        };
        if roots_differ {
            return Err(ResolveError::InconsistentWorkspaceRoot {
                file: path.to_path_buf(),
                file_root: current_root,
                workspace_root: self.workspace_root.clone(),
            });
        }

        let package: Vec<String> = source_file
            .package
            .as_ref()
            .map(|p| p.path.clone())
            .unwrap_or_default();

        let mut scope = FileScope::of(path);
        if let Some(index) = self.workspace_package(&package)? {
            scope.set_package(index);
        }
        let mut path_imports = Vec::new();
        for import in &source_file.imports {
            match &import.kind {
                ImportKind::Root | ImportKind::Sibling => {
                    let targets = match resolve_library_import(import, self.library) {
                        LibraryImport::Files(keys) => keys,
                        LibraryImport::Missing(error) => return Err(error),
                        LibraryImport::NotLibrary => vec![resolve_import_with(
                            path,
                            import,
                            &self.workspace_root,
                            &mut self.store.listings,
                        )?],
                    };
                    for target in targets {
                        if !path_imports.contains(&target) {
                            path_imports.push(target);
                        }
                    }
                }
                ImportKind::Star => {
                    let index = self.imported_package(path, import, &import.path)?;
                    scope.import_package(index);
                }
                ImportKind::Package { .. } => {
                    let (package, declared, visible) =
                        import.imported_name().expect("a package import");
                    let index = self.imported_package(path, import, package)?;
                    require_declaration(path, import, &index, declared, &self.workspace_root)?;
                    scope.import_name(visible, index, declared);
                }
            }
        }
        import_defaults(&mut scope, self.library, &mut self.library_packages)?;

        let resolved = scope.resolve(&parsed.mentions);
        let dependencies = dependencies_of(&path_imports, &resolved);
        Ok(SourceNode {
            path: path.to_path_buf(),
            origin: SourceOrigin::Workspace,
            workspace_root: self.workspace_root.clone(),
            package,
            source: parsed.content,
            source_file: parsed.file,
            mentions: parsed.mentions,
            path_imports,
            resolved,
            dependencies,
        })
    }

    /// The index of the package a package import or a star import names, or `E1010` when
    /// neither a directory under the root nor the library gives it.
    fn imported_package(
        &mut self,
        file: &Path,
        import: &ImportDecl,
        package: &[String],
    ) -> Result<Arc<PackageIndex>, ResolveError> {
        // A package under a reserved root is the library's, whatever directory the workspace
        // holds (D13 of `packages-and-imports`).
        if package.first().is_some_and(|root| is_reserved_root(root)) {
            return library_import(
                file,
                import,
                package,
                self.library,
                &mut self.library_packages,
            );
        }
        self.workspace_package(package)?
            .ok_or_else(|| ResolveError::UnresolvedImport {
                file: file.to_path_buf(),
                line: import.span.line,
                column: import.span.column,
                import_path: import.path_string(),
                reason: format!(
                    "there is no package '{}': the directory '{}' of the workspace holds no source file",
                    package.join("."),
                    package.join("/")
                ),
                package_directory: Some(
                    package
                        .iter()
                        .fold(self.workspace_root.clone(), |directory, segment| {
                            directory.join(segment)
                        }),
                ),
            })
    }

    /// The index of the workspace package `package`: the `.prism` files directly in its
    /// directory under the root, each read once and outlined (D5 of `packages-and-imports`).
    /// `None` when the directory does not exist, with its exact case, or holds no source file.
    fn workspace_package(
        &mut self,
        package: &[String],
    ) -> Result<Option<Arc<PackageIndex>>, ResolveError> {
        if let Some(known) = self.workspace_packages.get(package) {
            return Ok(known.clone());
        }
        let index = self.index_workspace_package(package)?;
        self.workspace_packages
            .insert(package.to_vec(), index.clone());
        Ok(index)
    }

    fn index_workspace_package(
        &mut self,
        package: &[String],
    ) -> Result<Option<Arc<PackageIndex>>, ResolveError> {
        let mut directory = self.workspace_root.clone();
        for segment in package {
            // The directory is found with its exact case, as an import's target is.
            if !self.store.listings.contains(&directory, segment) {
                return Ok(None);
            }
            directory.push(segment);
        }
        let paths = self.store.listings.source_files(&directory);
        if paths.is_empty() {
            return Ok(None);
        }
        let outlines = self.store.outlines_of(&paths, self.outlines)?;
        let mut files = Vec::with_capacity(paths.len());
        for (path, outline) in paths.into_iter().zip(outlines) {
            // A directory holds one package (D1): every file declares the one its path gives.
            let declared = outline.package.as_deref().unwrap_or_default();
            if declared != package {
                return Err(ResolveError::PackageHeterogeneity {
                    file: path,
                    package_dir: directory,
                    declared_package: declared.join("."),
                    expected_package: package.join("."),
                });
            }
            files.push(IndexedFile { path, outline });
        }
        PackageIndex::new(package.join("."), SourceOrigin::Workspace, files)
            .map(|index| Some(Arc::new(index)))
    }
}

/// The index of each library package a build referenced, by its segments; `None` for a package
/// the library does not have.
type LibraryPackages = HashMap<Vec<String>, Option<Arc<PackageIndex>>>;

/// The index of the library package `package`, looked up once per build.
fn library_package(
    library: &Library,
    package: &[String],
    packages: &mut LibraryPackages,
) -> Result<Option<Arc<PackageIndex>>, ResolveError> {
    if let Some(known) = packages.get(package) {
        return Ok(known.clone());
    }
    let index = library_package_index(library, package)?;
    packages.insert(package.to_vec(), index.clone());
    Ok(index)
}

/// The index of the library package a package import or a star import of `file` names, or
/// `E1010` when the library has no such package.
fn library_import(
    file: &Path,
    import: &ImportDecl,
    package: &[String],
    library: &Library,
    packages: &mut LibraryPackages,
) -> Result<Arc<PackageIndex>, ResolveError> {
    library_package(library, package, packages)?.ok_or_else(|| ResolveError::UnresolvedImport {
        file: file.to_path_buf(),
        line: import.span.line,
        column: import.span.column,
        import_path: import.path_string(),
        reason: format!("the bundled library has no package '{}'", package.join(".")),
        package_directory: None,
    })
}

/// `E1010` unless `package` declares `declared` for other files: the name a package import of
/// `file` names. The reason says whether the package has no such name or one that is private
/// to its file, shown relative to `root`.
fn require_declaration(
    file: &Path,
    import: &ImportDecl,
    package: &PackageIndex,
    declared: &str,
    root: &Path,
) -> Result<(), ResolveError> {
    if !package.providers(declared).is_empty() {
        return Ok(());
    }
    let reason = match package.private_declaration(declared) {
        Some(private) => format!(
            "'{}' is private to '{}'",
            declared,
            private.strip_prefix(root).unwrap_or(private).display()
        ),
        None => format!(
            "{} declares no '{}'",
            crate::error::package_name(&package.package),
            declared
        ),
    };
    // The package's directory, where a file may start declaring the name.
    let package_directory = (package.origin == SourceOrigin::Workspace)
        .then(|| package.files.first()?.path.parent().map(Path::to_path_buf))
        .flatten();
    Err(ResolveError::UnresolvedImport {
        file: file.to_path_buf(),
        line: import.span.line,
        column: import.span.column,
        import_path: import.path_string(),
        reason,
        package_directory,
    })
}

/// Puts Kotlin's default packages in `scope`, at its lowest level (D12 of
/// `packages-and-imports`): those the library has, in the order of [`DEFAULT_PACKAGES`].
fn import_defaults(
    scope: &mut FileScope,
    library: &Library,
    packages: &mut LibraryPackages,
) -> Result<(), ResolveError> {
    for package in DEFAULT_PACKAGES {
        let segments: Vec<String> = package.split('.').map(str::to_string).collect();
        if let Some(index) = library_package(library, &segments, packages)? {
            scope.import_by_default(index);
        }
    }
    Ok(())
}

/// The dependencies of a file: its path imports, then the files of its candidates, each once.
fn dependencies_of(path_imports: &[PathBuf], resolved: &[ResolvedName]) -> Vec<PathBuf> {
    let mut dependencies = path_imports.to_vec();
    let mut seen: HashSet<&Path> = path_imports.iter().map(PathBuf::as_path).collect();
    for candidate in resolved.iter().flat_map(|name| &name.candidates) {
        if seen.insert(&candidate.file) {
            dependencies.push(candidate.file.clone());
        }
    }
    dependencies
}

/// The index of the package `package` of `library`: the modules directly in its directory,
/// outlined from their embedded sources by the pass that outlines every file, so it cannot
/// drift from them (D5 of `packages-and-imports`). The bundled library's indexes are built once
/// per process, on the first reference to each package.
pub fn library_package_index(
    library: &Library,
    package: &[String],
) -> Result<Option<Arc<PackageIndex>>, ResolveError> {
    type Built = HashMap<Vec<String>, Option<Arc<PackageIndex>>>;
    static BUNDLED: OnceLock<Mutex<Built>> = OnceLock::new();
    if library.is_bundled() {
        let built = BUNDLED.get_or_init(Default::default);
        if let Some(index) = built.lock().expect("the library's indexes").get(package) {
            return Ok(index.clone());
        }
    }
    let directory = package.join("/");
    let recorded = library
        .is_bundled()
        .then(|| BUNDLED_OUTLINES.get())
        .flatten();
    let mut files = Vec::new();
    for (position, module) in library.modules().iter().enumerate() {
        let in_package = module
            .path
            .rsplit_once('/')
            .is_some_and(|(parent, _)| parent == directory);
        if !in_package {
            continue;
        }
        let path = library_key(&module.path);
        let outline = match recorded.and_then(|outlines| outlines.get(position)) {
            Some(outline) => Arc::clone(outline),
            None => Arc::new(prism_parser::outline(&module.source).map_err(|error| {
                ResolveError::Parse {
                    path: path.clone(),
                    source: module.source.clone(),
                    error,
                }
            })?),
        };
        files.push(IndexedFile { path, outline });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let index = match files.is_empty() {
        true => None,
        false => Some(Arc::new(PackageIndex::new(
            package.join("."),
            SourceOrigin::Library,
            files,
        )?)),
    };
    if library.is_bundled() {
        BUNDLED
            .get_or_init(Default::default)
            .lock()
            .expect("the library's indexes")
            .insert(package.to_vec(), index.clone());
    }
    Ok(index)
}

/// The fewest files to outline for which a package's index entry is asked for, whatever their
/// size: each has a cost of its own to outline.
const INDEX_ENTRY_FILES: usize = 8;
/// The fewest bytes of source to outline for which a package's index entry is asked for.
const INDEX_ENTRY_BYTES: usize = 8 * 1024;

/// Outlines kept from one run to the next: the build cache's index entries (D5 of
/// `packages-and-imports`). An entry holds the outlines of the files of one package directory
/// and is found by their names and contents, so it can never be stale.
pub trait OutlineCache {
    /// The outlines of the files whose names and contents are `files`, in that order, when an
    /// entry holds them.
    fn read(&self, files: &[(&str, &str)]) -> Option<Vec<Outline>>;

    /// Records the outlines of `files`, given in the same order.
    fn write(&self, files: &[(&str, &str)], outlines: &[&Outline]);

    /// The outlines of the bundled library's files, `files` being each file's module path and
    /// the length of its source, in the library's order, when an entry of this compiler holds
    /// them. The library is part of the compiler, so the entry is found by the compiler's
    /// identity and no source is hashed.
    fn read_library(&self, files: &[(&str, usize)]) -> Option<Vec<Outline>> {
        let _ = files;
        None
    }

    /// Records the outlines of the bundled library's files, given in the order of `files`.
    fn write_library(&self, files: &[(&str, usize)], outlines: &[&Outline]) {
        let _ = (files, outlines);
    }

    /// Whether the library's outlines are known to be recorded here: read or written through
    /// this cache. A process that already has them then asks nothing more of it.
    fn holds_library(&self) -> bool {
        true
    }
}

/// The outlines of the bundled library's files, in the order of its modules, once a build
/// with an [`OutlineCache`] has read or recorded them: the library's indexes are then built
/// from them, with no file lexed for its outline.
static BUNDLED_OUTLINES: OnceLock<Vec<Arc<Outline>>> = OnceLock::new();

/// Takes the outlines of the bundled library's files from `cache`, once per process, or
/// outlines every file and records them there: the library's index is then built once per
/// compiler rather than once per run (D5 of `packages-and-imports`). A program with a user
/// interface references most of the library's packages, each of whose files would otherwise
/// be lexed for its outline at every run, before being lexed again to be parsed. A file that
/// does not outline leaves the outlines unset, and is reported when its package is indexed.
///
/// Every cache a process builds with ends up holding them, whatever an earlier build of the
/// process did with another cache, so what a build writes depends on its cache alone.
fn prime_bundled_outlines(library: &Library, cache: &dyn OutlineCache) {
    if !library.is_bundled() {
        return;
    }
    let known = BUNDLED_OUTLINES.get();
    if known.is_some() && cache.holds_library() {
        return;
    }
    let files: Vec<(&str, usize)> = library
        .modules()
        .iter()
        .map(|module| (module.path.as_str(), module.source.len()))
        .collect();
    let recorded = cache
        .read_library(&files)
        .filter(|outlines| outlines.len() == files.len());
    let outlines = match (known, recorded) {
        (Some(_), Some(_)) => return,
        (Some(known), None) => {
            let known: Vec<&Outline> = known.iter().map(Arc::as_ref).collect();
            cache.write_library(&files, &known);
            return;
        }
        (None, Some(outlines)) => outlines,
        (None, None) => {
            let outlined: Result<Vec<Outline>, _> = library
                .modules()
                .iter()
                .map(|module| prism_parser::outline(&module.source))
                .collect();
            let Ok(outlines) = outlined else {
                return;
            };
            cache.write_library(&files, &outlines.iter().collect::<Vec<_>>());
            outlines
        }
    };
    let _ = BUNDLED_OUTLINES.set(outlines.into_iter().map(Arc::new).collect());
}

/// A file read through a [`SourceStore`] and parsed.
#[derive(Debug, Clone)]
pub struct ParsedSource {
    pub content: String,
    pub file: Arc<SourceFile>,
    pub outline: Arc<Outline>,
    /// The names the file's declarations mention, sorted.
    pub mentions: Arc<[String]>,
}

/// The source text of every file a program read, with its outline and, for a file it reached,
/// its syntax tree, so that rebuilding a watch session's dependency graph after an edit parses
/// and outlines only the files whose content changed (D9 and D16 of `hot-reload`, D5 of
/// `packages-and-imports`). An overlay maps paths to content that replaces what is on disk: an
/// edit script's virtual edits, which leave every file on disk unchanged. Paths are absolute.
#[derive(Debug, Default)]
pub struct SourceStore {
    entries: HashMap<PathBuf, StoredSource>,
    overlay: HashMap<PathBuf, String>,
    /// Paths to read again from the overlay or the disk.
    stale: HashSet<PathBuf>,
    /// The number of files parsed through the store.
    parses: usize,
    /// The number of files outlined through the store without being parsed.
    outlines: usize,
    /// The number of times a file's content was read, from the overlay or the disk.
    reads: usize,
    /// The number of packages whose outlines came from an [`OutlineCache`].
    index_reads: usize,
    /// The directories the last build listed.
    listings: DirectoryListings,
}

#[derive(Debug)]
struct StoredSource {
    content: String,
    outline: Arc<Outline>,
    /// The syntax tree and the mentions, once the file has been parsed.
    parsed: Option<(Arc<SourceFile>, Arc<[String]>)>,
}

impl StoredSource {
    fn parsed(&self) -> Option<ParsedSource> {
        let (file, mentions) = self.parsed.as_ref()?;
        Some(ParsedSource {
            content: self.content.clone(),
            file: Arc::clone(file),
            outline: Arc::clone(&self.outline),
            mentions: Arc::clone(mentions),
        })
    }
}

impl SourceStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes `path` read as `content` from now on, whatever the disk holds.
    pub fn set_overlay(&mut self, path: PathBuf, content: String) {
        self.stale.insert(path.clone());
        self.overlay.insert(path, content);
    }

    /// Marks `paths` to be read again at the next build.
    pub fn invalidate(&mut self, paths: &[PathBuf]) {
        self.stale.extend(paths.iter().cloned());
    }

    /// The number of files parsed through the store so far.
    pub fn parses(&self) -> usize {
        self.parses
    }

    /// The number of files outlined through the store so far without being parsed.
    pub fn outlines(&self) -> usize {
        self.outlines
    }

    /// The number of times the store read a file's content so far.
    pub fn reads(&self) -> usize {
        self.reads
    }

    /// The number of packages whose outlines the store took from an [`OutlineCache`] so far.
    pub fn index_reads(&self) -> usize {
        self.index_reads
    }

    /// The directories the last build listed, each once.
    pub fn directories_read(&self) -> &[PathBuf] {
        self.listings.directories_read()
    }

    /// Every path the store holds content for, parsed or outlined, in no particular order.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.entries.keys().map(PathBuf::as_path)
    }

    /// The content the store last read for `path`.
    pub fn content(&self, path: &Path) -> Option<&str> {
        self.entries.get(path).map(|entry| entry.content.as_str())
    }

    /// What `path` reads as now: its overlay content, else the disk's.
    pub fn current_content(&self, path: &Path) -> std::io::Result<String> {
        match self.overlay.get(path) {
            Some(content) => Ok(content.clone()),
            None => std::fs::read_to_string(path),
        }
    }

    /// Whether `path` is marked to be read again at the next build.
    pub fn is_stale(&self, path: &Path) -> bool {
        self.stale.contains(path)
    }

    /// Whether `path` reads differently now than when the store last read it: a file it never
    /// read, or one that cannot be read any more, counts as changed.
    pub fn has_changed(&self, path: &Path) -> bool {
        match (self.current_content(path), self.content(path)) {
            (Ok(now), Some(before)) => now != before,
            _ => true,
        }
    }

    /// The content of `path` to parse or outline: what the store holds when the path is not
    /// stale, so a file is read once however it is used, else what it reads as now.
    fn fetch(&mut self, path: &Path) -> Result<String, ResolveError> {
        let is_stale = self.stale.remove(path);
        if !is_stale {
            if let Some(entry) = self.entries.get(path) {
                return Ok(entry.content.clone());
            }
        }
        self.reads += 1;
        self.current_content(path).map_err(|e| ResolveError::Io {
            path: path.to_path_buf(),
            message: e.to_string(),
        })
    }

    /// A file that does not parse or outline is read again next time, and its last good
    /// content is forgotten: whatever it reads as next, even that content again, is a change.
    fn forget(&mut self, path: &Path) {
        self.stale.insert(path.to_path_buf());
        self.entries.remove(path);
    }

    /// The content, syntax tree, outline and mentions of `path`: kept when the content is the
    /// one last parsed, parsed otherwise.
    fn read(&mut self, path: &Path) -> Result<ParsedSource, ResolveError> {
        let content = self.fetch(path)?;
        if let Some(entry) = self.entries.get(path) {
            if entry.content == content {
                if let Some(parsed) = entry.parsed() {
                    return Ok(parsed);
                }
            }
        }
        self.parses += 1;
        let outlined = match prism_parser::parse_source_with_outline(&content) {
            Ok(outlined) => outlined,
            Err(error) => {
                self.forget(path);
                return Err(ResolveError::Parse {
                    path: path.to_path_buf(),
                    source: content,
                    error,
                });
            }
        };
        let entry = StoredSource {
            content,
            outline: Arc::new(outlined.outline),
            parsed: Some((Arc::new(outlined.file), outlined.mentions.into())),
        };
        let parsed = entry.parsed().expect("just parsed");
        self.entries.insert(path.to_path_buf(), entry);
        Ok(parsed)
    }

    /// The outlines of `paths`, the source files of one package directory in name order (D5
    /// of `packages-and-imports`). The outline of a file whose content is the one the store
    /// last read is kept. When one is missing, `cache` is asked for the outlines of the whole
    /// directory, by its files' names and contents; when it has none, each missing outline
    /// is read from the file's tokens, without parsing a body, and the directory's outlines
    /// are recorded there. So a file is lexed for its outline once per content, across runs.
    fn outlines_of(
        &mut self,
        paths: &[PathBuf],
        cache: Option<&dyn OutlineCache>,
    ) -> Result<Vec<Arc<Outline>>, ResolveError> {
        let mut contents = Vec::with_capacity(paths.len());
        for path in paths {
            contents.push(self.fetch(path)?);
        }
        let mut outlines: Vec<Option<Arc<Outline>>> = paths
            .iter()
            .zip(&contents)
            .map(|(path, content)| {
                let entry = self.entries.get(path)?;
                (entry.content == *content).then(|| Arc::clone(&entry.outline))
            })
            .collect();
        if outlines.iter().all(Option::is_some) {
            return Ok(outlines.into_iter().flatten().collect());
        }
        // An index entry is worth asking for only when the outlines that are missing cost
        // more to make than an entry costs to read: reading one costs what lexing some five
        // kilobytes does, so a package with a few small files to outline is outlined
        // directly, and writes no entry.
        let (missing_files, missing_bytes) = outlines
            .iter()
            .zip(&contents)
            .filter(|(outline, _)| outline.is_none())
            .fold((0, 0), |(files, bytes), (_, content)| {
                (files + 1, bytes + content.len())
            });
        let cache = cache
            .filter(|_| missing_files >= INDEX_ENTRY_FILES || missing_bytes >= INDEX_ENTRY_BYTES);
        let names: Vec<String> = paths
            .iter()
            .map(|path| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        let files: Vec<(&str, &str)> = names
            .iter()
            .map(String::as_str)
            .zip(contents.iter().map(String::as_str))
            .collect();
        let cached = cache
            .and_then(|cache| cache.read(&files))
            .filter(|cached| cached.len() == paths.len());
        let from_cache = cached.is_some();
        if from_cache {
            self.index_reads += 1;
        }
        let mut cached = cached.map(Vec::into_iter);
        for (index, path) in paths.iter().enumerate() {
            let recorded = cached.as_mut().and_then(Iterator::next);
            if outlines[index].is_some() {
                continue;
            }
            let outline = match recorded {
                Some(outline) => outline,
                None => {
                    self.outlines += 1;
                    match prism_parser::outline(&contents[index]) {
                        Ok(outline) => outline,
                        Err(error) => {
                            self.forget(path);
                            return Err(ResolveError::Parse {
                                path: path.clone(),
                                source: contents[index].clone(),
                                error,
                            });
                        }
                    }
                }
            };
            let outline = Arc::new(outline);
            self.entries.insert(
                path.clone(),
                StoredSource {
                    content: contents[index].clone(),
                    outline: Arc::clone(&outline),
                    parsed: None,
                },
            );
            outlines[index] = Some(outline);
        }
        let outlines: Vec<Arc<Outline>> = outlines.into_iter().flatten().collect();
        if let (Some(cache), false) = (cache, from_cache) {
            let recorded: Vec<&Outline> = outlines.iter().map(Arc::as_ref).collect();
            cache.write(&files, &recorded);
        }
        Ok(outlines)
    }
}

/// The node of the library file whose key is `key`: its embedded source, parsed once per
/// process for the bundled library, with its scope computed in the library alone (D2 of
/// `standard-library`, D13 of `packages-and-imports`): its package's other files, the library
/// packages it imports and the default imports. A library file never names the workspace.
fn library_node(
    key: &Path,
    library: &Library,
    workspace_root: &Path,
    packages: &mut LibraryPackages,
) -> Result<SourceNode, ResolveError> {
    let module = key
        .to_str()
        .and_then(|key| key.strip_suffix(".prism"))
        .unwrap_or_default();
    let source = library
        .module(module)
        .ok_or_else(|| ResolveError::LibraryImportNotFound {
            import_path: format!("/{}", module),
            reason: format!("the bundled library has no module '{}'", module),
        })?
        .source
        .clone();
    let (source_file, mentions) =
        parse_library_module(module, &source, library).map_err(|error| ResolveError::Parse {
            path: key.to_path_buf(),
            source: source.clone(),
            error,
        })?;
    let package: Vec<String> = source_file
        .package
        .as_ref()
        .map(|p| p.path.clone())
        .unwrap_or_default();
    // The file's directory, which a sibling import names a file of and which holds the files
    // of its package.
    let directory: Vec<String> = module
        .rsplit_once('/')
        .map(|(directory, _)| directory.split('/').map(str::to_string).collect())
        .unwrap_or_default();

    let mut scope = FileScope::of(key);
    if let Some(index) = library_package(library, &directory, packages)? {
        scope.set_package(index);
    }
    let mut path_imports = Vec::new();
    for import in &source_file.imports {
        match &import.kind {
            ImportKind::Root => match resolve_library_import(import, library) {
                LibraryImport::Files(targets) => {
                    for target in targets {
                        if !path_imports.contains(&target) {
                            path_imports.push(target);
                        }
                    }
                }
                LibraryImport::Missing(error) => return Err(error),
                LibraryImport::NotLibrary => {
                    return Err(ResolveError::LibraryImportNotFound {
                        import_path: import.path_string(),
                        reason: "library files import only library modules".to_string(),
                    })
                }
            },
            ImportKind::Sibling => {
                // A sibling import names a file of the importing file's directory.
                let mut segments = directory.clone();
                segments.extend(import.path.iter().cloned());
                let sibling = segments.join("/");
                if library.module(&sibling).is_none() {
                    return Err(ResolveError::LibraryImportNotFound {
                        import_path: import.path_string(),
                        reason: format!(
                            "library files import only library modules, and the bundled library has no module '{}'",
                            sibling
                        ),
                    });
                }
                let target = library_key(&sibling);
                if !path_imports.contains(&target) {
                    path_imports.push(target);
                }
            }
            ImportKind::Star => {
                let index = library_import(key, import, &import.path, library, packages)?;
                scope.import_package(index);
            }
            ImportKind::Package { .. } => {
                let (package, declared, visible) =
                    import.imported_name().expect("a package import");
                let index = library_import(key, import, package, library, packages)?;
                require_declaration(key, import, &index, declared, Path::new(""))?;
                scope.import_name(visible, index, declared);
            }
        }
    }
    import_defaults(&mut scope, library, packages)?;

    let resolved = scope.resolve(&mentions);
    let dependencies = dependencies_of(&path_imports, &resolved);
    Ok(SourceNode {
        path: key.to_path_buf(),
        origin: SourceOrigin::Library,
        workspace_root: workspace_root.to_path_buf(),
        package,
        source,
        source_file,
        mentions,
        path_imports,
        resolved,
        dependencies,
    })
}

/// The syntax tree and the mentions of the library file `module` with `source`: for the
/// bundled library, those of the first graph of the process that reached it, so that a watch
/// session that rebuilds its graph after every edit never parses the library again.
fn parse_library_module(
    module: &str,
    source: &str,
    library: &Library,
) -> Result<(Arc<SourceFile>, Arc<[String]>), prism_parser::ParseError> {
    type Parsed = HashMap<String, (Arc<SourceFile>, Arc<[String]>)>;
    static PARSED: OnceLock<Mutex<Parsed>> = OnceLock::new();
    let parse = |source: &str| {
        prism_parser::parse_source_with_outline(source)
            .map(|outlined| (Arc::new(outlined.file), Arc::from(outlined.mentions)))
    };
    let bundled = library.module(module) == Library::bundled().module(module);
    if !bundled {
        return parse(source);
    }
    let parsed = PARSED.get_or_init(Default::default);
    if let Some(file) = parsed.lock().expect("the parse cache").get(module) {
        return Ok(file.clone());
    }
    let file = parse(source)?;
    parsed
        .lock()
        .expect("the parse cache")
        .insert(module.to_string(), file.clone());
    Ok(file)
}

/// Tarjan's strongly connected components algorithm producing a dependency-first topological sort.
fn compute_sccs(nodes: &HashMap<PathBuf, SourceNode>) -> Vec<SccCluster> {
    let mut file_list: Vec<PathBuf> = nodes.keys().cloned().collect();
    file_list.sort(); // Deterministic file ordering

    let file_to_id: HashMap<PathBuf, usize> = file_list
        .iter()
        .enumerate()
        .map(|(idx, path)| (path.clone(), idx))
        .collect();

    let n = file_list.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];

    for (path, node) in nodes {
        if let Some(&u) = file_to_id.get(path) {
            for imp in &node.dependencies {
                if let Some(&v) = file_to_id.get(imp) {
                    adj[u].push(v);
                }
            }
            adj[u].sort();
            adj[u].dedup();
        }
    }

    let mut state = TarjanState::new(&adj);

    for u in 0..n {
        if !state.indices.contains_key(&u) {
            state.strongconnect(u);
        }
    }

    let mut clusters = Vec::new();
    for raw in state.sccs {
        let mut files: Vec<PathBuf> = raw.into_iter().map(|id| file_list[id].clone()).collect();
        files.sort();
        clusters.push(SccCluster { files });
    }

    clusters
}

struct TarjanState<'a> {
    current_index: usize,
    stack: Vec<usize>,
    on_stack: HashSet<usize>,
    indices: HashMap<usize, usize>,
    lowlink: HashMap<usize, usize>,
    adj: &'a [Vec<usize>],
    sccs: Vec<Vec<usize>>,
}

impl<'a> TarjanState<'a> {
    fn new(adj: &'a [Vec<usize>]) -> Self {
        Self {
            current_index: 0,
            stack: Vec::new(),
            on_stack: HashSet::new(),
            indices: HashMap::new(),
            lowlink: HashMap::new(),
            adj,
            sccs: Vec::new(),
        }
    }

    fn strongconnect(&mut self, u: usize) {
        self.indices.insert(u, self.current_index);
        self.lowlink.insert(u, self.current_index);
        self.current_index += 1;
        self.stack.push(u);
        self.on_stack.insert(u);

        for &v in &self.adj[u] {
            if !self.indices.contains_key(&v) {
                self.strongconnect(v);
                let v_low = self.lowlink[&v];
                let u_low = self.lowlink.get_mut(&u).unwrap();
                *u_low = (*u_low).min(v_low);
            } else if self.on_stack.contains(&v) {
                let v_idx = self.indices[&v];
                let u_low = self.lowlink.get_mut(&u).unwrap();
                *u_low = (*u_low).min(v_idx);
            }
        }

        if self.lowlink[&u] == self.indices[&u] {
            let mut scc = Vec::new();
            while let Some(w) = self.stack.pop() {
                self.on_stack.remove(&w);
                scc.push(w);
                if w == u {
                    break;
                }
            }
            self.sccs.push(scc);
        }
    }
}
