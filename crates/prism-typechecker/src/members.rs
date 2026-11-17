//! The member scope (D2 of `explicit-library`, D3 of `core-library-in-prism`): the extensions
//! the member module `/prism/core` declares on the built-in types, intrinsic or written in
//! Prism, which are members of those types in every workspace file without an import
//! (`42.toString()`, `s.length`, `xs.size`, `xs.add(1)`, `xs.isEmpty()`), converted once per
//! program into one shared scope. Nothing else of the library is in scope without an import:
//! `println`, `listOf` and the helpers are imported like any module's names, and the twelve
//! collection interfaces of the six declaration member files are the one exception: their
//! names are built-in names of every workspace file (D-021).
//!
//! Building the scope is the conversion `ingest_file_abi` does, linear in the member modules'
//! ABIs and done once. A file then pays a pointer copy to install it, plus one hash lookup on
//! each member lookup its own and imported members miss.

use crate::checker::shared_tables::SharedMemberTables;
use crate::checker::{Extension, ReceiverKey, TypeChecker};
use prism_abi::FileAbi;
use std::collections::HashMap;
#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;

/// The members of the built-in types that the member module declares, shared by every checker
/// of a program.
#[derive(Debug)]
pub struct MemberScope {
    /// The extensions and properties, intrinsic or written in Prism, by receiver type
    /// constructor and name.
    members: HashMap<(ReceiverKey, String), Extension>,
    /// The members' names, whatever their receiver.
    names: std::collections::HashSet<String>,
    /// The ABIs of the member files whose names are built-in names
    /// ([`crate::intrinsics::NAME_MODULES`]: D-021), which every checker the scope is
    /// installed in ingests below its imports.
    name_abis: Vec<FileAbi>,
    /// The tables a checker writes when it ingests [`Self::name_abis`], built once and
    /// installed by every checker that reads them (D26 of `kotlin-collections`), or `None`
    /// when each checker must ingest them itself
    /// ([`crate::checker::shared_tables::SharedMemberTables::build`]).
    /// Built on first use, so that a program none of whose files can name a collection never
    /// builds them.
    shared_tables: std::sync::OnceLock<Option<SharedMemberTables>>,
}

impl MemberScope {
    /// The members declared by the member modules whose ABIs are `abis`.
    pub fn from_abis(abis: &[&FileAbi]) -> Self {
        let mut checker = TypeChecker::new(None, "<members>");
        // Only a file that declares extensions gives members; the declaration files of the
        // interfaces but `list` declare none, and are not ingested here.
        let declares_extensions = |abi: &FileAbi| {
            abi.symbols.iter().any(|symbol| {
                matches!(
                    symbol,
                    prism_abi::ExportedSymbol::Function {
                        receiver: Some(_),
                        ..
                    } | prism_abi::ExportedSymbol::ExtensionProperty { .. }
                )
            })
        };
        for abi in abis.iter().filter(|abi| declares_extensions(abi)) {
            checker.ingest_file_abi(abi);
        }
        let members = checker.into_members();
        let names = members.keys().map(|(_, name)| name.clone()).collect();
        // The declaration files' ABIs, each type definition kept in the first that holds it, so
        // that a checker ingests each interface once however many of the files reach it.
        let mut seen = std::collections::HashSet::new();
        let name_abis = abis
            .iter()
            .filter(|abi| crate::intrinsics::NAME_MODULES.contains(&abi.module.as_str()))
            .map(|abi| {
                let mut abi = (*abi).clone();
                abi.type_definitions.retain(|definition| {
                    seen.insert((definition.module.clone(), definition.name.clone()))
                });
                abi
            })
            .collect::<Vec<FileAbi>>();
        Self {
            members,
            names,
            name_abis,
            shared_tables: std::sync::OnceLock::new(),
        }
    }

    /// The tables of the member files that give built-in names, shared, when they are: built
    /// by the first checker that reads them.
    pub(crate) fn shared_tables(&self) -> Option<&SharedMemberTables> {
        self.shared_tables
            .get_or_init(|| SharedMemberTables::build(&self.name_abis))
            .as_ref()
    }

    /// The ABIs of the member files that give built-in names (D-021).
    pub(crate) fn name_abis(&self) -> &[FileAbi] {
        &self.name_abis
    }

    /// Whether the member files that give built-in names are ingested once and shared by every
    /// checker that reads them (D26 of `kotlin-collections`), rather than by each: building
    /// the shared tables if no checker did yet.
    pub fn shares_member_tables(&self) -> bool {
        self.shared_tables().is_some()
    }

    /// Whether the scope has a member named `name`, on any receiver: one hash lookup.
    pub fn declares(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    pub(crate) fn member(&self, key: &(ReceiverKey, String)) -> Option<&Extension> {
        self.members.get(key)
    }
}

/// The ABIs of the bundled library's modules `modules`, for tests that build a checker
/// directly rather than through the CLI's driver: each extracted as a build extracts it, its
/// type names bound through its direct imports and the definitions its exports reach recorded,
/// whatever library file declares them. The files `modules` reach through imports are parsed
/// too, and only the ABIs of `modules` are returned, in their order.
#[cfg(any(test, feature = "test-support"))]
fn bundled_abis(modules: &[&str]) -> Vec<FileAbi> {
    use std::collections::HashMap;
    let library = prism_library::Library::bundled();
    // The module a library file's import names: a root-anchored path as it is, a sibling in
    // the importing file's directory.
    let target = |module: &str, import: &prism_ast::ImportDecl| -> String {
        if import.is_root {
            return import.path.join("/");
        }
        let directory = module
            .rsplit_once('/')
            .map_or("", |(directory, _)| directory);
        format!("{}/{}", directory, import.path.join("/"))
    };
    // The files `modules` reach, each parsed once.
    let mut files: HashMap<String, prism_ast::SourceFile> = HashMap::new();
    let mut pending: Vec<String> = modules.iter().map(|module| module.to_string()).collect();
    while let Some(module) = pending.pop() {
        if files.contains_key(&module) {
            continue;
        }
        let source = &library.module(&module).expect("a bundled module").source;
        let file = prism_parser::parse_source(source).expect("the module parses");
        pending.extend(file.imports.iter().map(|import| target(&module, import)));
        files.insert(module, file);
    }
    let exported: HashMap<&str, HashMap<&str, prism_abi::NominalHeader>> = files
        .iter()
        .map(|(module, file)| (module.as_str(), prism_abi::declared_types(file, true)))
        .collect();
    // A file's type names are bound to the one direct import that exports them.
    let bind = |module: &str, name: &str| {
        let mut found = files[module].imports.iter().filter_map(|import| {
            let imported = target(module, import);
            let header = exported.get(imported.as_str())?.get(name)?;
            Some((header.clone(), imported))
        });
        match (found.next(), found.next()) {
            (Some(binding), None) => Some(binding),
            _ => None,
        }
    };
    let mut definitions = HashMap::new();
    for (module, file) in &files {
        let bind = |name: &str| bind(module, name);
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
    modules
        .iter()
        .map(|module| {
            let bind = |name: &str| bind(module, name);
            FileAbi::extract_with_origin(&files[*module], module, &bind, &definition, true)
                .expect("the module's ABI")
        })
        .collect()
}

/// The member scope of the bundled library, built once per process.
#[cfg(any(test, feature = "test-support"))]
pub fn test_members() -> Arc<MemberScope> {
    static MEMBERS: std::sync::OnceLock<Arc<MemberScope>> = std::sync::OnceLock::new();
    Arc::clone(MEMBERS.get_or_init(|| {
        let abis = bundled_abis(prism_library::MEMBER_MODULES);
        let abis: Vec<&FileAbi> = abis.iter().collect();
        Arc::new(MemberScope::from_abis(&abis))
    }))
}

/// The library files that tests building a checker directly import (D11 of
/// `explicit-library`): `/prism/core`, `/prism/core/equality` and the files of
/// `/prism/collections` and `/prism/compose/runtime`, the declarations of the former prelude,
/// whose ABIs are parsed once per process. Their inline sources test the checker and the
/// stages after it, not name resolution, which the fixtures cover with real imports.
#[cfg(any(test, feature = "test-support"))]
pub fn test_library_imports() -> &'static [FileAbi] {
    static ABIS: std::sync::OnceLock<Vec<FileAbi>> = std::sync::OnceLock::new();
    ABIS.get_or_init(|| {
        let modules: Vec<&str> = prism_library::MODULES
            .iter()
            .map(|(module, _)| *module)
            .filter(|module| !prism_library::MEMBER_MODULES.contains(module))
            .filter(|module| {
                ["prism/core", "prism/core/equality"].contains(module)
                    || module.starts_with("prism/collections/")
                    || module.starts_with("prism/compose/runtime/")
            })
            .collect();
        bundled_abis(&modules)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_member_scope_holds_the_members_of_built_in_types_only() {
        let members = test_members();
        assert!(members.declares("length") && members.declares("toString"));
        // The collection interfaces' members are their own, not members of built-in types,
        // since the flag day of `kotlin-collections`.
        assert!(!members.declares("add"));
        // Functions and helpers are imported, not members.
        assert!(!members.declares("println") && !members.declares("listOf"));
        assert!(!members.declares("map") && !members.declares("forEach"));
    }

    #[test]
    fn installing_the_scope_copies_a_pointer() {
        let members = test_members();
        let checker = TypeChecker::new(None, "main").with_members(Arc::clone(&members));
        assert!(Arc::strong_count(&members) >= 2);
        drop(checker);
    }
}
