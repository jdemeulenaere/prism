//! Import-directed dependency graph, Tarjan's SCC cycle grouping, and topological ordering.
//!
//! Implements the "Import-Directed Compilation Isolation" and "Dependency Graph and SCC Cycle
//! Decomposition" requirements of the `package-resolution` spec, and upholds the single-file
//! compilation unit and zero-marker invariants.

use crate::error::{ImportSite, ResolveError};
use crate::import::{
    is_crate_directory, resolve_import_with, resolve_library_import, LibraryImport,
};
use crate::root::{absolute_path, discover_root_with, DirectoryListings};
use prism_ast::SourceFile;
use prism_library::{Library, ROOT_PACKAGE};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

/// What a precompiled library knows of the library modules it holds, so that a graph reaching
/// one needs not parse it (D8 of `precompiled-library`): its package and its direct imports,
/// which its source determines.
pub trait PrecompiledModules {
    /// The package and direct imports of the library module `module` when the precompiled
    /// library holds it built from exactly `source`, else `None`.
    fn module_header(&self, module: &str, source: &str) -> Option<PrecompiledHeader>;
}

/// The package segments and direct imports (module paths, in import order) of a precompiled
/// library module: what its parse would give a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrecompiledHeader {
    pub package: Vec<String>,
    pub imports: Vec<String>,
}

/// The number of library syntax trees the process's graphs have obtained ([`library_parses`]).
static LIBRARY_PARSES: AtomicUsize = AtomicUsize::new(0);

/// The number of times a library module's syntax tree was needed in this process, whether it
/// was parsed or taken from the trees parsed before: a program whose library files the
/// precompiled library serves needs none on a start or a check (D8 of `precompiled-library`).
/// For tests, which read it in a process of their own.
pub fn library_parses() -> usize {
    LIBRARY_PARSES.load(Ordering::Relaxed)
}

/// Where a source file comes from (D2 of `standard-library`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceOrigin {
    /// A file of the workspace, read from disk (or a watch session's overlay).
    Workspace,
    /// A module of the bundled library, embedded in the executable and never read from disk.
    Library,
    /// A Rust module: a crate directory, whose source the compiler generates from its binding
    /// record and never writes (D11 of `rust-packages`).
    Rust,
}

/// The key of the library module `module` (`prism/core`) in a graph: the virtual relative path
/// `prism/core.prism`, which no workspace file's absolute path can equal and which is how
/// diagnostics, `--explain-cache` and runtime errors show it.
pub fn library_key(module: &str) -> PathBuf {
    PathBuf::from(format!("{}.prism", module))
}

/// A compiled compilation unit in the dependency graph.
#[derive(Debug, Clone)]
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
    /// Parsed AST of the source file ([`SourceNode::source_file`]), shared with the store or
    /// the process's parsed library that keeps it: a graph is built without copying a syntax
    /// tree. Empty until first used for a library module the precompiled library holds.
    syntax: OnceLock<Arc<SourceFile>>,
    /// Resolved target paths of direct imports.
    pub direct_imports: Vec<PathBuf>,
    /// The member modules, by key, whose members of the built-in types a workspace file sees
    /// without importing them, and nothing else (D2 of `explicit-library`); empty for a library
    /// file. Ordering and check keys treat them as inputs of the file.
    pub member_imports: Vec<PathBuf>,
    /// For a Rust module, each item's Prism name and hash, sorted by name: an importing file's
    /// check key takes those whose names its text contains (D3 of `rust-packages`). Empty for
    /// any other file.
    pub rust_items: Vec<(String, [u8; 32])>,
}

/// Two nodes are equal when their fields are: the syntax tree follows from the source, parsed
/// or not yet.
impl PartialEq for SourceNode {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.origin == other.origin
            && self.workspace_root == other.workspace_root
            && self.package == other.package
            && self.source == other.source
            && self.direct_imports == other.direct_imports
            && self.member_imports == other.member_imports
            && self.rust_items == other.rust_items
    }
}

impl Eq for SourceNode {}

impl SourceNode {
    /// Whether the node is a module of the bundled library.
    pub fn is_library(&self) -> bool {
        self.origin == SourceOrigin::Library
    }

    /// Whether the node is a Rust module.
    pub fn is_rust_module(&self) -> bool {
        self.origin == SourceOrigin::Rust
    }

    /// Whether the node's text is the compiler's, the bundled library's or a Rust module's,
    /// which may use the library's `external` declarations and annotations.
    pub fn has_library_forms(&self) -> bool {
        self.origin != SourceOrigin::Workspace
    }

    /// The node's syntax tree. A library module that the precompiled library holds is parsed
    /// here, on first use, from its embedded source (D8 of `precompiled-library`): a start or
    /// a check of a program it serves never asks, and a dump, a quote of its source in a
    /// diagnostic or a check of a file it does not serve gets the tree it always had.
    pub fn source_file(&self) -> &Arc<SourceFile> {
        self.syntax.get_or_init(|| {
            let module = library_module_of(&self.path);
            parse_library_module(module, &self.source).unwrap_or_else(|error| {
                panic!(
                    "the precompiled library module {} was built from a source that parses: {}",
                    module, error
                )
            })
        })
    }

    /// Whether the node's syntax tree has been built.
    pub fn is_parsed(&self) -> bool {
        self.syntax.get().is_some()
    }

    /// The node's direct imports, then its member modules: every file whose ABI its Phase 2
    /// reads.
    pub fn imports_with_member_modules(&self) -> impl Iterator<Item = &PathBuf> {
        self.direct_imports.iter().chain(&self.member_imports)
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

/// An import-directed dependency graph of source files and their SCC compilation order.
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
}

impl DependencyGraph {
    /// Constructs an import-directed dependency graph starting from a single entry file.
    pub fn from_entry(entry_file: &Path) -> Result<Self, ResolveError> {
        Self::from_entries(&[entry_file])
    }

    /// Constructs an import-directed dependency graph starting from one or more entry files.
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
        Self::build(entry_files, &mut SourceStore::new(), library, None)
    }

    /// [`DependencyGraph::from_entries_with_library`], taking each library module that
    /// `precompiled` holds with its source from it, unparsed (D8 of `precompiled-library`).
    pub fn from_entries_with_precompiled(
        entry_files: &[impl AsRef<Path>],
        library: &Library,
        precompiled: Option<&dyn PrecompiledModules>,
    ) -> Result<Self, ResolveError> {
        Self::build(entry_files, &mut SourceStore::new(), library, precompiled)
    }

    /// The graph of every module of `library`, with no workspace file: what the library's own
    /// tests check (D13 of `standard-library`).
    pub fn from_library(library: &Library) -> Result<Self, ResolveError> {
        let mut nodes = HashMap::new();
        let mut worklist: VecDeque<PathBuf> = library
            .modules()
            .iter()
            .map(|module| library_key(&module.path))
            .collect();
        while let Some(path) = worklist.pop_front() {
            if nodes.contains_key(&path) {
                continue;
            }
            let node = library_node(&path, library, &PathBuf::new(), None)?;
            worklist.extend(node.direct_imports.iter().cloned());
            nodes.insert(path, node);
        }
        let sccs = compute_sccs(&nodes);
        Ok(Self {
            workspace_root: PathBuf::new(),
            nodes,
            sccs,
            library: library.clone(),
        })
    }

    /// [`DependencyGraph::from_entry`], reading every file through `store` (D9 of
    /// `hot-reload`): its overlay first, then the content it holds for a file not invalidated
    /// since, then the disk. Only content that changed since the store last read it is parsed
    /// again, so a watch session that rebuilds the graph after an edit parses the edited files
    /// alone.
    ///
    /// Library modules come from the bundled library, never from the store, so a watch session
    /// never reads, watches or invalidates them.
    pub fn from_entry_with(
        entry_file: &Path,
        store: &mut SourceStore,
    ) -> Result<Self, ResolveError> {
        Self::build(&[entry_file], store, Library::bundled(), None)
    }

    /// [`DependencyGraph::from_entry_with`], taking each library module that `precompiled`
    /// holds with its source from it, unparsed (D8 of `precompiled-library`).
    pub fn from_entry_with_precompiled(
        entry_file: &Path,
        store: &mut SourceStore,
        precompiled: Option<&dyn PrecompiledModules>,
    ) -> Result<Self, ResolveError> {
        Self::build(&[entry_file], store, Library::bundled(), precompiled)
    }

    fn build(
        entry_files: &[impl AsRef<Path>],
        store: &mut SourceStore,
        library: &Library,
        precompiled: Option<&dyn PrecompiledModules>,
    ) -> Result<Self, ResolveError> {
        if entry_files.is_empty() {
            return Err(ResolveError::Io {
                path: PathBuf::new(),
                message: "No entry files provided to build dependency graph".to_string(),
            });
        }

        // Every directory the resolution looks into is read once (compile speed).
        let mut listings = DirectoryListings::with_virtual_files(store.overlay.keys().cloned());
        // An entry is known by the name its directory lists it under, which is how a file that
        // imports it names it: on a file system that ignores case it may have been given under
        // another, and would then be a second node for one file.
        let entries: Vec<PathBuf> = entry_files
            .iter()
            .map(|entry| listings.listed_spelling(&absolute_path(entry.as_ref())))
            .collect();
        let first_entry = entries[0].clone();
        let (_, first_ast) = store.read(&first_entry)?;
        let authoritative_root =
            discover_root_with(&first_entry, first_ast.package.as_ref(), &mut listings)?;

        let mut worklist: VecDeque<PathBuf> = VecDeque::new();
        let mut visited: HashSet<PathBuf> = HashSet::new();
        let mut nodes: HashMap<PathBuf, SourceNode> = HashMap::new();

        worklist.extend(entries);

        // Each crate directory an import names, with where it was first named (D1 of
        // `rust-packages`): leaves, whose modules are asked for together once every file is
        // reached.
        let mut crates: HashMap<PathBuf, ImportSite> = HashMap::new();

        let mut library_keys: HashSet<PathBuf> = library
            .member_modules()
            .iter()
            .map(|module| library_key(module))
            .collect();

        while let Some(current_path) = worklist.pop_front() {
            if visited.contains(&current_path) {
                continue;
            }
            visited.insert(current_path.clone());

            // A library module is loaded from the library, under its virtual key (D2 of
            // `standard-library`).
            if library_keys.contains(&current_path) {
                let node = library_node(&current_path, library, &authoritative_root, precompiled)?;
                for import in &node.direct_imports {
                    library_keys.insert(import.clone());
                    if !visited.contains(import) {
                        worklist.push_back(import.clone());
                    }
                }
                nodes.insert(current_path, node);
                continue;
            }

            let (content, source_file) = store.read(&current_path)?;

            // The root package `prism` names the bundled library (D2 of `standard-library`).
            if let Some(package) = &source_file.package {
                if package.path.first().map(String::as_str) == Some(ROOT_PACKAGE) {
                    return Err(ResolveError::ReservedPackage {
                        file: current_path,
                        package: package.package_string(),
                    });
                }
            }

            let current_root =
                discover_root_with(&current_path, source_file.package.as_ref(), &mut listings)?;

            // Root consistency check (E1004 InconsistentWorkspaceRoot)
            let roots_differ = if current_root == authoritative_root {
                false
            } else if let (Ok(c1), Ok(c2)) = (
                current_root.canonicalize(),
                authoritative_root.canonicalize(),
            ) {
                c1 != c2
            } else {
                true
            };

            if roots_differ {
                return Err(ResolveError::InconsistentWorkspaceRoot {
                    file: current_path,
                    file_root: current_root,
                    workspace_root: authoritative_root,
                });
            }

            // A file imported under two spellings is one import. The set keeps a file of `n`
            // import lines linear in them (compile speed).
            let mut direct_imports = Vec::new();
            let mut imported: HashSet<PathBuf> = HashSet::new();
            for import_decl in &source_file.imports {
                // An error of one import shows where it is written (D5 of `grouped-imports`).
                let at_import = |error: ResolveError| {
                    error.at_import(&current_path, import_decl.span, &content)
                };
                let resolved_target = match resolve_library_import(import_decl, library) {
                    LibraryImport::Module(key) => {
                        library_keys.insert(key.clone());
                        key
                    }
                    LibraryImport::Missing(error) => return Err(at_import(error)),
                    LibraryImport::NotLibrary => resolve_import_with(
                        &current_path,
                        import_decl,
                        &authoritative_root,
                        &mut listings,
                    )
                    .map_err(at_import)?,
                };
                if imported.insert(resolved_target.clone()) {
                    direct_imports.push(resolved_target.clone());
                }
                if !library_keys.contains(&resolved_target) && is_crate_directory(&resolved_target)
                {
                    crates.entry(resolved_target).or_insert_with(|| ImportSite {
                        file: current_path.clone(),
                        span: import_decl.span,
                        source: content.clone(),
                    });
                    continue;
                }
                if !visited.contains(&resolved_target) {
                    worklist.push_back(resolved_target);
                }
            }

            let package = source_file
                .package
                .as_ref()
                .map(|p| p.path.clone())
                .unwrap_or_default();

            // Every workspace file sees the members of the member modules (D2 of
            // `explicit-library`), and the collection interfaces' declaration files when it
            // can name one (D-021; `Library::member_modules_for`).
            let member_imports: Vec<PathBuf> = library
                .member_modules_for(&content)
                .map(|module| library_key(module))
                .collect();
            for module in &member_imports {
                if !visited.contains(module) {
                    worklist.push_back(module.clone());
                }
            }

            let node = SourceNode {
                path: current_path.clone(),
                origin: SourceOrigin::Workspace,
                workspace_root: authoritative_root.clone(),
                package,
                source: content,
                syntax: OnceLock::from(source_file),
                direct_imports,
                member_imports,
                rust_items: Vec::new(),
            };

            nodes.insert(current_path, node);
        }
        if !crates.is_empty() {
            for node in rust_nodes(crates, &authoritative_root)? {
                nodes.insert(node.path.clone(), node);
            }
        }

        let sccs = compute_sccs(&nodes);
        store.directories_read = listings.directories_read().to_vec();

        Ok(Self {
            workspace_root: authoritative_root,
            nodes,
            sccs,
            library: library.clone(),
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
                    node.direct_imports.contains(single_file)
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
}

/// The source text and syntax tree of every file a watch session read, so that rebuilding its
/// dependency graph after an edit parses only the files whose content changed (D9 and D16 of
/// `hot-reload`). An overlay maps paths to content that replaces what is on disk: an edit
/// script's virtual edits, which leave every file on disk unchanged. Paths are absolute.
#[derive(Debug, Default)]
pub struct SourceStore {
    entries: HashMap<PathBuf, StoredSource>,
    overlay: HashMap<PathBuf, String>,
    /// Paths to read again from the overlay or the disk.
    stale: HashSet<PathBuf>,
    /// The number of files parsed through the store.
    parses: usize,
    /// The number of times a file's content was read, from the overlay or the disk.
    reads: usize,
    /// The directories the last build listed, each once.
    directories_read: Vec<PathBuf>,
}

#[derive(Debug)]
struct StoredSource {
    content: String,
    file: Arc<SourceFile>,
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

    /// The number of times a build read a file's content through the store so far: once per
    /// file it reaches and does not hold, and never for a file that nothing imports.
    pub fn reads(&self) -> usize {
        self.reads
    }

    /// The directories the last build listed, each once, to verify the exact case of the paths
    /// it resolved.
    pub fn directories_read(&self) -> &[PathBuf] {
        &self.directories_read
    }

    /// Every path the store holds parsed content for, in no particular order.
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

    /// The content and syntax tree of `path`: kept when the content is the one last read,
    /// parsed otherwise.
    fn read(&mut self, path: &Path) -> Result<(String, Arc<SourceFile>), ResolveError> {
        let is_stale = self.stale.remove(path);
        if !is_stale {
            if let Some(entry) = self.entries.get(path) {
                return Ok((entry.content.clone(), Arc::clone(&entry.file)));
            }
        }
        self.reads += 1;
        let content = self.current_content(path).map_err(|e| ResolveError::Io {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        if let Some(entry) = self.entries.get(path) {
            if entry.content == content {
                return Ok((content, Arc::clone(&entry.file)));
            }
        }
        self.parses += 1;
        let file = prism_parser::parse_source(&content)
            .map(Arc::new)
            .map_err(|e| {
                // A file that does not parse is read again next time, and its last good content is
                // forgotten: whatever it reads as next, even that content again, is a change.
                self.stale.insert(path.to_path_buf());
                self.entries.remove(path);
                ResolveError::Parse {
                    path: path.to_path_buf(),
                    source: content.clone(),
                    error: e,
                }
            })?;
        self.entries.insert(
            path.to_path_buf(),
            StoredSource {
                content: content.clone(),
                file: Arc::clone(&file),
            },
        );
        Ok((content, file))
    }
}

/// The module path of the library module whose key is `key` (`prism/core` for
/// `prism/core.prism`).
fn library_module_of(key: &Path) -> &str {
    key.to_str()
        .and_then(|key| key.strip_suffix(".prism"))
        .unwrap_or_default()
}

/// The node of the library module whose key is `key`: its embedded source, parsed once per
/// process for the bundled library, with its imports resolved within the library only (D2 of
/// `standard-library`). A library file sees no member module implicitly (D7 of
/// `explicit-library`). A module that `precompiled` holds with this source is not parsed: its
/// package and imports are the precompiled library's, and its tree is parsed on first use
/// (D8 of `precompiled-library`).
fn library_node(
    key: &Path,
    library: &Library,
    workspace_root: &Path,
    precompiled: Option<&dyn PrecompiledModules>,
) -> Result<SourceNode, ResolveError> {
    let module = library_module_of(key);
    let source = library
        .module(module)
        .ok_or_else(|| ResolveError::LibraryImportNotFound {
            import_path: format!("/{}", module),
            site: None,
            reason: format!("the bundled library has no module '{}'", module),
            files: Vec::new(),
        })?
        .source
        .clone();
    // Its imports name modules of the bundled library, which a test library keeps: it only adds
    // or replaces modules.
    if let Some(header) = precompiled.and_then(|image| image.module_header(module, &source)) {
        return Ok(SourceNode {
            path: key.to_path_buf(),
            origin: SourceOrigin::Library,
            workspace_root: workspace_root.to_path_buf(),
            package: header.package,
            source,
            syntax: OnceLock::new(),
            direct_imports: header
                .imports
                .iter()
                .map(|import| library_key(import))
                .collect(),
            member_imports: Vec::new(),
            rust_items: Vec::new(),
        });
    }
    let source_file =
        parse_library_module(module, &source).map_err(|error| ResolveError::Parse {
            path: key.to_path_buf(),
            source: source.clone(),
            error,
        })?;
    let package_dir: Vec<&str> = module.split('/').collect();
    let mut direct_imports = Vec::new();
    for import in &source_file.imports {
        let at_import = |error: ResolveError| error.at_import(key, import.span, &source);
        let target = if import.is_root {
            match resolve_library_import(import, library) {
                LibraryImport::Module(target) => target,
                LibraryImport::Missing(error) => return Err(at_import(error)),
                LibraryImport::NotLibrary => {
                    return Err(at_import(ResolveError::LibraryImportNotFound {
                        import_path: import.path_string(),
                        site: None,
                        reason: "library files import only library modules".to_string(),
                        files: Vec::new(),
                    }))
                }
            }
        } else {
            // A sibling import names a module of the file's own package directory.
            let mut segments = package_dir[..package_dir.len() - 1].to_vec();
            segments.extend(import.path.iter().map(String::as_str));
            let sibling = segments.join("/");
            if library.module(&sibling).is_none() {
                return Err(at_import(ResolveError::LibraryImportNotFound {
                    import_path: import.path_string(),
                    site: None,
                    reason: format!(
                        "library files import only library modules, and the bundled library has no module '{}'",
                        sibling
                    ),
                    files: Vec::new(),
                }));
            }
            library_key(&sibling)
        };
        if !direct_imports.contains(&target) {
            direct_imports.push(target);
        }
    }
    let package = source_file
        .package
        .as_ref()
        .map(|p| p.path.clone())
        .unwrap_or_default();
    Ok(SourceNode {
        path: key.to_path_buf(),
        origin: SourceOrigin::Library,
        workspace_root: workspace_root.to_path_buf(),
        package,
        source,
        syntax: OnceLock::from(source_file),
        direct_imports,
        member_imports: Vec::new(),
        rust_items: Vec::new(),
    })
}

/// The nodes of the Rust modules of the crate directories `crates`, from one request to the
/// installed provider (D1 and D11 of `rust-packages`). A module that cannot be had is `E1011` at
/// the import that first named it.
fn rust_nodes(
    crates: HashMap<PathBuf, ImportSite>,
    workspace_root: &Path,
) -> Result<Vec<SourceNode>, ResolveError> {
    let mut directories: Vec<PathBuf> = crates.keys().cloned().collect();
    directories.sort();
    let error_at = |directory: &PathBuf, message: String| {
        let site = &crates[directory];
        let import_path = format!(
            "/{}",
            directory
                .strip_prefix(workspace_root)
                .unwrap_or(directory)
                .display()
        );
        ResolveError::RustModule {
            import_path,
            directory: directory.clone(),
            message,
            site: None,
        }
        .at_import(&site.file, site.span, &site.source)
    };
    let Some(provider) = crate::rust::installed() else {
        return Err(error_at(
            &directories[0],
            "Rust modules are built by the `prism` command, which this process is not".to_string(),
        ));
    };
    let modules = provider.modules(&directories).map_err(|error| {
        let directory = &directories[error.index.unwrap_or(0).min(directories.len() - 1)];
        error_at(directory, error.message)
    })?;
    let mut nodes = Vec::with_capacity(modules.len());
    for (directory, module) in directories.iter().zip(modules) {
        let file = prism_parser::parse_source(&module.source).map_err(|error| {
            error_at(
                directory,
                format!(
                    "its binding record gives Prism source that does not parse: {}",
                    error.message
                ),
            )
        })?;
        let package: Vec<String> = directory
            .parent()
            .and_then(|parent| parent.strip_prefix(workspace_root).ok())
            .map(|relative| {
                relative
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        nodes.push(SourceNode {
            path: directory.clone(),
            origin: SourceOrigin::Rust,
            workspace_root: workspace_root.to_path_buf(),
            package,
            source: module.source,
            syntax: OnceLock::from(Arc::new(file)),
            direct_imports: Vec::new(),
            member_imports: Vec::new(),
            rust_items: module.items,
        });
    }
    Ok(nodes)
}

/// The syntax tree of the library module `module` with `source`: for a bundled module, the
/// tree parsed by the first graph of the process that reached it, so that a watch session that
/// rebuilds its graph after every edit never parses the library again. Counted by
/// [`library_parses`].
fn parse_library_module(
    module: &str,
    source: &str,
) -> Result<Arc<SourceFile>, prism_parser::ParseError> {
    type Parsed = HashMap<String, Arc<SourceFile>>;
    static PARSED: OnceLock<std::sync::Mutex<Parsed>> = OnceLock::new();
    LIBRARY_PARSES.fetch_add(1, Ordering::Relaxed);
    let bundled = Library::bundled()
        .module(module)
        .is_some_and(|bundled| bundled.source == source);
    if !bundled {
        return prism_parser::parse_source(source).map(Arc::new);
    }
    let parsed = PARSED.get_or_init(Default::default);
    if let Some(file) = parsed.lock().expect("the parse cache").get(module) {
        return Ok(Arc::clone(file));
    }
    let file = Arc::new(prism_parser::parse_source(source)?);
    parsed
        .lock()
        .expect("the parse cache")
        .insert(module.to_string(), Arc::clone(&file));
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
            for imp in node.imports_with_member_modules() {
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
