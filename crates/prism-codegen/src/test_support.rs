//! Building composed MIR from source for the crate's tests, through the real front end: parse,
//! Phase 1 ABIs of the earlier files, type checking, lowering and borrow checking.

use prism_abi::{declared_types, FileAbi};
use prism_ast::ImportKind;
use prism_mir::MirFile;

/// The composed MIR of `source` as the root module `main`.
pub fn lower_source(source: &str) -> MirFile {
    lower_files(&[("main", source)]).remove(0)
}

/// The files of the bundled library `paths`, each with its source, to list among the files of
/// [`lower_files`].
pub fn bundled(paths: &[&'static str]) -> Vec<(&'static str, &'static str)> {
    paths
        .iter()
        .map(|path| {
            let (_, source) = prism_library::MODULES
                .iter()
                .find(|(module, _)| module == path)
                .unwrap_or_else(|| panic!("the library has no file '{}'", path));
            (*path, *source)
        })
        .collect()
}

/// The files that took over the former library module `module` (`prism/compose/runtime`), each
/// with its source.
pub fn bundled_module(module: &str) -> Vec<(&'static str, &'static str)> {
    bundled(prism_library::legacy_module(module).expect("a former module"))
}

/// Whether `module` is a file of the library, which may declare externals and intrinsics (D12
/// of `standard-library`): a file under a reserved root.
fn in_library(module: &str) -> bool {
    module
        .split_once('/')
        .is_some_and(|(root, _)| prism_library::is_reserved_root(root))
}

/// The directory of the module `module`: its package's.
fn directory(module: &str) -> &str {
    module
        .rsplit_once('/')
        .map_or("", |(directory, _)| directory)
}

/// The composed MIR of each of `files`, given as `(module path, source)`. A file sees the files
/// of the list that it imports: by its root-anchored path (`import /lib/math`, or a former
/// library module by the files that took it over), by a package import or a star import (every
/// listed file of that package), and the other listed files of its own package. Each file sees
/// the ABI of every such file of the list, whatever the order, so two files can use each other.
pub fn lower_files(files: &[(&str, &str)]) -> Vec<MirFile> {
    let parsed: Vec<_> = files
        .iter()
        .map(|(module, source)| {
            let file = prism_parser::parse_source(source)
                .unwrap_or_else(|error| panic!("{} does not parse: {:?}", module, error));
            (*module, file)
        })
        .collect();
    // Whether the file `module`, parsed as `file`, sees the listed file `other`.
    let sees = |module: &str, file: &prism_ast::SourceFile, other: &str| -> bool {
        if other == module {
            return false;
        }
        // A file of the root package is seen only through an import.
        if !directory(module).is_empty() && directory(other) == directory(module) {
            return true;
        }
        file.imports.iter().any(|import| match &import.kind {
            ImportKind::Root | ImportKind::Sibling => {
                let path = import.path.join("/");
                path == other
                    || prism_library::legacy_module(&path)
                        .is_some_and(|taken| taken.contains(&other))
            }
            ImportKind::Star => import.path.join("/") == directory(other),
            ImportKind::Package { .. } => {
                import.path[..import.path.len() - 1].join("/") == directory(other)
            }
        })
    };
    // The type a file's signatures and fields name: one a listed file it sees declares.
    let bind_in = |module: &str, file: &prism_ast::SourceFile, name: &str| {
        parsed
            .iter()
            .filter(|(other, _)| sees(module, file, other))
            .find_map(|(other, other_file)| {
                let header = declared_types(other_file, true).get(name)?.clone();
                Some((header, other.to_string()))
            })
    };
    // The definition of every type of every listed file, as a build records them, so that an
    // ABI holds the definitions its exports reach in other files, which give a file the fields
    // of a value whose type it does not name (D7 of `packages-and-imports`).
    let definitions: Vec<prism_abi::AbiTypeDefinition> = parsed
        .iter()
        .flat_map(|(module, file)| {
            let bind = |name: &str| bind_in(module, file, name);
            let mut definitions = prism_abi::type_definitions(file, module, &bind);
            for definition in &mut definitions {
                definition.in_library = in_library(module);
            }
            definitions
        })
        .collect();
    let definition = |module: &str, name: &str| {
        definitions
            .iter()
            .find(|definition| definition.module == module && definition.name == name)
            .cloned()
    };
    let abis: Vec<FileAbi> = parsed
        .iter()
        .map(|(module, file)| {
            let bind = |name: &str| bind_in(module, file, name);
            FileAbi::extract_with_origin(file, module, &bind, &definition, in_library(module))
                .unwrap_or_else(|error| panic!("{} has no ABI: {:?}", module, error))
        })
        .collect();
    parsed
        .iter()
        .map(|(module, file)| {
            let package = module
                .rsplit_once('/')
                .map(|(package, _)| package.replace('/', "."));
            // A member file sees no library file but those it lists: its own members are its
            // declarations (D3 of `core-library-in-prism`).
            let checker = prism_typechecker::TypeChecker::new(package, *module)
                .with_library_origin(in_library(module));
            let mut checker = if prism_library::is_member_file(module) {
                checker
            } else {
                checker.with_library_imports()
            };
            for abi in &abis {
                if sees(module, file, &abi.module) {
                    checker.ingest_file_abi(abi);
                }
            }
            let tree = checker.check_module(file);
            assert!(
                checker.errors.is_empty(),
                "{} has type errors: {:?}",
                module,
                checker.errors
            );
            let mir = prism_mir::lower_file(&tree);
            let elaborated = prism_borrowck::check_file(&mir)
                .unwrap_or_else(|errors| panic!("{} has borrow errors: {:?}", module, errors));
            // The backend compiles composed MIR (D2 of `compose-transform`).
            prism_compose_transform::compose_file(elaborated)
        })
        .collect()
}
