//! Workspace and multi-file project driver for Prism CLI.

#![allow(clippy::result_large_err)]

use crate::cache::{BuildCache, EntryKind, LibraryBundle};
use crate::diagnostics;
use crate::plan::{instance_code_key, planned_display, DefinitionsHasher, ProgramDefinitions};
use prism_abi::{ContentHash, FileAbi};
use prism_codegen::{InstanceError, PlannedInstance};
use prism_library::Library;
use prism_mir::{FileSummary, MirFile};
use prism_resolver::{
    scan_directory, DependencyGraph, PrecompiledModules, ResolveError, SourceNode,
};
use prism_typechecker::TypedFile;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// The per-file pipeline lives in `prism-pipeline` (D12 of `precompiled-library`); its items keep
// their paths here.
use prism_pipeline::image::LibraryImage;
pub use prism_pipeline::{check_library, WorkspaceError};

/// The precompiled library this executable ships (D4 of `precompiled-library`), parsed once;
/// `None` when its build script could build none.
pub fn shipped_library_image() -> Option<&'static LibraryImage> {
    // `PRISM_COUNTS_LIBRARY=1` compiles the library from its sources in the run's counting
    // mode (D9 of `count-optimizer`): the image holds the default mode's code.
    if counts_compile_library() {
        return None;
    }
    static IMAGE: std::sync::OnceLock<Option<LibraryImage>> = std::sync::OnceLock::new();
    IMAGE
        .get_or_init(|| LibraryImage::parse(prism_library_image::IMAGE))
        .as_ref()
}

/// Whether `PRISM_COUNTS_LIBRARY=1` asks for the library compiled in the run's counting mode,
/// read once.
pub fn counts_compile_library() -> bool {
    static LIBRARY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LIBRARY
        .get_or_init(|| std::env::var_os("PRISM_COUNTS_LIBRARY").is_some_and(|value| value == "1"))
}

/// `image` when it was built for this process's target identity, compared once per call.
pub(crate) fn image_for_target(
    image: Option<&'static LibraryImage>,
) -> Result<Option<&'static LibraryImage>, WorkspaceError> {
    match image {
        Some(image) => {
            let target = prism_codegen::isa::target_identity().map_err(WorkspaceError::Backend)?;
            Ok(image.is_for(&target).then_some(image))
        }
        None => Ok(None),
    }
}

/// What a dependency graph takes of the library modules `image` holds, unparsed (D8 of
/// `precompiled-library`): nothing when the image is for another target, whose files are all
/// compiled from their sources.
pub(crate) fn precompiled_modules(
    image: Option<&'static LibraryImage>,
) -> Result<Option<&'static dyn PrecompiledModules>, WorkspaceError> {
    Ok(image_for_target(image)?.map(|image| image as &'static dyn PrecompiledModules))
}
pub(crate) use prism_pipeline::{
    elaborate_and_summarize, elaborate_file, extract_abis, module_path, source_of, typecheck_file,
    ElaboratedFile, ProgramAbis,
};

/// Information about a verified source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedFile {
    pub path: PathBuf,
    pub package: String,
    pub exported_symbols: usize,
    pub abi_hash: String,
    /// Whether Phase 2 ran for the file or its cached verdict was reused.
    pub cache: CacheOutcome,
}

/// Whether a file's Phase 2 ran or was skipped thanks to the build cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheOutcome {
    /// Phase 2 ran: there was no cache or no entry for the file's inputs.
    Checked,
    /// A cached verdict for exactly these inputs was reused.
    Reused,
    /// Under `prism run`: the cached verdict was reused, but the file's code was generated
    /// (D9 of `instance-cache`).
    Compiled,
    /// A library file the precompiled library serves: its summary and code came from the
    /// executable, and no cache entry was read or written for it (D9 of
    /// `precompiled-library`).
    Precompiled,
}

/// An instance of the program, and whether the cache holds its code (D10 of
/// `instance-cache`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceOutcome {
    /// The instance as shown to the user (`lib/box::keep<Int>`).
    pub instance: String,
    /// Whether the cache holds the instance's code: under `prism run` it was loaded, under
    /// `prism check` the next run will load it. Otherwise it is (or will be) instantiated.
    pub reused: bool,
}

/// How `prism check` runs.
#[derive(Debug)]
pub struct CheckOptions {
    /// The build cache to read and write, or `None` to check every file (D10 of `abi-cache`).
    pub cache: Option<BuildCache>,
    /// Whether to look up which instances the cache holds code for (`--explain-cache`), which
    /// costs one lookup per instance.
    pub explain_cache: bool,
    /// The bundled library, which tests replace to add modules to it (D13 of
    /// `standard-library`). The command line never does.
    pub library: Arc<Library>,
    /// The precompiled library: the shipped one by default, `None` to check every library
    /// file (D6 of `precompiled-library`).
    pub library_image: Option<&'static LibraryImage>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            cache: None,
            explain_cache: false,
            library: Library::shared(),
            library_image: shipped_library_image(),
        }
    }
}

/// The result of running `prism check` on a workspace or entry file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    pub workspace_root: PathBuf,
    /// The number of workspace files checked; library modules are not counted (the
    /// `build-cache` spec, "Reports List Workspace Files").
    pub total_files: usize,
    /// The workspace files, in check order.
    pub checked_files: Vec<CheckedFile>,
    /// The library modules the program reached, in check order, which only `--explain-cache`
    /// shows.
    pub library_files: Vec<CheckedFile>,
    /// The program's instances, in symbol order (D7 and D10 of `instance-cache`).
    pub instances: Vec<InstanceOutcome>,
}

/// Checks an individual entry file and its transitively imported dependencies.
///
/// Follows import-directed compilation isolation: unimported sibling files
/// in the same directory are completely excluded from parsing and checking.
pub fn check_file(entry_file: &Path) -> Result<CheckReport, WorkspaceError> {
    check_file_with(entry_file, &CheckOptions::default())
}

/// [`check_file`] with `options`.
pub fn check_file_with(
    entry_file: &Path,
    options: &CheckOptions,
) -> Result<CheckReport, WorkspaceError> {
    validate_entry_file(entry_file)?;
    let graph = DependencyGraph::from_entries_with_precompiled(
        &[entry_file],
        &options.library,
        precompiled_modules(options.library_image)?,
    )?;

    // Assert that all reachable files reside inside the discovered workspace root
    assert_workspace_boundary(&graph)?;

    validate_and_extract_abi(&graph, options)
}

/// Rejects an entry that is not an existing `.prism` file.
pub(crate) fn validate_entry_file(entry_file: &Path) -> Result<(), WorkspaceError> {
    if !entry_file.exists() {
        return Err(WorkspaceError::Io {
            path: entry_file.to_path_buf(),
            message: "File does not exist".to_string(),
        });
    }

    if !entry_file.is_file() {
        return Err(WorkspaceError::InvalidTarget(format!(
            "Path '{}' is not a file",
            entry_file.display()
        )));
    }

    let file_name = entry_file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !file_name.ends_with(".prism") {
        return Err(WorkspaceError::InvalidTarget(format!(
            "File '{}' does not have canonical extension '.prism'",
            entry_file.display()
        )));
    }
    Ok(())
}

/// Checks a directory (either a package directory or workspace root), recursively
/// scanning all subdirectories and asserting package homogeneity.
pub fn check_directory(dir: &Path) -> Result<CheckReport, WorkspaceError> {
    check_directory_with(dir, &CheckOptions::default())
}

/// [`check_directory`] with `options`.
pub fn check_directory_with(
    dir: &Path,
    options: &CheckOptions,
) -> Result<CheckReport, WorkspaceError> {
    if !dir.exists() {
        return Err(WorkspaceError::Io {
            path: dir.to_path_buf(),
            message: "Directory does not exist".to_string(),
        });
    }

    if !dir.is_dir() {
        return Err(WorkspaceError::InvalidTarget(format!(
            "Path '{}' is not a directory",
            dir.display()
        )));
    }

    // Recursively collect all directories containing .prism files
    let mut dirs_to_scan = Vec::new();
    collect_dirs_with_prism_files(dir, &mut dirs_to_scan)?;

    if dirs_to_scan.is_empty() {
        return Err(WorkspaceError::InvalidTarget(format!(
            "No '.prism' files found in directory '{}'",
            dir.display()
        )));
    }

    // Enforce package homogeneity on each directory containing .prism files
    let mut all_files = Vec::new();
    for pkg_dir in &dirs_to_scan {
        let files = scan_directory(pkg_dir)?;
        all_files.extend(files);
    }

    all_files.sort();
    all_files.dedup();

    let graph = DependencyGraph::from_entries_with_precompiled(
        &all_files,
        &options.library,
        precompiled_modules(options.library_image)?,
    )?;

    // Assert that all files reside inside the discovered workspace root
    assert_workspace_boundary(&graph)?;

    validate_and_extract_abi(&graph, options)
}

/// Universal check dispatcher accepting either a file or a directory. It uses no build cache.
pub fn check_path(path: &Path) -> Result<CheckReport, WorkspaceError> {
    check_path_with(path, &CheckOptions::default())
}

/// [`check_path`] with `options`, such as a build cache.
pub fn check_path_with(path: &Path, options: &CheckOptions) -> Result<CheckReport, WorkspaceError> {
    if path.is_file() {
        check_file_with(path, options)
    } else if path.is_dir() {
        check_directory_with(path, options)
    } else {
        Err(WorkspaceError::Io {
            path: path.to_path_buf(),
            message: "Path does not exist or is not accessible".to_string(),
        })
    }
}

/// Helper to recursively discover directories that contain direct `.prism` files.
fn collect_dirs_with_prism_files(
    dir: &Path,
    dirs: &mut Vec<PathBuf>,
) -> Result<(), WorkspaceError> {
    let entries = fs::read_dir(dir).map_err(|e| WorkspaceError::Io {
        path: dir.to_path_buf(),
        message: e.to_string(),
    })?;

    let mut has_prism_files = false;
    let mut subdirs = Vec::new();

    for entry in entries {
        let entry = entry.map_err(|e| WorkspaceError::Io {
            path: dir.to_path_buf(),
            message: e.to_string(),
        })?;
        let ft = entry.file_type().map_err(|e| WorkspaceError::Io {
            path: entry.path(),
            message: e.to_string(),
        })?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();

        if name_str.starts_with('.') {
            continue;
        }

        if ft.is_dir() {
            subdirs.push(entry.path());
        } else if name_str.ends_with(".prism") {
            has_prism_files = true;
        }
    }

    if has_prism_files {
        dirs.push(dir.to_path_buf());
    }

    subdirs.sort();
    for sub in subdirs {
        collect_dirs_with_prism_files(&sub, dirs)?;
    }

    Ok(())
}

/// Asserts that all files in the dependency graph reside within the discovered workspace root.
pub(crate) fn assert_workspace_boundary(graph: &DependencyGraph) -> Result<(), WorkspaceError> {
    let effective_root = if graph.workspace_root.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        graph.workspace_root.clone()
    };
    let canon_root = effective_root
        .canonicalize()
        .map_err(|e| WorkspaceError::Io {
            path: effective_root.clone(),
            message: e.to_string(),
        })?;

    for (path, node) in &graph.nodes {
        // A library module is not a file of the workspace (D2 of `standard-library`). A file
        // that exists only in a watch session's overlay was resolved from root-relative
        // segments without `..`, so it is inside the root (D16 of `hot-reload`).
        if node.is_library() || !path.exists() {
            continue;
        }
        let canon_path = path.canonicalize().map_err(|e| WorkspaceError::Io {
            path: path.clone(),
            message: e.to_string(),
        })?;
        if !canon_path.starts_with(&canon_root) {
            return Err(WorkspaceError::Resolve(
                ResolveError::WorkspaceBoundaryViolation {
                    import_path: diagnostics::display_path(path),
                    target_path: canon_path,
                    workspace_root: effective_root,
                    site: None,
                },
            ));
        }
    }
    Ok(())
}

/// Validates AST, extracts ABI across all files in Phase 1, and runs Phase 2 in topological SCC
/// order: typechecking each file, lowering each file that typechecks to MIR and borrow-checking
/// that MIR, stopping at the first file with type or borrow errors. With a build cache, a file
/// whose inputs have a cached verdict skips Phase 2 (`abi-cache`), and its summary is read from
/// its check entry. The program's instances are then planned from every file's summary, which
/// reports cross-file polymorphic recursion (`E6004`, D7 of `instance-cache`).
fn validate_and_extract_abi(
    graph: &DependencyGraph,
    options: &CheckOptions,
) -> Result<CheckReport, WorkspaceError> {
    // The library files the precompiled library serves, whose Phase 1 and summaries come from
    // it (D6 and D8 of `precompiled-library`); the image is compared with the target once.
    let image = image_for_target(options.library_image)?;
    let (abis, definitions) = prism_pipeline::extract_abis_with(graph, image)?;
    let cache = options.cache.as_ref();
    let mut served = crate::run::served_library_files(graph, &abis, image);

    // Phase 2: Typecheck function bodies and expressions in topological SCC order
    let mut checked_files = Vec::new();
    let mut library_files = Vec::new();
    let mut summaries: Vec<FileSummary> = Vec::new();

    // A check reads the check entries of its library files that the precompiled library does
    // not serve with one read (R2 of `explicit-file-imports`), as a start reads their units.
    let mut library = cache.map(|cache| {
        let library_keys = graph
            .topological_order()
            .iter()
            .flat_map(|cluster| &cluster.files)
            .filter(|path| graph.get_node(path).is_some_and(SourceNode::is_library))
            .filter(|path| !served.contains_key(path))
            .map(|path| file_check_key(cache.keys(), graph, &abis, path))
            .collect();
        LibraryBundle::read(
            cache,
            EntryKind::Check,
            &program_identity(graph),
            library_keys,
        )
    });

    for cluster in graph.topological_order() {
        for file_path in &cluster.files {
            let node = graph.get_node(file_path).expect("node must exist in graph");
            let precompiled = served.remove(file_path);
            let key = cache
                .filter(|_| precompiled.is_none())
                .map(|cache| file_check_key(cache.keys(), graph, &abis, file_path));
            let cached = match (cache, key.as_ref(), &mut library) {
                (Some(cache), Some(key), Some(library)) if node.is_library() => {
                    library.body(cache, key, FileSummary::decode)
                }
                (Some(cache), Some(key), _) => cache.read_check(key),
                _ => None,
            };

            let (outcome, summary) = match (precompiled, cached) {
                (Some((_, summary)), _) => (CacheOutcome::Precompiled, summary),
                (None, Some(summary)) => (CacheOutcome::Reused, summary),
                (None, None) => {
                    let file = elaborate_and_summarize(graph, &abis, file_path)?;
                    if let Some((cache, key)) = cache.zip(key.as_ref()) {
                        record_file(&file, cache, key);
                        if let (Some(library), true) = (&mut library, node.is_library()) {
                            library.add(*key, file.summary.encode());
                        }
                    }
                    (CacheOutcome::Checked, file.summary)
                }
            };
            summaries.push(summary);

            let abi = abis.get(file_path).expect("abi must exist");
            let package_str = if node.package.is_empty() {
                "<root>".to_string()
            } else {
                node.package.join(".")
            };

            let checked = CheckedFile {
                path: file_path.clone(),
                package: package_str,
                exported_symbols: abi.symbols.len(),
                abi_hash: abi.abi_hash_hex(),
                cache: outcome,
            };
            if node.is_library() {
                library_files.push(checked);
            } else {
                checked_files.push(checked);
            }
        }
    }

    if let (Some(library), Some(cache)) = (library, cache) {
        library.record(cache);
    }

    let planned = prism_codegen::plan_instances(&summaries.iter().collect::<Vec<_>>())
        .map_err(|errors| instance_errors(graph, errors))?;
    let instances = instance_outcomes(
        cache.filter(|_| options.explain_cache),
        &definitions,
        &planned,
    )?;

    Ok(CheckReport {
        workspace_root: graph.workspace_root.clone(),
        total_files: checked_files.len(),
        checked_files,
        library_files,
        instances,
    })
}

/// What names a program to the build cache's library entries (R2 of `explicit-file-imports`):
/// its workspace root and its workspace files that no other workspace file imports, the
/// entries it was given. A program keeps one library entry of each kind whatever library
/// files it reaches; this names the slot, never what the slot must hold.
pub(crate) fn program_identity(graph: &DependencyGraph) -> String {
    let imported: HashSet<&PathBuf> = graph
        .nodes
        .values()
        .filter(|node| !node.is_library())
        .flat_map(|node| &node.direct_imports)
        .collect();
    let mut entries: Vec<String> = graph
        .nodes
        .iter()
        .filter(|(path, node)| !node.is_library() && !imported.contains(path))
        .map(|(path, _)| path.to_string_lossy().into_owned())
        .collect();
    entries.sort();
    let root = std::path::absolute(&graph.workspace_root).unwrap_or(graph.workspace_root.clone());
    format!("{}\n{}", root.display(), entries.join("\n"))
}

/// The key of the check entry of the file at `file_path`: its module path, its source and its
/// direct imports' ABI hashes, which cover no body (D3 of `instance-cache`), then for a
/// workspace file the member modules' (D14 of `explicit-library`). A library module is keyed
/// by the same inputs, so its entries are shared by every workspace.
pub(crate) fn file_check_key(
    keys: &crate::cache::CacheKeys,
    graph: &DependencyGraph,
    abis: &HashMap<PathBuf, FileAbi>,
    file_path: &Path,
) -> ContentHash {
    let node = graph.get_node(file_path).expect("node must exist in graph");
    // A Rust module gives the hashes of its items whose names the file's text contains, so that
    // a Rust edit rechecks only the files that name what changed (D3 of `rust-packages`); the
    // identifiers are read only for a file that imports one.
    let mut identifiers = None;
    let import_hashes: Vec<ContentHash> = node
        .imports_with_member_modules()
        .filter_map(|dep| match graph.get_node(dep) {
            Some(module) if module.is_rust_module() => {
                let names =
                    identifiers.get_or_insert_with(|| prism_bindings::identifiers(&node.source));
                Some(rust_module_hash(&module.rust_items, names))
            }
            _ => abis.get(dep).map(|abi| abi.abi_hash),
        })
        .collect();
    keys.check_key(&module_path(node), &node.source, &import_hashes)
}

/// The hash a Rust module whose items are `items` contributes to the key of a file whose text
/// holds the identifiers `names`: the hashes of the items it names, in order.
fn rust_module_hash(
    items: &[(String, [u8; 32])],
    names: &std::collections::HashSet<&str>,
) -> ContentHash {
    let mut hasher = prism_abi::DeterministicHasher::new();
    hasher.write_str("prism-rust-module");
    for (name, hash) in items {
        if names.contains(name.as_str()) {
            hasher.write_str(name);
            hasher.write_hash(&ContentHash(*hash));
        }
    }
    hasher.finish()
}

/// Writes the record entries of `file`, then its check entry `key` with its summary (D14 of
/// `instance-cache`: each entry is true whatever another file of the run does).
pub(crate) fn record_file(file: &ElaboratedFile, cache: &BuildCache, key: &ContentHash) {
    for (generic, encoding) in file.summary.generics.iter().zip(&file.encodings) {
        cache.write_record(&ContentHash(generic.record_hash), encoding);
    }
    cache.write_check(key, &file.summary);
}

/// The errors of a program's instances, each in the file of its generic's module, grouped by
/// file in the order the program's files are checked.
pub(crate) fn instance_errors(
    graph: &DependencyGraph,
    errors: Vec<InstanceError>,
) -> WorkspaceError {
    let mut grouped: Vec<WorkspaceError> = Vec::new();
    for cluster in graph.topological_order() {
        for path in &cluster.files {
            let node = graph.get_node(path).expect("node must exist in graph");
            let module = module_path(node);
            let in_file: Vec<prism_codegen::CodegenError> = errors
                .iter()
                .filter(|error| error.module == module)
                .map(|error| error.error.clone())
                .collect();
            if !in_file.is_empty() {
                grouped.push(WorkspaceError::Codegen {
                    path: path.clone(),
                    source: source_of(graph, path),
                    errors: in_file,
                });
            }
        }
    }
    if grouped.len() == 1 {
        grouped.remove(0)
    } else {
        WorkspaceError::Several(grouped)
    }
}

/// The instances `planned`, each with whether `cache` holds its code: one lookup of a code
/// entry's header per instance, done only when `cache` is given (`--explain-cache`).
fn instance_outcomes(
    cache: Option<&BuildCache>,
    definitions: &ProgramDefinitions,
    planned: &[PlannedInstance],
) -> Result<Vec<InstanceOutcome>, WorkspaceError> {
    let target = match cache {
        Some(_) => Some(prism_codegen::isa::target_identity().map_err(WorkspaceError::Backend)?),
        None => None,
    };
    let mut hasher = DefinitionsHasher::new(definitions);
    Ok(planned
        .iter()
        .map(|instance| InstanceOutcome {
            instance: planned_display(instance),
            reused: cache.zip(target.as_deref()).is_some_and(|(cache, target)| {
                let key = instance_code_key(cache.keys(), instance, &mut hasher, target);
                cache.has_code(EntryKind::Instance, &key)
            }),
        })
        .collect())
}

/// The text `--explain-cache` prints (the `build-cache` spec): `Cache: <directory>` or
/// `Cache: off`, then each file in check order, library modules first, as `checked`, `reused`
/// or `compiled` under its path relative to `workspace_root` with `/` separators, a library
/// module under its key (`prism/core.prism`), then the program's instances once, in symbol
/// order, as `instantiate <instance>` or `reused instance <instance>` (D10 of
/// `instance-cache`). A library module's key is relative; a workspace file's path never is.
pub fn explain_cache(
    directory: Option<&Path>,
    workspace_root: &Path,
    files: &[(&Path, CacheOutcome)],
    instances: &[InstanceOutcome],
) -> String {
    let (library, workspace): (Vec<_>, Vec<_>) =
        files.iter().partition(|(path, _)| path.is_relative());
    let files: Vec<&(&Path, CacheOutcome)> = library.into_iter().chain(workspace).collect();
    let mut text = match directory {
        Some(directory) => format!("Cache: {}\n", directory.display()),
        None => "Cache: off\n".to_string(),
    };
    let root = match workspace_root.as_os_str().is_empty() {
        true => Path::new("."),
        false => workspace_root,
    };
    let root = root.canonicalize().ok();
    for (path, outcome) in files {
        let canonical = path
            .is_absolute()
            .then(|| path.canonicalize().ok())
            .flatten();
        let relative = root
            .as_ref()
            .zip(canonical.as_ref())
            .and_then(|(root, path)| path.strip_prefix(root).ok())
            .unwrap_or(path);
        let shown: Vec<String> = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let outcome = match outcome {
            CacheOutcome::Checked => "checked",
            CacheOutcome::Reused => "reused",
            CacheOutcome::Compiled => "compiled",
            CacheOutcome::Precompiled => "precompiled",
        };
        text.push_str(&format!("  {} {}\n", outcome, shown.join("/")));
    }
    for instance in instances {
        let outcome = if instance.reused {
            "reused instance"
        } else {
            "instantiate"
        };
        text.push_str(&format!("  {} {}\n", outcome, instance.instance));
    }
    text
}

/// The typed tree of one file, as `prism dump-typed-tree` prints it.
#[derive(Debug)]
pub struct TypedTreeDump {
    /// The tree's text (`TypedFile::dump`).
    pub text: String,
    /// The file's type errors, if it has any.
    pub type_errors: Option<WorkspaceError>,
    /// The tree itself.
    pub tree: TypedFile,
}

/// Builds the typed tree of the entry file `entry`: runs Phase 1 over its import graph, then
/// Phase 2 for the entry only, so the bodies of its dependencies (and their errors) cannot
/// affect it (D15 of `typed-tree`). Resolve, parse and ABI errors are returned as by
/// [`check_file`], with no tree; type errors come with the tree.
pub fn dump_typed_tree(entry: &Path) -> Result<TypedTreeDump, WorkspaceError> {
    let (tree, type_errors) = typecheck_entry(entry)?;
    Ok(TypedTreeDump {
        text: tree.dump(),
        type_errors,
        tree,
    })
}

/// Phase 1 over the import graph of the entry file `entry`, then Phase 2 for the entry only:
/// its typed tree, and its type errors if it has any. Resolve, parse and ABI errors are
/// returned as by [`check_file`].
fn typecheck_entry(entry: &Path) -> Result<(TypedFile, Option<WorkspaceError>), WorkspaceError> {
    validate_entry_file(entry)?;
    let graph = DependencyGraph::from_entry(entry)?;
    assert_workspace_boundary(&graph)?;
    let (abis, _) = extract_abis(&graph)?;
    let canonical_entry = entry.canonicalize().map_err(|e| WorkspaceError::Io {
        path: entry.to_path_buf(),
        message: e.to_string(),
    })?;
    let entry_path = graph
        .nodes
        .keys()
        .find(|path| path.canonicalize().ok().as_ref() == Some(&canonical_entry))
        .cloned()
        .ok_or_else(|| WorkspaceError::Io {
            path: entry.to_path_buf(),
            message: "the entry file is not in its own dependency graph".to_string(),
        })?;
    let (tree, errors) = typecheck_file(&graph, &abis, &entry_path);
    let type_errors = (!errors.is_empty()).then(|| WorkspaceError::Type {
        path: entry_path.clone(),
        source: source_of(&graph, &entry_path),
        errors,
    });
    Ok((tree, type_errors))
}

/// The typed tree and the MIR of the library module `module` (`prism/test`) in the program of
/// the entry file `entry`, built with `library` as the bundled library: what the fixtures of
/// injected library modules snapshot (D13 of `standard-library`). The MIR is `None` when the
/// module has type errors, which come with the tree.
pub fn dump_library_module(
    entry: &Path,
    library: &Library,
    module: &str,
) -> Result<(TypedTreeDump, Option<MirDump>), WorkspaceError> {
    validate_entry_file(entry)?;
    let graph = DependencyGraph::from_entries_with_library(&[entry], library)?;
    assert_workspace_boundary(&graph)?;
    let (abis, _) = extract_abis(&graph)?;
    let key = prism_resolver::library_key(module);
    if graph.get_node(&key).is_none() {
        return Err(WorkspaceError::InvalidTarget(format!(
            "the program of '{}' does not reach the library module '{}'",
            entry.display(),
            module
        )));
    }
    let (tree, errors) = typecheck_file(&graph, &abis, &key);
    let type_errors = (!errors.is_empty()).then(|| WorkspaceError::Type {
        path: key.clone(),
        source: source_of(&graph, &key),
        errors,
    });
    let mir = type_errors.is_none().then(|| {
        let mir = prism_mir::lower_file(&tree);
        MirDump {
            text: mir.dump(),
            mir,
        }
    });
    Ok((
        TypedTreeDump {
            text: tree.dump(),
            type_errors,
            tree,
        },
        mir,
    ))
}

/// The Phase 1 ABIs of the modules `modules` of the bundled library (`prism/compose/ui`), as
/// a program importing them sees them: for the compile-time benchmark, which checks generated
/// programs that import library modules against them.
pub fn library_abis(modules: &[&str]) -> Result<Vec<prism_abi::FileAbi>, WorkspaceError> {
    let graph = DependencyGraph::from_library(Library::bundled())?;
    let (abis, _) = extract_abis(&graph)?;
    Ok(modules
        .iter()
        .filter_map(|module| abis.get(&prism_resolver::library_key(module)).cloned())
        .collect())
}

/// The composed MIR of the library module `module` of `library`, reached from the workspace
/// entry `entry`, as `prism dump-mir --composed` prints a workspace file's: for the library
/// cases of the fixtures (D13 of `standard-library`).
pub fn dump_library_module_composed(
    entry: &Path,
    library: &Library,
    module: &str,
) -> Result<MirDump, WorkspaceError> {
    validate_entry_file(entry)?;
    let graph = DependencyGraph::from_entries_with_library(&[entry], library)?;
    assert_workspace_boundary(&graph)?;
    let (abis, _) = extract_abis(&graph)?;
    let key = prism_resolver::library_key(module);
    // The file's MIR through the borrow checker and the compose transform.
    let composed = elaborate_file(&graph, &abis, &key)?;
    Ok(MirDump {
        text: composed.dump(),
        mir: composed,
    })
}

/// The MIR of one file, as `prism dump-mir` prints it.
#[derive(Debug)]
pub struct MirDump {
    /// The MIR's text (`MirFile::dump`).
    pub text: String,
    /// The MIR itself.
    pub mir: MirFile,
}

/// Builds the MIR of the entry file `entry`, checked against the ABIs of its direct imports as
/// by [`dump_typed_tree`] (D15 of `mir-lowering`). A file with type errors is not lowered: its
/// errors are returned instead (D1).
pub fn dump_mir(entry: &Path) -> Result<MirDump, WorkspaceError> {
    let (tree, type_errors) = typecheck_entry(entry)?;
    if let Some(errors) = type_errors {
        return Err(errors);
    }
    let mir = prism_mir::lower_file(&tree);
    Ok(MirDump {
        text: mir.dump(),
        mir,
    })
}

/// Builds the elaborated MIR of the entry file `entry`, as `prism dump-mir --elaborated` prints
/// it: the MIR of [`dump_mir`], borrow-checked, with its drops elaborated. A file with borrow
/// errors has no elaborated MIR: its errors are returned instead (D1 of `borrowck-moves`). Only
/// the entry is borrow-checked, from its own MIR.
pub fn dump_elaborated_mir(entry: &Path) -> Result<MirDump, WorkspaceError> {
    let (_, elaborated) = elaborate_entry(entry)?;
    Ok(MirDump {
        text: elaborated.dump(),
        mir: elaborated,
    })
}

/// Builds the composed MIR of the entry file `entry`, as `prism dump-mir --composed` prints it:
/// the MIR of [`dump_elaborated_mir`] through the compose transform (D19 of
/// `compose-transform`).
pub fn dump_composed_mir(entry: &Path) -> Result<MirDump, WorkspaceError> {
    let (_, composed) = compose_entry(entry)?;
    Ok(MirDump {
        text: composed.dump(),
        mir: composed,
    })
}

/// The counted MIR of the entry file `entry` (`prism dump-mir --counted`, D2 of
/// `count-optimizer`): its composed MIR through the count pass in the run's counting mode,
/// every compiled body as the backend lowers it.
pub fn dump_counted_mir(entry: &Path) -> Result<MirDump, WorkspaceError> {
    dump_counted_mir_in(entry, prism_mir::counts::run_mode())
}

/// [`dump_counted_mir`] in the counting mode `mode`: the naive mode is the reference the
/// removals are checked against (D4 of `count-optimizer`).
pub fn dump_counted_mir_in(
    entry: &Path,
    mode: &prism_mir::counts::Mode,
) -> Result<MirDump, WorkspaceError> {
    let (_, composed) = compose_entry(entry)?;
    let counted =
        prism_mir::counts::count_file(&composed, mode, &prism_mir::counts::Decisions::default());
    Ok(MirDump {
        text: counted.dump(),
        mir: counted,
    })
}

/// The typed tree of the entry file `entry` and its composed MIR, or its errors of any stage.
pub(crate) fn compose_entry(entry: &Path) -> Result<(TypedFile, MirFile), WorkspaceError> {
    let (tree, elaborated) = elaborate_entry(entry)?;
    let composed = prism_compose_transform::compose_file(elaborated);
    Ok((tree, composed))
}

/// The typed tree of the entry file `entry` and its elaborated MIR, as [`dump_elaborated_mir`]
/// builds it, or its errors of any stage.
pub(crate) fn elaborate_entry(entry: &Path) -> Result<(TypedFile, MirFile), WorkspaceError> {
    let (tree, type_errors) = typecheck_entry(entry)?;
    if let Some(errors) = type_errors {
        return Err(errors);
    }
    let mir = prism_mir::lower_file(&tree);
    match prism_borrowck::check_file(&mir) {
        Ok(elaborated) => Ok((tree, elaborated)),
        Err(errors) => {
            let path = entry.to_path_buf();
            let source = fs::read_to_string(entry).unwrap_or_default();
            Err(WorkspaceError::Borrow {
                path,
                source,
                errors,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn create_temp_dir(test_name: &str) -> PathBuf {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("prism_test_{}_{}", test_name, ts));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn test_check_single_file_success() {
        let temp = create_temp_dir("single_file");
        let file = temp.join("main.prism");
        fs::write(&file, "fun main(): Int = 42\n").unwrap();

        let report = check_file(&file).unwrap();
        assert_eq!(report.total_files, 1);
        assert_eq!(report.checked_files[0].path, file);
        assert_eq!(report.checked_files[0].package, "<root>");

        fs::remove_dir_all(&temp).ok();
    }

    #[test]
    fn test_check_file_with_sibling_import() {
        let temp = create_temp_dir("sibling_import");
        let pkg_dir = temp.join("core");
        fs::create_dir_all(&pkg_dir).unwrap();

        let math = pkg_dir.join("math.prism");
        fs::write(
            &math,
            "package core\npublic fun square(x: Int): Int = x * x\n",
        )
        .unwrap();

        let main = pkg_dir.join("main.prism");
        fs::write(
            &main,
            "package core\nimport math\nfun run(): Int = square(5)\n",
        )
        .unwrap();

        let report = check_file(&main).unwrap();
        assert_eq!(report.total_files, 2);
        // Math must precede main in topological order
        assert_eq!(report.checked_files[0].path, math);
        assert_eq!(report.checked_files[1].path, main);

        fs::remove_dir_all(&temp).ok();
    }

    #[test]
    fn test_check_file_import_directed_isolation() {
        let temp = create_temp_dir("import_isolation");
        let pkg_dir = temp.join("pkg");
        fs::create_dir_all(&pkg_dir).unwrap();

        let main = pkg_dir.join("main.prism");
        fs::write(&main, "package pkg\nfun main(): Int = 0\n").unwrap();

        // Sibling file that has a syntax error and is NOT imported
        let draft = pkg_dir.join("draft.prism");
        fs::write(&draft, "THIS IS TOTAL INVALID SYNTAX !!!@@@\n").unwrap();

        // check_file(main) must succeed because draft is unimported
        let report = check_file(&main).unwrap();
        assert_eq!(report.total_files, 1);
        assert_eq!(report.checked_files[0].path, main);

        fs::remove_dir_all(&temp).ok();
    }

    #[test]
    fn test_check_file_missing_import_error() {
        let temp = create_temp_dir("missing_import");
        let main = temp.join("main.prism");
        fs::write(&main, "import nonexistent\nfun main(): Int = 0\n").unwrap();

        let err = check_file(&main).unwrap_err();
        match err {
            WorkspaceError::Resolve(ResolveError::FileNotFound { import_path, .. }) => {
                assert_eq!(import_path, "nonexistent");
            }
            other => panic!("expected FileNotFound error, got {:?}", other),
        }

        fs::remove_dir_all(&temp).ok();
    }

    #[test]
    fn test_check_file_mutual_recursion_succeeds() {
        let temp = create_temp_dir("mutual_recursion");
        let pkg_dir = temp.join("p");
        fs::create_dir_all(&pkg_dir).unwrap();

        let a = pkg_dir.join("a.prism");
        let b = pkg_dir.join("b.prism");

        fs::write(&a, "package p\nimport b\npublic fun fa(): Int = 1\n").unwrap();
        fs::write(&b, "package p\nimport a\npublic fun fb(): Int = 2\n").unwrap();

        let report = check_file(&a).unwrap();
        assert_eq!(report.total_files, 2);

        fs::remove_dir_all(&temp).ok();
    }

    #[test]
    fn test_symlink_workspace_boundary_rejected() {
        let temp = create_temp_dir("symlink_escape");
        let outside = create_temp_dir("outside");
        let secret = outside.join("secret.prism");
        fs::write(&secret, "package pkg\npublic fun secret(): Int = 42\n").unwrap();

        let pkg_dir = temp.join("pkg");
        fs::create_dir_all(&pkg_dir).unwrap();
        let link = pkg_dir.join("escaped.prism");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&secret, &link).unwrap();

        #[cfg(unix)]
        {
            let err = check_file(&link).unwrap_err();
            match err {
                WorkspaceError::Resolve(ResolveError::WorkspaceBoundaryViolation { .. }) => {}
                other => panic!("expected WorkspaceBoundaryViolation, got {:?}", other),
            }
        }

        fs::remove_dir_all(&temp).ok();
        fs::remove_dir_all(&outside).ok();
    }

    #[test]
    fn test_check_directory_homogeneity() {
        let temp = create_temp_dir("dir_homogeneity");
        let pkg_dir = temp.join("ui");
        fs::create_dir_all(&pkg_dir).unwrap();

        let f1 = pkg_dir.join("view1.prism");
        let f2 = pkg_dir.join("view2.prism");

        fs::write(&f1, "package ui\nfun v1(): Int = 1\n").unwrap();
        fs::write(&f2, "package conflicting\nfun v2(): Int = 2\n").unwrap();

        let err = check_directory(&pkg_dir).unwrap_err();
        match err {
            WorkspaceError::Resolve(ResolveError::PackageHeterogeneity {
                declared_package,
                expected_package,
                ..
            }) => {
                assert_eq!(declared_package, "conflicting");
                assert_eq!(expected_package, "ui");
            }
            other => panic!("expected PackageHeterogeneity, got {:?}", other),
        }

        fs::remove_dir_all(&temp).ok();
    }

    #[test]
    fn test_check_directory_recursive_multi_package() {
        let temp = create_temp_dir("multi_package");
        let core = temp.join("core");
        let app = temp.join("app");
        fs::create_dir_all(&core).unwrap();
        fs::create_dir_all(&app).unwrap();

        let math = core.join("math.prism");
        fs::write(
            &math,
            "package core\npublic fun add(a: Int, b: Int): Int = a + b\n",
        )
        .unwrap();

        let main = app.join("main.prism");
        fs::write(
            &main,
            "package app\nimport /core/math\nfun run(): Int = add(1, 2)\n",
        )
        .unwrap();

        let report = check_directory(&temp).unwrap();
        assert_eq!(report.total_files, 2);
        // core/math must precede app/main
        assert_eq!(report.checked_files[0].path, math);
        assert_eq!(report.checked_files[1].path, main);

        fs::remove_dir_all(&temp).ok();
    }

    /// D13 of `instance-cache`: the program-wide table built from Phase 1a definitions agrees
    /// with every elaborated file's table on every type both hold, field by field and in order,
    /// library classes included; a class's own file is the one exception, which holds every
    /// property the program's view gives (D18 of `classes`).
    #[test]
    fn the_program_table_agrees_with_every_file_table() {
        let temp = create_temp_dir("program_table");
        fs::create_dir_all(temp.join("lib")).unwrap();
        fs::create_dir_all(temp.join("app")).unwrap();
        fs::write(
            temp.join("lib/shapes.prism"),
            "package lib\nstruct Secret : Copy { val k: Int }\n\
             public struct Pair<A, B>(val a: A, val b: B)\n\
             public enum Shape<T> : Clone { Dot, Point(T, Int) }\n\
             public struct Holder : Copy { val s: Secret, val n: Int }\n\
             public fun holder(): Holder = Holder(Secret(1), 2)\n\
             public class Account(public var zeta: Int, private val hidden: Int) {\n\
             public val alpha: String = \"a\"\n}\n",
        )
        .unwrap();
        fs::write(
            temp.join("app/main.prism"),
            "package app\nimport /lib/shapes\nimport /prism/core\nstruct Thing(val p: Pair<Int, String>, val c: Chain)\n\
             enum Chain { End, Link(Int, Heap<Chain>) }\n\
             fun main() { val s: Shape<Int> = Shape.Dot; println(holder().n); println(Account(1, 2).zeta) }\n",
        )
        .unwrap();
        let graph = DependencyGraph::from_entry(&temp.join("app/main.prism")).unwrap();
        let (abis, definitions) = extract_abis(&graph).unwrap();
        let program = crate::plan::program_types(&definitions);
        let mut compared = 0;
        let (mut own_views, mut library_classes) = (0, 0);
        for path in graph.nodes.keys() {
            let mir = elaborate_file(&graph, &abis, path).unwrap();
            for id in mir.types.ids() {
                if let (Some(file), Some(whole)) =
                    (mir.types.definition(id), program.definition(id))
                {
                    let declared_here = mir.types.class(id).is_some_and(|class| !class.imported);
                    if declared_here {
                        // A class's own file sees every stored property in declaration order,
                        // private ones included, and lays the class out alone (D-016); the
                        // program's table, like every importer, sees what its ABI entry gives,
                        // in the entry's order (D18 of `classes`). No body is lowered against a
                        // view it was not built with (`TypeTable::extend_keeping_from`), so each
                        // property the program's view gives is one of the own view's.
                        let (
                            prism_typed_tree::TypeDef::Struct { fields: own, .. },
                            prism_typed_tree::TypeDef::Struct { fields: seen, .. },
                        ) = (file, whole)
                        else {
                            panic!("{}::{} is a class of no contents", id.module, id.name);
                        };
                        for field in seen {
                            assert!(
                                own.contains(field),
                                "{}::{}: {:?}",
                                id.module,
                                id.name,
                                field
                            );
                        }
                        own_views += 1;
                    } else {
                        assert_eq!(file, whole, "{}::{}", id.module, id.name);
                    }
                    if mir.types.is_class(id) && id.module.starts_with("prism/") {
                        library_classes += 1;
                    }
                    compared += 1;
                }
                if let Some(marker) = mir.types.marker_entry(id) {
                    assert_eq!(program.marker_entry(id), Some(marker), "{}", id.name);
                }
            }
        }
        assert!(compared >= 6, "{}", compared);
        // `Account` in its own file, and the library's classes the collections bring (an enum
        // makes a file read them: its `entries` are a `List`), `ArrayList` among them.
        assert!(own_views >= 2, "{}", own_views);
        assert!(library_classes >= 2, "{}", library_classes);
        fs::remove_dir_all(&temp).ok();
    }

    /// build-cache: "Cache Keys Cover Exactly the Compilation Inputs": a workspace file's key
    /// covers the member files' ABI hashes after its imports', and a library file's key its
    /// own inputs only (D3 of `standard-library`, D14 of `explicit-library`). A helper's file
    /// (`/prism/collections/map`) is no member file (D5 of `explicit-file-imports`), so it is
    /// no input of a file that does not import it.
    #[test]
    fn keys_cover_the_member_modules() {
        let temp = create_temp_dir("member_keys");
        let main = temp.join("main.prism");
        fs::write(&main, "fun main() {}\n").unwrap();
        let keys = crate::cache::CacheKeys::in_process();
        let key_of = |library: &Library, path: &Path| {
            let graph = DependencyGraph::from_entries_with_library(&[&main], library).unwrap();
            let (abis, _) = extract_abis(&graph).unwrap();
            file_check_key(&keys, &graph, &abis, path)
        };
        let bundled = Library::bundled();
        let grown = |module: &str, addition: &str| {
            let source = &bundled.module(module).unwrap().source;
            Library::with_modules(vec![(
                module.to_string(),
                format!("{}\n{}", source, addition),
            )])
        };
        // A new public member changes the ABI hash of its member file, and so the key of
        // every workspace file that reads it and of the file itself: every workspace file
        // reads the members of the built-in types, and the collection interfaces' files only
        // when it can name one of them.
        let naming = temp.join("naming.prism");
        fs::write(&naming, "fun main() {}\nfun f(xs: MutableList<Int>) {}\n").unwrap();
        let key_of_naming = |library: &Library| {
            let graph = DependencyGraph::from_entries_with_library(&[&naming], library).unwrap();
            let (abis, _) = extract_abis(&graph).unwrap();
            file_check_key(&keys, &graph, &abis, &naming)
        };
        for member in prism_library::MEMBER_MODULES {
            let grown_member = grown(member, "// Nothing.\npublic fun Int.nothing(): Unit {}\n");
            let read_by_every_file = prism_library::MEMBERS_OF_BUILT_IN_TYPES.contains(member);
            assert_eq!(
                key_of(bundled, &main) != key_of(&grown_member, &main),
                read_by_every_file,
                "{}",
                member
            );
            assert_ne!(
                key_of_naming(bundled),
                key_of_naming(&grown_member),
                "{}",
                member
            );
            let file = PathBuf::from(format!("{}.prism", member));
            let key_of_file = |library: &Library| {
                let graph =
                    DependencyGraph::from_entries_with_library(&[&naming], library).unwrap();
                let (abis, _) = extract_abis(&graph).unwrap();
                file_check_key(&keys, &graph, &abis, &file)
            };
            assert_ne!(
                key_of_file(bundled),
                key_of_file(&grown_member),
                "{}",
                member
            );
        }
        // A new declaration of a file the program does not import changes nothing for it:
        // neither a helper's file nor `/prism/core`, which holds `println` alone.
        for module in ["prism/collections/map", "prism/core"] {
            let grown_file = grown(module, "// Nothing.\npublic fun nothing(): Unit {}\n");
            assert_eq!(
                key_of(bundled, &main),
                key_of(&grown_file, &main),
                "{}",
                module
            );
        }
        fs::remove_dir_all(&temp).ok();
    }

    /// system-invariants: "Zero Mandatory Build Files and Zero Marker Files": a program that
    /// names no collection reads none of the collection interfaces' declaration files (the
    /// owner's decision of 2026-11-16 in `kotlin-collections`), and one whose text names one
    /// reads all six.
    #[test]
    fn the_collection_files_are_read_by_a_file_that_names_one() {
        let temp = create_temp_dir("collection_files");
        let printing = temp.join("printing.prism");
        fs::write(&printing, "import /prism/core\nfun main() { println(1) }\n").unwrap();
        let naming = temp.join("naming.prism");
        fs::write(&naming, "fun main() {}\nfun f(s: Set<Int>): Int = s.size\n").unwrap();
        let library = Library::bundled();
        let read = |entry: &Path| -> Vec<String> {
            let graph = DependencyGraph::from_entries_with_library(&[entry], library).unwrap();
            let mut modules: Vec<String> = graph
                .nodes
                .values()
                .filter(|node| node.is_library())
                .map(|node| node.path.to_string_lossy().to_string())
                .filter(|path| path.contains("collections/"))
                .collect();
            modules.sort();
            modules
        };
        // Since the flag day of `kotlin-collections` a program that names no collection reads
        // none of the collections' files, `list` included.
        assert!(read(&printing).is_empty(), "{:?}", read(&printing));
        let named = read(&naming);
        for module in prism_library::NAME_MODULES {
            assert!(
                named.contains(&format!("{}.prism", module)),
                "{} in {:?}",
                module,
                named
            );
        }
        fs::remove_dir_all(&temp).ok();
    }

    #[test]
    fn test_cached_report_matches_uncached_report() {
        let temp = create_temp_dir("cached_report");
        let lib = temp.join("lib");
        let app = temp.join("app");
        fs::create_dir_all(&lib).unwrap();
        fs::create_dir_all(&app).unwrap();
        fs::write(
            lib.join("box.prism"),
            "package lib\npublic fun <T> keep(x: T): T = x\n",
        )
        .unwrap();
        fs::write(
            app.join("main.prism"),
            "package app\nimport /lib/box\nfun f(): Int = keep(1)\n",
        )
        .unwrap();
        let options = CheckOptions {
            cache: Some(BuildCache::open(
                temp.join(".cache"),
                crate::cache::identity_of("test", &ContentHash([5; 32])),
            )),
            explain_cache: true,
            ..CheckOptions::default()
        };

        let uncached = check_path(&temp).unwrap();
        let cold = check_path_with(&temp, &options).unwrap();
        let warm = check_path_with(&temp, &options).unwrap();
        assert_eq!(uncached, cold);
        for file in &uncached.checked_files {
            assert_eq!(file.cache, CacheOutcome::Checked);
        }
        assert_eq!(
            uncached.instances,
            [InstanceOutcome {
                instance: "lib/box::keep<Int>".to_string(),
                reused: false,
            }]
        );

        // No run generated the instance's code, so it stays one to instantiate.
        let mut expected = uncached.clone();
        for file in expected
            .checked_files
            .iter_mut()
            .chain(&mut expected.library_files)
        {
            // A library file the precompiled library serves stays so with a cache.
            if file.cache != CacheOutcome::Precompiled {
                file.cache = CacheOutcome::Reused;
            }
        }
        assert_eq!(warm, expected);
        assert_eq!(uncached.total_files, 2, "library modules are not counted");

        // An injected library module, imported by the program, is checked and reused like the
        // others (D13 of `standard-library`).
        fs::write(
            app.join("main.prism"),
            "package app\nimport /lib/box\nimport /prism/test\nfun f(): Int = keep(seven())\n",
        )
        .unwrap();
        let options = CheckOptions {
            library: Arc::new(Library::with_modules(vec![(
                "prism/test".to_string(),
                "package prism\npublic fun seven(): Int = 7\n".to_string(),
            )])),
            ..options
        };
        let uncached = check_path_with(
            &temp,
            &CheckOptions {
                cache: None,
                explain_cache: true,
                library: Arc::clone(&options.library),
                library_image: options.library_image,
            },
        )
        .unwrap();
        let cold = check_path_with(&temp, &options).unwrap();
        let warm = check_path_with(&temp, &options).unwrap();
        // The cache already holds the entries of the files the edit left unchanged.
        let outcomes_cleared = |report: &CheckReport| {
            let mut report = report.clone();
            for file in report
                .checked_files
                .iter_mut()
                .chain(&mut report.library_files)
            {
                file.cache = CacheOutcome::Checked;
            }
            report
        };
        assert_eq!(outcomes_cleared(&uncached), outcomes_cleared(&cold));
        assert!(cold
            .library_files
            .iter()
            .any(|file| file.path == Path::new("prism/test.prism")
                && file.cache == CacheOutcome::Checked));
        assert!(uncached
            .library_files
            .iter()
            .any(|file| file.path == Path::new("prism/test.prism")));
        assert!(warm
            .library_files
            .iter()
            .chain(&warm.checked_files)
            .all(|file| matches!(file.cache, CacheOutcome::Reused | CacheOutcome::Precompiled)));
        // The injected module differs from the precompiled library, which serves no file named
        // so: it is checked and reused from the cache (D6 of `precompiled-library`).
        assert!(warm
            .library_files
            .iter()
            .any(|file| file.path == Path::new("prism/test.prism")
                && file.cache == CacheOutcome::Reused));

        fs::remove_dir_all(&temp).ok();
    }
}
