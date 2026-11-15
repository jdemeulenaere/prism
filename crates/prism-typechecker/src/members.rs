//! The library a test sees when it builds a checker directly, rather than through the CLI's
//! driver (D11 of `explicit-library`, D13 of `packages-and-imports`).
//!
//! The members of the built-in types (`42.toString()`, `s.length`, `xs.size`, `xs.add(1)`,
//! `xs.isEmpty()`) are the extensions the library's member files declare on them. A checked
//! file finds them by name, like any default import: the driver gives it the declarations
//! the names it mentions resolve to, and the checker puts those of a member file on a
//! built-in type above every extension. No scope of members is shared between files any
//! more: a file that mentions no member depends on no member file.

#[cfg(any(test, feature = "test-support"))]
use prism_abi::FileAbi;

/// The ABIs of the bundled library's files `modules`, for tests that build a checker directly
/// rather than through the CLI's driver: each type name of a signature is bound to the listed
/// file that declares the type, and each ABI records the definitions its exports reach in the
/// listed files (a state list's observer), as a build does.
#[cfg(any(test, feature = "test-support"))]
fn bundled_abis(modules: &[&str]) -> Vec<FileAbi> {
    let library = prism_library::Library::bundled();
    let parsed: Vec<(&str, prism_ast::SourceFile)> = modules
        .iter()
        .map(|module| {
            let source = &library.module(module).expect("a bundled file").source;
            (
                *module,
                prism_parser::parse_source(source).expect("the file parses"),
            )
        })
        .collect();
    let bind_in = |module: &str, name: &str| {
        parsed
            .iter()
            .filter(|(other, _)| *other != module)
            .find_map(|(other, file)| {
                let header = prism_abi::declared_types(file, true).get(name)?.clone();
                Some((header, other.to_string()))
            })
    };
    let definitions: Vec<prism_abi::AbiTypeDefinition> = parsed
        .iter()
        .flat_map(|(module, file)| {
            let mut definitions =
                prism_abi::type_definitions(file, module, &|name: &str| bind_in(module, name));
            for definition in &mut definitions {
                definition.in_library = true;
            }
            definitions
        })
        .collect();
    let definition = |defining: &str, name: &str| {
        definitions
            .iter()
            .find(|definition| definition.module == defining && definition.name == name)
            .cloned()
    };
    parsed
        .iter()
        .map(|(module, file)| {
            let bind = |name: &str| bind_in(module, name);
            FileAbi::extract_with_origin(file, module, &bind, &definition, true)
                .expect("the file's ABI")
        })
        .collect()
}

/// The library files that tests building a checker directly are given whole (D11 of
/// `explicit-library`): the files that took over `/prism/core`, `/prism/collections` and
/// `/prism/compose/runtime`, the modules of the former prelude, the member files among them,
/// whose ABIs are parsed once per process. Their inline sources test the checker and the
/// stages after it, not name resolution, which the fixtures cover with real imports.
#[cfg(any(test, feature = "test-support"))]
pub fn test_library_imports() -> &'static [FileAbi] {
    static ABIS: std::sync::OnceLock<Vec<FileAbi>> = std::sync::OnceLock::new();
    ABIS.get_or_init(|| {
        bundled_abis(&[
            "kotlin/Primitives",
            "kotlin/collections/List",
            "kotlin/io/Console",
            "prism/Equality",
            "kotlin/collections/Collections",
            "androidx/compose/runtime/Runtime",
            "androidx/compose/runtime/snapshots/SnapshotStateList",
        ])
    })
}

#[cfg(test)]
mod tests {
    use crate::TypeChecker;

    #[test]
    fn the_members_are_the_member_files_extensions_on_built_in_types() {
        assert_eq!(crate::intrinsics::MEMBER_FILES, prism_library::MEMBER_FILES);
        let checker = TypeChecker::new(None, "main").with_library_imports();
        let members = checker.into_members();
        let declares = |name: &str| members.keys().any(|(_, member)| member == name);
        assert!(declares("size") && declares("toString"));
        assert!(declares("length") && declares("add"));
        // Members written in Prism are members too (D3 of `core-library-in-prism`).
        assert!(declares("isEmpty") && declares("indices"));
        // Functions and helpers are no members.
        assert!(!declares("println") && !declares("listOf"));
        assert!(!declares("map") && !declares("forEach"));
    }
}
