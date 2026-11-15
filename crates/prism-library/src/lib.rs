//! `prism-library`: the bundled standard library (D1 of `standard-library`).
//!
//! The library's `.prism` files live in the repository's top-level `library/`, laid out as a
//! workspace under the reserved root packages ([`RESERVED_ROOTS`]): a file is a file of the
//! package its directory names, under the names Kotlin and Compose give its declarations
//! (`kotlin.collections`, `androidx.compose.runtime`), or under `prism` for what has no such
//! name (D13 of `packages-and-imports`). This crate embeds them in the `prism` executable with
//! `include_str!`, so the compiler is one self-contained file that never reads its library
//! from disk. A file's module path is its path under `library/` without its extension
//! (`kotlin/io/Console`).
//!
//! A file reaches a library declaration as it reaches one of a workspace package: through a
//! package import, a star import or, for the packages Kotlin imports by default
//! ([`DEFAULT_PACKAGES`]), with no import at all. The extensions the member files
//! ([`MEMBER_FILES`]) declare on the built-in types are members of those types (`size`,
//! `add`, `toString()`), found by name like default imports and placed above every extension.
//! Until `old-surface-removal`, `import /prism/<module>` of a module the library had before
//! it moved names the files that took the module over ([`LEGACY_MODULES`]).
//!
//! The crate has no dependencies, and no build script: `library_tests.rs` checks that
//! [`MODULES`] lists exactly the files of `library/` and that each declares the package its
//! directory names.

use std::sync::{Arc, OnceLock};

/// One file of the library: its module path (`kotlin/io/Console`) and its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryModule {
    pub path: String,
    pub source: String,
}

/// The module path and the embedded source of every bundled file.
pub const MODULES: &[(&str, &str)] = &[
    (
        "kotlin/Primitives",
        include_str!("../../../library/kotlin/Primitives.prism"),
    ),
    (
        "kotlin/io/Console",
        include_str!("../../../library/kotlin/io/Console.prism"),
    ),
    (
        "kotlin/collections/List",
        include_str!("../../../library/kotlin/collections/List.prism"),
    ),
    (
        "kotlin/collections/Collections",
        include_str!("../../../library/kotlin/collections/Collections.prism"),
    ),
    (
        "kotlin/system/Process",
        include_str!("../../../library/kotlin/system/Process.prism"),
    ),
    (
        "androidx/compose/runtime/Runtime",
        include_str!("../../../library/androidx/compose/runtime/Runtime.prism"),
    ),
    (
        "androidx/compose/runtime/snapshots/SnapshotStateList",
        include_str!("../../../library/androidx/compose/runtime/snapshots/SnapshotStateList.prism"),
    ),
    (
        "androidx/compose/ui/Modifier",
        include_str!("../../../library/androidx/compose/ui/Modifier.prism"),
    ),
    (
        "androidx/compose/ui/node/Nodes",
        include_str!("../../../library/androidx/compose/ui/node/Nodes.prism"),
    ),
    (
        "androidx/compose/ui/graphics/Graphics",
        include_str!("../../../library/androidx/compose/ui/graphics/Graphics.prism"),
    ),
    (
        "androidx/compose/ui/unit/Units",
        include_str!("../../../library/androidx/compose/ui/unit/Units.prism"),
    ),
    (
        "androidx/compose/ui/text/TextStyle",
        include_str!("../../../library/androidx/compose/ui/text/TextStyle.prism"),
    ),
    (
        "androidx/compose/ui/semantics/Role",
        include_str!("../../../library/androidx/compose/ui/semantics/Role.prism"),
    ),
    (
        "androidx/compose/ui/layout/Layout",
        include_str!("../../../library/androidx/compose/ui/layout/Layout.prism"),
    ),
    (
        "androidx/compose/foundation/Foundation",
        include_str!("../../../library/androidx/compose/foundation/Foundation.prism"),
    ),
    (
        "androidx/compose/foundation/selection/Toggleable",
        include_str!("../../../library/androidx/compose/foundation/selection/Toggleable.prism"),
    ),
    (
        "androidx/compose/foundation/shape/Shapes",
        include_str!("../../../library/androidx/compose/foundation/shape/Shapes.prism"),
    ),
    (
        "androidx/compose/foundation/text/BasicText",
        include_str!("../../../library/androidx/compose/foundation/text/BasicText.prism"),
    ),
    (
        "androidx/compose/foundation/layout/Layout",
        include_str!("../../../library/androidx/compose/foundation/layout/Layout.prism"),
    ),
    (
        "androidx/compose/material3/Material3",
        include_str!("../../../library/androidx/compose/material3/Material3.prism"),
    ),
    (
        "prism/Equality",
        include_str!("../../../library/prism/Equality.prism"),
    ),
    (
        "prism/compose/Composer",
        include_str!("../../../library/prism/compose/Composer.prism"),
    ),
    (
        "prism/compose/ui/App",
        include_str!("../../../library/prism/compose/ui/App.prism"),
    ),
];

/// The member files: every extension one declares on a built-in type, intrinsic or written in
/// Prism, is a member of that type, which every file finds by name through the default
/// imports and which comes before every extension (D13 of `packages-and-imports`, D3 of
/// `core-library-in-prism`).
pub const MEMBER_FILES: &[&str] = &["kotlin/Primitives", "kotlin/collections/List"];

/// The root packages that name the library, which no workspace file may declare a package
/// under (`E1008`) and under which a package import resolves in the library alone (D13 of
/// `packages-and-imports`).
pub const RESERVED_ROOTS: &[&str] = &["kotlin", "kotlinx", "androidx", "prism"];

/// The packages every file imports by default, Kotlin's, at the lowest level of its scope
/// (D12 of `packages-and-imports`). The ones the library does not have yet contribute nothing.
pub const DEFAULT_PACKAGES: &[&str] = &[
    "kotlin",
    "kotlin.annotation",
    "kotlin.collections",
    "kotlin.comparisons",
    "kotlin.io",
    "kotlin.ranges",
    "kotlin.sequences",
    "kotlin.text",
];

/// The modules the library had before its files moved to Kotlin's and Compose's packages,
/// each with the files that took it over: `import /prism/<module>` is a root-anchored import
/// of each of them until `old-surface-removal` (D13 of `packages-and-imports`).
pub const LEGACY_MODULES: &[(&str, &[&str])] = &[
    (
        "prism/core",
        &[
            "kotlin/io/Console",
            "prism/Equality",
            "kotlin/Primitives",
            "kotlin/collections/List",
        ],
    ),
    ("prism/collections", &["kotlin/collections/Collections"]),
    ("prism/system", &["kotlin/system/Process"]),
    ("prism/composer", &["prism/compose/Composer"]),
    (
        "prism/compose/runtime",
        &[
            "androidx/compose/runtime/Runtime",
            "androidx/compose/runtime/snapshots/SnapshotStateList",
        ],
    ),
    (
        "prism/compose/ui",
        &[
            "androidx/compose/ui/node/Nodes",
            "androidx/compose/ui/Modifier",
            "androidx/compose/ui/graphics/Graphics",
            "androidx/compose/ui/semantics/Role",
            "androidx/compose/ui/unit/Units",
            "androidx/compose/ui/text/TextStyle",
            "prism/compose/ui/App",
            "androidx/compose/ui/layout/Layout",
        ],
    ),
    (
        "prism/compose/foundation",
        &[
            "androidx/compose/foundation/Foundation",
            "androidx/compose/foundation/selection/Toggleable",
            "androidx/compose/foundation/shape/Shapes",
            "androidx/compose/foundation/text/BasicText",
        ],
    ),
    (
        "prism/compose/layout",
        &["androidx/compose/foundation/layout/Layout"],
    ),
    (
        "prism/compose/material3",
        &["androidx/compose/material3/Material3"],
    ),
];

/// Whether `root` is one of the reserved root packages.
pub fn is_reserved_root(root: &str) -> bool {
    RESERVED_ROOTS.contains(&root)
}

/// The files that took over the former module `module` (`prism/compose/ui`), if the library
/// had one of that path.
pub fn legacy_module(module: &str) -> Option<&'static [&'static str]> {
    LEGACY_MODULES
        .iter()
        .find(|(former, _)| *former == module)
        .map(|(_, files)| *files)
}

/// A set of library files: the bundled library, or for tests that library with files added or
/// replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    /// Shared, so that cloning a library (as every dependency graph does) copies a pointer.
    modules: Arc<Vec<LibraryModule>>,
}

impl Library {
    /// The library embedded in the executable, built once per process.
    pub fn bundled() -> &'static Library {
        static BUNDLED: OnceLock<Library> = OnceLock::new();
        BUNDLED.get_or_init(|| Library {
            modules: Arc::new(
                MODULES
                    .iter()
                    .map(|(path, source)| LibraryModule {
                        path: path.to_string(),
                        source: source.to_string(),
                    })
                    .collect(),
            ),
        })
    }

    /// The bundled library, shared: what the compiler's options hold by default.
    pub fn shared() -> Arc<Library> {
        static SHARED: OnceLock<Arc<Library>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Library::bundled().clone())))
    }

    /// The bundled library with `extra` files, as `(module path, source)` pairs: each
    /// replaces the bundled file of its path or is added. For tests only (D13): the `prism`
    /// command line never injects files, so what a program means never depends on anything
    /// but its sources and the compiler.
    pub fn with_modules(extra: Vec<(String, String)>) -> Library {
        let mut library = Library::bundled().clone();
        let modules = Arc::make_mut(&mut library.modules);
        for (path, source) in extra {
            match modules.iter_mut().find(|module| module.path == path) {
                Some(module) => module.source = source,
                None => modules.push(LibraryModule { path, source }),
            }
        }
        library
    }

    /// Whether this is the bundled library itself, not one with injected test files.
    pub fn is_bundled(&self) -> bool {
        Arc::ptr_eq(&self.modules, &Library::bundled().modules)
    }

    /// The file whose module path is `path` (`kotlin/io/Console`), if the library has one.
    pub fn module(&self, path: &str) -> Option<&LibraryModule> {
        self.modules.iter().find(|module| module.path == path)
    }

    /// Every file, bundled ones first, in the order of [`MODULES`].
    pub fn modules(&self) -> &[LibraryModule] {
        &self.modules
    }
}

/// Whether the file whose module path is `path` is a member file ([`MEMBER_FILES`]).
pub fn is_member_file(path: &str) -> bool {
    MEMBER_FILES.contains(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_module_is_found_by_its_path() {
        let library = Library::bundled();
        for (path, source) in MODULES {
            let module = library.module(path).expect("a bundled module");
            assert_eq!(&module.source, source);
        }
        assert!(library.module("prism/nothing").is_none());
        for path in MEMBER_FILES {
            assert!(library.module(path).is_some(), "{}", path);
        }
    }

    /// Every file a former module names exists, every file took over one former module, and
    /// every file is under a reserved root.
    #[test]
    fn the_legacy_table_covers_the_library() {
        let library = Library::bundled();
        let mut taken = Vec::new();
        for (former, files) in LEGACY_MODULES {
            assert_eq!(legacy_module(former), Some(*files));
            for file in *files {
                assert!(library.module(file).is_some(), "{}", file);
                assert!(!taken.contains(file), "{} took over two modules", file);
                taken.push(file);
            }
        }
        assert_eq!(taken.len(), MODULES.len());
        assert!(legacy_module("prism/nothing").is_none());
        for (path, _) in MODULES {
            let root = path.split('/').next().unwrap();
            assert!(is_reserved_root(root), "{}", path);
        }
        assert!(is_reserved_root("kotlinx") && !is_reserved_root("app"));
        for package in DEFAULT_PACKAGES {
            assert!(package.starts_with("kotlin"), "{}", package);
        }
    }

    #[test]
    fn injected_modules_replace_or_add() {
        let library = Library::with_modules(vec![
            (
                "kotlin/system/Process".to_string(),
                "package kotlin.system\n".to_string(),
            ),
            (
                "prism/test".to_string(),
                "package prism\nfun f() {}\n".to_string(),
            ),
        ]);
        assert_eq!(
            library.module("kotlin/system/Process").unwrap().source,
            "package kotlin.system\n"
        );
        assert_eq!(
            library.module("prism/test").unwrap().source,
            "package prism\nfun f() {}\n"
        );
        assert_eq!(library.modules().len(), MODULES.len() + 1);
        assert!(!library.is_bundled() && Library::bundled().is_bundled());
        assert!(Library::shared().is_bundled());
        // The bundled library is unchanged.
        assert_ne!(
            Library::bundled()
                .module("kotlin/system/Process")
                .unwrap()
                .source,
            "package kotlin.system\n"
        );
    }
}
