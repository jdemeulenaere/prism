//! Building composed MIR from source for the crate's tests, through the real front end: parse,
//! Phase 1 ABIs of the earlier files, type checking, lowering and borrow checking.

use prism_abi::{declared_types, FileAbi};
use prism_mir::MirFile;

/// The composed MIR of `source` as the root module `main`.
pub fn lower_source(source: &str) -> MirFile {
    lower_files(&[("main", source)]).remove(0)
}

/// The module a file's import names: a root-anchored path as it is, a sibling in the
/// importing file's directory.
fn import_target(module: &str, import: &prism_ast::ImportDecl) -> String {
    if import.is_root {
        return import.path.join("/");
    }
    match module.rsplit_once('/') {
        Some((directory, _)) => format!("{}/{}", directory, import.path.join("/")),
        None => import.path.join("/"),
    }
}

/// The files of the bundled library that `paths` name, each a file (`prism/core`) or a
/// directory (`prism/collections`), with every library file they reach through their imports
/// and the member modules, each with its source: what to list among the files of
/// [`lower_files`] for a program that uses them. The integration tests use it too.
#[allow(dead_code)]
pub fn bundled(paths: &[&str]) -> Vec<(&'static str, &'static str)> {
    let source_of = |module: &str| {
        prism_library::MODULES
            .iter()
            .find(|(path, _)| *path == module)
            .copied()
            .unwrap_or_else(|| panic!("the library has no file '{}'", module))
    };
    let mut pending: Vec<&'static str> = prism_library::MEMBER_MODULES.to_vec();
    for path in paths {
        let directory = format!("{}/", path);
        let named: Vec<&'static str> = prism_library::MODULES
            .iter()
            .map(|(module, _)| *module)
            .filter(|module| module == path || module.starts_with(&directory))
            .collect();
        assert!(
            !named.is_empty(),
            "the library has no file or directory '{}'",
            path
        );
        pending.extend(named);
    }
    let mut listed: Vec<(&'static str, &'static str)> = Vec::new();
    while let Some(module) = pending.pop() {
        if listed.iter().any(|(known, _)| *known == module) {
            continue;
        }
        let (module, source) = source_of(module);
        let file = prism_parser::parse_source(source)
            .unwrap_or_else(|error| panic!("{} does not parse: {:?}", module, error));
        for import in &file.imports {
            pending.push(source_of(&import_target(module, import)).0);
        }
        listed.push((module, source));
    }
    listed.sort_by_key(|(module, _)| *module);
    listed
}

/// The composed MIR of each of `files`, given as `(module path, source)`. A file may import an
/// earlier file by its root-anchored path (`import /lib/math`); the files must be listed in
/// dependency order, except that each file sees the ABI of every file of the list, so two files
/// can import each other.
pub fn lower_files(files: &[(&str, &str)]) -> Vec<MirFile> {
    let parsed: Vec<_> = files
        .iter()
        .map(|(module, source)| {
            let file = prism_parser::parse_source(source)
                .unwrap_or_else(|error| panic!("{} does not parse: {:?}", module, error));
            (*module, file)
        })
        .collect();
    let imports_of = |module: &str, file: &prism_ast::SourceFile| -> Vec<String> {
        file.imports
            .iter()
            .map(|import| import_target(module, import))
            .collect()
    };
    let binder = |module: &str, file: &prism_ast::SourceFile, name: &str| {
        let imports = imports_of(module, file);
        parsed
            .iter()
            .filter(|(other, _)| imports.iter().any(|import| import == other))
            .find_map(|(other, other_file)| {
                let header = declared_types(other_file, true).get(name)?.clone();
                Some((header, other.to_string()))
            })
    };
    // The definitions of every file's types, which an ABI records for the types its exports
    // reach, as the driver gives them (a class reached so has its members: owner's decision 6
    // of `kotlin-collections`).
    let mut definitions = std::collections::HashMap::new();
    for (module, file) in &parsed {
        let bind = |name: &str| binder(module, file, name);
        for definition in prism_abi::type_definitions(file, module, &bind) {
            definitions
                .entry((definition.module.clone(), definition.name.clone()))
                .or_insert(definition);
        }
    }
    let definition = |defining: &str, name: &str| {
        definitions
            .get(&(defining.to_string(), name.to_string()))
            .cloned()
    };
    let abis: Vec<FileAbi> = parsed
        .iter()
        .map(|(module, file)| {
            let bind = |name: &str| binder(module, file, name);
            // A module under `prism/` is a library module, which may declare externals and
            // intrinsics (D12 of `standard-library`).
            FileAbi::extract_with_origin(
                file,
                module,
                &bind,
                &definition,
                module.starts_with("prism/"),
            )
            .unwrap_or_else(|error| panic!("{} has no ABI: {:?}", module, error))
        })
        .collect();
    parsed
        .iter()
        .map(|(module, file)| {
            let package = module
                .rsplit_once('/')
                .map(|(package, _)| package.replace('/', "."));
            // A bundled library file sees what it imports and nothing else, the member
            // modules included (D7 of `explicit-library`); any other file, a test module under
            // `prism/` too, sees the library as a file that imports the former prelude does.
            let bundled = prism_library::MODULES
                .iter()
                .any(|(path, _)| path == module);
            let checker = prism_typechecker::TypeChecker::new(package, *module)
                .with_library_origin(module.starts_with("prism/"));
            let mut checker = if bundled {
                checker
            } else {
                checker.with_library_imports()
            };
            let imports = imports_of(module, file);
            for abi in &abis {
                if imports.contains(&abi.module) {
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
