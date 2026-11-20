//! Phase 1 of a program and Phase 2 of a file: the per-file pipeline that `prism check`, `prism
//! run`, watch sessions and the precompiled library's builder share (D12 of
//! `precompiled-library`).

use crate::definitions::ProgramDefinitions;
use crate::image::{LibraryImage, PrecompiledPhaseOne};
use crate::WorkspaceError;
use prism_abi::{
    declared_types, type_definitions, AbiTypeDefinition, ContentHash, FileAbi, NominalHeader,
};
use prism_ast::{Declaration, SourceFile};
use prism_library::Library;
use prism_mir::{FileSummary, GenericRecord, MirFile};
use prism_resolver::{DependencyGraph, SourceNode};
use prism_typechecker::{MemberScope, TypedFile};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Phase 1 of a program: the ABI of every file, by path, and the member scope built once from
/// the member modules' ABIs, which every workspace file's checker shares (D2 of
/// `explicit-library`).
pub struct ProgramAbis {
    pub files: HashMap<PathBuf, FileAbi>,
    /// `None` when the graph has no workspace file, as the library's own graph.
    pub members: Option<Arc<MemberScope>>,
}

impl std::ops::Deref for ProgramAbis {
    type Target = HashMap<PathBuf, FileAbi>;

    fn deref(&self) -> &Self::Target {
        &self.files
    }
}

/// The module path of a source file: its root-relative path without extension, which is also its
/// root-anchored import path (`a/lib` for `<root>/a/lib.prism`). The package segments are the
/// file's directory relative to the workspace root.
pub fn module_path(node: &SourceNode) -> String {
    // A library module's key is its module path and `.prism` (D2 of `standard-library`).
    if node.is_library() {
        let key = node.path.to_string_lossy();
        return key.strip_suffix(".prism").unwrap_or(&key).to_string();
    }
    let stem = node
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    node.package
        .iter()
        .map(String::as_str)
        .chain(std::iter::once(stem))
        .collect::<Vec<_>>()
        .join("/")
}

/// The source of the file at `path` as `graph` read it, which diagnostics show: under a watch
/// session's overlay it is not what the disk holds (D16 of `hot-reload`).
pub fn source_of(graph: &DependencyGraph, path: &Path) -> String {
    match graph.get_node(path) {
        Some(node) => node.source.clone(),
        None => fs::read_to_string(path).unwrap_or_default(),
    }
}

/// A file that passed Phase 2: its elaborated MIR, its generic records with their encodings,
/// and its summary.
pub struct ElaboratedFile {
    pub mir: MirFile,
    pub records: Vec<GenericRecord>,
    /// The encoding of each record, whose hash is its Monomorphization Hash.
    pub encodings: Vec<Vec<u8>>,
    pub summary: FileSummary,
}

/// Phase 2 of the file at `file_path` ([`elaborate_file`]), then its generic records, their
/// Monomorphization Hashes and its summary, with the `main` the backend accepts. Returns its
/// type or borrow errors instead when it has any.
pub fn elaborate_and_summarize(
    graph: &DependencyGraph,
    abis: &ProgramAbis,
    file_path: &Path,
) -> Result<ElaboratedFile, WorkspaceError> {
    let mir = elaborate_file(graph, abis, file_path)?;
    let records = GenericRecord::of_file(&mir);
    let encodings: Vec<Vec<u8>> = records.iter().map(GenericRecord::encode).collect();
    let hashes: Vec<[u8; 32]> = encodings
        .iter()
        .map(|encoding| ContentHash::of(encoding).0)
        .collect();
    let entry_point = prism_codegen::find_main(&mir).ok();
    let summary = FileSummary::of(&mir, &records, &hashes, entry_point);
    Ok(ElaboratedFile {
        mir,
        records,
        encodings,
        summary,
    })
}

/// The elaborated MIR of the file at `file_path` of `graph`: Phase 2 type-checks it against the
/// ABIs of its direct imports, lowers it to MIR from its typed tree alone (D1 of
/// `mir-lowering`) and borrow-checks that MIR alone, never another file's (D1 of
/// `borrowck-moves`). Returns its type or borrow errors instead when it has any. The summaries
/// of `prism check` and the backend of `prism run` consume it.
pub fn elaborate_file(
    graph: &DependencyGraph,
    abis: &ProgramAbis,
    file_path: &Path,
) -> Result<MirFile, WorkspaceError> {
    let (tree, errors) = typecheck_file(graph, abis, file_path);
    if !errors.is_empty() {
        let source = source_of(graph, file_path);
        return Err(WorkspaceError::Type {
            path: file_path.to_path_buf(),
            source,
            errors,
        });
    }
    let mir = prism_mir::lower_owned_file(tree);
    let elaborated = prism_borrowck::check_file(&mir).map_err(|errors| {
        let source = source_of(graph, file_path);
        WorkspaceError::Borrow {
            path: file_path.to_path_buf(),
            source,
            errors,
        }
    })?;
    // Records, instances and the backend read composed MIR, so `prism check` composes too (D2
    // of `compose-transform`).
    Ok(prism_compose_transform::compose_file(elaborated))
}

/// The headers of the types a file exports: read from its AST, or from the precompiled library.
enum ExportedTypes<'a> {
    Parsed(HashMap<&'a str, NominalHeader>),
    /// Sorted by name.
    Precompiled(Vec<(String, NominalHeader)>),
}

impl ExportedTypes<'_> {
    fn get(&self, name: &str) -> Option<&NominalHeader> {
        match self {
            ExportedTypes::Parsed(types) => types.get(name),
            ExportedTypes::Precompiled(types) => types
                .binary_search_by(|(declared, _)| declared.as_str().cmp(name))
                .ok()
                .map(|index| &types[index].1),
        }
    }
}

/// What Phase 1 takes from `image` for each library file of `graph` (D8 of
/// `precompiled-library`): a file whose entry holds its source, and each of whose imports is
/// itself taken from the image with the ABI hash the entry recorded, so that everything its
/// Phase 1 reads is what it read when the image was built. Files are visited in check order; a
/// file of an import cycle is taken only with the whole cycle. A file not taken is parsed and
/// extracted as without an image.
fn precompiled_phase_one<'g>(
    graph: &'g DependencyGraph,
    image: &LibraryImage,
) -> HashMap<&'g Path, PrecompiledPhaseOne> {
    let mut taken: HashMap<&Path, PrecompiledPhaseOne> = HashMap::new();
    for cluster in graph.topological_order() {
        let members: HashSet<&Path> = cluster.files.iter().map(PathBuf::as_path).collect();
        let mut phase_ones = Vec::with_capacity(cluster.files.len());
        for path in &cluster.files {
            let Some(phase_one) = graph
                .get_node(path)
                .filter(|node| node.is_library())
                .and_then(|node| {
                    let entry = image.entry(&module_path(node))?;
                    if entry.source != node.source.as_bytes()
                        || entry.imports.len() != node.direct_imports.len()
                    {
                        return None;
                    }
                    // Each import outside the cycle was taken with the recorded hash; one
                    // inside it is checked once the whole cycle is decoded.
                    let outside_taken = node.direct_imports.iter().zip(&entry.imports).all(
                        |(import, (_, hash))| {
                            members.contains(import.as_path())
                                || taken
                                    .get(import.as_path())
                                    .is_some_and(|import| import.abi.abi_hash == *hash)
                        },
                    );
                    if !outside_taken {
                        return None;
                    }
                    Some((entry.imports.clone(), entry.phase_one()?))
                })
            else {
                break;
            };
            phase_ones.push((path.as_path(), phase_one));
        }
        if phase_ones.len() != cluster.files.len() {
            continue;
        }
        let hash_of = |import: &Path| {
            phase_ones
                .iter()
                .find(|(path, _)| *path == import)
                .map(|(_, (_, phase_one))| phase_one.abi.abi_hash)
        };
        let cycle_agrees = phase_ones.iter().all(|(path, (imports, _))| {
            let node = graph.get_node(path).expect("node must exist in graph");
            node.direct_imports
                .iter()
                .zip(imports)
                .filter(|(import, _)| members.contains(import.as_path()))
                .all(|(import, (_, hash))| hash_of(import) == Some(*hash))
        });
        if cycle_agrees {
            taken.extend(
                phase_ones
                    .into_iter()
                    .map(|(path, (_, phase_one))| (path, phase_one)),
            );
        }
    }
    taken
}

/// Phase 1: extracts the ABI of every file of `graph` from its AST alone. No body is read.
pub fn extract_abis(
    graph: &DependencyGraph,
) -> Result<(ProgramAbis, ProgramDefinitions), WorkspaceError> {
    extract_abis_with(graph, None)
}

/// [`extract_abis`], taking the Phase 1 of each library file that `image` holds with the same
/// source, and whose imports it takes too, from the image: such a file's syntax tree is never
/// built (D8 of `precompiled-library`). The caller passes the image only when it was built for
/// the process's target.
pub fn extract_abis_with(
    graph: &DependencyGraph,
    image: Option<&LibraryImage>,
) -> Result<(ProgramAbis, ProgramDefinitions), WorkspaceError> {
    // The parts of each file's Phase 1 that the image gives, moved apart.
    let mut precompiled_headers: HashMap<&Path, Vec<(String, NominalHeader)>> = HashMap::new();
    let mut precompiled_definitions: HashMap<&Path, Vec<AbiTypeDefinition>> = HashMap::new();
    let mut precompiled_abis: HashMap<&Path, FileAbi> = HashMap::new();
    if let Some(image) = image {
        for (path, phase_one) in precompiled_phase_one(graph, image) {
            let PrecompiledPhaseOne {
                abi,
                headers,
                definitions,
            } = phase_one;
            precompiled_headers.insert(path, headers);
            precompiled_definitions.insert(path, definitions);
            precompiled_abis.insert(path, abi);
        }
    }
    // Phase 1a: the structs and enums each file exports, with their kinds and markers, read from
    // its AST alone.
    let exported_types: HashMap<&Path, ExportedTypes> = graph
        .nodes
        .iter()
        .map(|(path, node)| {
            let types = match precompiled_headers.remove(path.as_path()) {
                Some(headers) => ExportedTypes::Precompiled(headers),
                None => ExportedTypes::Parsed(declared_types(node.source_file(), true)),
            };
            (path.as_path(), types)
        })
        .collect();

    // The binder of each file: its type names bound to the one direct import that exports them
    // (no library module is an implicit import, D1 of `explicit-library`).
    let bind_from = |imports: &[PathBuf], name: &str| {
        let mut found = imports.iter().filter_map(|dep| {
            let header = exported_types.get(dep.as_path())?.get(name)?;
            Some((header.clone(), module_path(graph.get_node(dep)?)))
        });
        match (found.next(), found.next()) {
            // A name exported by several imports stays unbound; Phase 2 reports `E4012`.
            (Some(binding), None) => Some(Ok(binding)),
            (Some(_), Some(_)) => Some(Err(())),
            _ => None,
        }
    };
    // Below the direct imports, a workspace file's built-in names: the collection interfaces
    // of the declaration member files (D-021), which `member_imports` holds for a workspace
    // file that can name one (`Library::member_modules_for`) and for no library file.
    let is_name_module = |module: &PathBuf| {
        graph.get_node(module).is_some_and(|member| {
            prism_library::NAME_MODULES.contains(&module_path(member).as_str())
        })
    };
    let bind_import = |node: &SourceNode, name: &str| match bind_from(&node.direct_imports, name) {
        Some(binding) => binding.ok(),
        None if !node.is_library() => {
            let name_modules: Vec<PathBuf> = node
                .member_imports
                .iter()
                .filter(|module| is_name_module(module))
                .cloned()
                .collect();
            bind_from(&name_modules, name).and_then(Result::ok)
        }
        None => None,
    };

    // Phase 1a, continued: the definition of every struct and enum of every file, private ones
    // included, bound as Phase 1b binds signature types (D3 of `codegen-aggregates`).
    let mut definitions: ProgramDefinitions = HashMap::new();
    for (path, node) in &graph.nodes {
        let declared = match precompiled_definitions.remove(path.as_path()) {
            Some(declared) => declared,
            None => {
                let bind = |name: &str| bind_import(node, name);
                type_definitions(node.source_file(), &module_path(node), &bind)
            }
        };
        for definition in declared {
            definitions
                .entry((definition.module.clone(), definition.name.clone()))
                .or_insert(definition);
        }
    }
    let definition = |module: &str, name: &str| {
        definitions
            .get(&(module.to_string(), name.to_string()))
            .cloned()
    };

    // Phase 1b: extract each file's ABI, binding the type names in its exported signatures to
    // its own declarations or to the one direct import that exports them, and recording the
    // definitions of the types its exports reach.
    let mut abis: HashMap<PathBuf, FileAbi> = HashMap::new();
    for (file_path, node) in &graph.nodes {
        if let Some(abi) = precompiled_abis.remove(file_path.as_path()) {
            abis.insert(file_path.clone(), abi);
            continue;
        }
        let bind = |name: &str| bind_import(node, name);
        let abi = FileAbi::extract_with_origin(
            node.source_file(),
            &module_path(node),
            &bind,
            &definition,
            node.has_library_forms(),
        )
        .map_err(|err| {
            let source = node.source.clone();
            WorkspaceError::Abi {
                path: file_path.clone(),
                source,
                error: err,
            }
        })?;
        abis.insert(file_path.clone(), abi);
    }
    // The member scope, built once from the member modules' ABIs for every workspace file (D2
    // of `explicit-library`): those every workspace file reads, and the collection interfaces'
    // declaration files when a workspace file reads them, which only such a file ingests.
    let members = graph
        .nodes
        .values()
        .any(|node| !node.is_library())
        .then(|| {
            let modules: Vec<&FileAbi> = graph
                .library
                .member_modules()
                .iter()
                .filter_map(|module| abis.get(&prism_resolver::library_key(module)))
                .collect();
            member_scope(&modules)
        });
    Ok((
        ProgramAbis {
            files: abis,
            members,
        },
        definitions,
    ))
}

/// The member scope of the member files whose ABIs are `modules`: one this process built
/// before for the same ABIs, so that the reloads of a `--watch` session, and the programs one
/// process checks, share it and the tables its checkers install (D26 of
/// `kotlin-collections`); built again when a member file's ABI changes. The scope is built
/// from those ABIs alone, which their hashes identify. The last few are kept, for a process
/// that checks programs against several libraries (the tests).
fn member_scope(modules: &[&FileAbi]) -> Arc<MemberScope> {
    type Key = Vec<(String, prism_abi::ContentHash)>;
    const KEPT: usize = 4;
    static BUILT: std::sync::Mutex<Vec<(Key, Arc<MemberScope>)>> =
        std::sync::Mutex::new(Vec::new());
    let key: Key = modules
        .iter()
        .map(|abi| (abi.module.clone(), abi.abi_hash))
        .collect();
    let mut built = BUILT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, scope)) = built.iter().find(|(built_for, _)| *built_for == key) {
        return Arc::clone(scope);
    }
    let scope = Arc::new(MemberScope::from_abis(modules));
    if built.len() == KEPT {
        built.remove(0);
    }
    built.push((key, Arc::clone(&scope)));
    scope
}

/// Phase 2 of one file: checks the file at `file_path` of `graph` against the ABIs of its direct
/// imports only, never another file's body or typed tree (the deterministic hermetic builds
/// invariant), returning its typed tree and its type errors.
pub fn typecheck_file(
    graph: &DependencyGraph,
    abis: &ProgramAbis,
    file_path: &Path,
) -> (TypedFile, Vec<prism_typechecker::TypeError>) {
    let node = graph.get_node(file_path).expect("node must exist in graph");
    let package_name = if node.package.is_empty() {
        None
    } else {
        Some(node.package.join("."))
    };

    let mut checker = prism_typechecker::TypeChecker::new(package_name, module_path(node))
        .with_library_origin(node.has_library_forms());
    // A workspace file sees the members of the built-in types without an import; a library
    // file imports what it uses (D2 and D7 of `explicit-library`).
    if !node.has_library_forms() {
        if let Some(members) = &abis.members {
            checker = checker.with_members_for(
                Arc::clone(members),
                prism_library::names_a_collection(&node.source),
            );
        }
    }

    // Ingest FileAbi of all direct dependencies
    for dep_path in &node.direct_imports {
        if let Some(dep_abi) = abis.get(dep_path) {
            checker.ingest_file_abi(dep_abi);
        }
    }

    // Pass 1 (file-level forward declarations) and Pass 2 (function body checks)
    let tree = checker.check_module(node.source_file());
    let mut errors = checker.errors;
    // A library type named without its import is an error, not an opaque type, in every file
    // (D15 of `explicit-library`).
    crate::library_index::reject_unimported_library_types(
        &graph.library,
        &checker.unknown_type_names,
        &mut errors,
    );
    // A workspace file's unresolved library names get help naming their import; a library
    // file imports its siblings by another form (D8 of `explicit-library`).
    if !node.has_library_forms() {
        crate::library_index::suggest_library_imports(&graph.library, &mut errors);
    }
    // A member used here without a written type (`E4043`) is quoted with the type its own
    // file infers, which takes that file's check: on this error's path only.
    crate::unwritten_members::quote_unwritten_members(graph, module_path, &mut errors, |path| {
        typecheck_file(graph, abis, path).0
    });
    (tree, errors)
}

/// The name and initializer hash of each top-level value of `file`, in declaration order (D8 of
/// `hot-reload`): what a value's storage is kept by across reloads.
pub fn initializer_hashes(file: &SourceFile) -> Vec<(String, ContentHash)> {
    file.declarations
        .iter()
        .filter_map(|declaration| match declaration {
            Declaration::Var(value) => {
                Some((value.name.clone(), prism_abi::initializer_hash(value)))
            }
            _ => None,
        })
        .collect()
}

/// Checks every module of `library` as the compiler checks a program (D13 of
/// `standard-library`): Phase 1 and Phase 2 of each, in dependency order, the backend's support
/// check of each, which compares every external it declares with the runtime's entry point
/// (`E6005`), and the compilation of each module's unit. Returns the modules' elaborated MIR,
/// in check order, or the first module's errors.
pub fn check_library(library: &Library) -> Result<Vec<MirFile>, WorkspaceError> {
    let graph = DependencyGraph::from_library(library)?;
    let (abis, _) = extract_abis(&graph)?;
    let mut linker = prism_codegen::Linker::new().map_err(WorkspaceError::Backend)?;
    let mut files = Vec::new();
    for cluster in graph.topological_order() {
        for path in &cluster.files {
            let mir = elaborate_file(&graph, &abis, path)?;
            prism_codegen::check_file(&mir).map_err(|errors| WorkspaceError::Codegen {
                path: path.clone(),
                source: source_of(&graph, path),
                errors,
            })?;
            linker
                .compile_unit(&mir, &mir.module)
                .map_err(WorkspaceError::Backend)?;
            files.push(mir);
        }
    }
    Ok(files)
}
