//! `prism-library`: the bundled standard library (D1 of `standard-library`).
//!
//! The library's `.prism` files live in the repository's top-level `library/prism/` (D5 of
//! `explicit-library`), laid out as a workspace whose root holds the package `prism`, and this
//! crate embeds them in the `prism` executable with `include_str!`, so the compiler is one
//! self-contained file that never reads its library from disk. Every module is a small file of
//! the reserved root package `prism`, or of a package below it: one component or concept per
//! file, after Compose's module split and its own source files (D5 of `explicit-file-imports`).
//! A file's module path is its path (`prism/compose/material3/button` for the file
//! `compose/material3/button.prism` of the package `prism.compose.material3`), which the
//! root-anchored import `/prism/compose/material3/button` reaches.
//! No module is imported implicitly (D1 of `explicit-library`): a file imports every library
//! file it uses. The member modules ([`MEMBER_MODULES`]) only give every workspace file the
//! members of the built-in types they declare (`toString()`, `length`, `size`, `add`, ...), and
//! nothing else (D2 of `explicit-library`, D3 of `core-library-in-prism`).
//!
//! The crate has no dependencies, and no build script: `library_tests.rs` checks that
//! [`MODULES`] lists exactly the files of `library/prism/` and its subdirectories, and that no
//! file is longer than [`MAXIMUM_LINES`].

use std::sync::{Arc, OnceLock};

/// One module of the library: its module path (`prism/core`) and its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryModule {
    pub path: String,
    pub source: String,
}

/// The module path and the embedded source of every bundled module.
pub const MODULES: &[(&str, &str)] = &[
    (
        "prism/core",
        include_str!("../../../library/prism/core.prism"),
    ),
    (
        "prism/core/bits",
        include_str!("../../../library/prism/core/bits.prism"),
    ),
    (
        "prism/core/comparable",
        include_str!("../../../library/prism/core/comparable.prism"),
    ),
    (
        "prism/core/comparator",
        include_str!("../../../library/prism/core/comparator.prism"),
    ),
    (
        "prism/core/conversions",
        include_str!("../../../library/prism/core/conversions.prism"),
    ),
    (
        "prism/core/equality",
        include_str!("../../../library/prism/core/equality.prism"),
    ),
    (
        "prism/core/exceptions",
        include_str!("../../../library/prism/core/exceptions.prism"),
    ),
    (
        "prism/core/k_property",
        include_str!("../../../library/prism/core/k_property.prism"),
    ),
    (
        "prism/core/lazy",
        include_str!("../../../library/prism/core/lazy.prism"),
    ),
    (
        "prism/core/pair",
        include_str!("../../../library/prism/core/pair.prism"),
    ),
    (
        "prism/core/preconditions",
        include_str!("../../../library/prism/core/preconditions.prism"),
    ),
    (
        "prism/core/primitives",
        include_str!("../../../library/prism/core/primitives.prism"),
    ),
    (
        "prism/core/weak_reference",
        include_str!("../../../library/prism/core/weak_reference.prism"),
    ),
    (
        "prism/collections/all",
        include_str!("../../../library/prism/collections/all.prism"),
    ),
    (
        "prism/collections/any",
        include_str!("../../../library/prism/collections/any.prism"),
    ),
    (
        "prism/collections/array",
        include_str!("../../../library/prism/collections/array.prism"),
    ),
    (
        "prism/collections/array_list",
        include_str!("../../../library/prism/collections/array_list.prism"),
    ),
    (
        "prism/collections/array_list_iterator",
        include_str!("../../../library/prism/collections/array_list_iterator.prism"),
    ),
    (
        "prism/collections/associate",
        include_str!("../../../library/prism/collections/associate.prism"),
    ),
    (
        "prism/collections/chunked",
        include_str!("../../../library/prism/collections/chunked.prism"),
    ),
    (
        "prism/collections/collection",
        include_str!("../../../library/prism/collections/collection.prism"),
    ),
    (
        "prism/collections/collection_text",
        include_str!("../../../library/prism/collections/collection_text.prism"),
    ),
    (
        "prism/collections/count",
        include_str!("../../../library/prism/collections/count.prism"),
    ),
    (
        "prism/collections/distinct",
        include_str!("../../../library/prism/collections/distinct.prism"),
    ),
    (
        "prism/collections/element_at",
        include_str!("../../../library/prism/collections/element_at.prism"),
    ),
    (
        "prism/collections/empty",
        include_str!("../../../library/prism/collections/empty.prism"),
    ),
    (
        "prism/collections/filter",
        include_str!("../../../library/prism/collections/filter.prism"),
    ),
    (
        "prism/collections/find",
        include_str!("../../../library/prism/collections/find.prism"),
    ),
    (
        "prism/collections/first",
        include_str!("../../../library/prism/collections/first.prism"),
    ),
    (
        "prism/collections/flat_map",
        include_str!("../../../library/prism/collections/flat_map.prism"),
    ),
    (
        "prism/collections/fold",
        include_str!("../../../library/prism/collections/fold.prism"),
    ),
    (
        "prism/collections/for_each",
        include_str!("../../../library/prism/collections/for_each.prism"),
    ),
    (
        "prism/collections/get_or_put",
        include_str!("../../../library/prism/collections/get_or_put.prism"),
    ),
    (
        "prism/collections/group_by",
        include_str!("../../../library/prism/collections/group_by.prism"),
    ),
    (
        "prism/collections/hash_index",
        include_str!("../../../library/prism/collections/hash_index.prism"),
    ),
    (
        "prism/collections/hash_map",
        include_str!("../../../library/prism/collections/hash_map.prism"),
    ),
    (
        "prism/collections/hash_map_views",
        include_str!("../../../library/prism/collections/hash_map_views.prism"),
    ),
    (
        "prism/collections/hash_set",
        include_str!("../../../library/prism/collections/hash_set.prism"),
    ),
    (
        "prism/collections/index_of_first",
        include_str!("../../../library/prism/collections/index_of_first.prism"),
    ),
    (
        "prism/collections/iterable",
        include_str!("../../../library/prism/collections/iterable.prism"),
    ),
    (
        "prism/collections/iterator",
        include_str!("../../../library/prism/collections/iterator.prism"),
    ),
    (
        "prism/collections/join_to_string",
        include_str!("../../../library/prism/collections/join_to_string.prism"),
    ),
    (
        "prism/collections/last",
        include_str!("../../../library/prism/collections/last.prism"),
    ),
    (
        "prism/collections/linked_hash_map",
        include_str!("../../../library/prism/collections/linked_hash_map.prism"),
    ),
    (
        "prism/collections/list",
        include_str!("../../../library/prism/collections/list.prism"),
    ),
    (
        "prism/collections/list_of",
        include_str!("../../../library/prism/collections/list_of.prism"),
    ),
    (
        "prism/collections/map",
        include_str!("../../../library/prism/collections/map.prism"),
    ),
    (
        "prism/collections/map_of",
        include_str!("../../../library/prism/collections/map_of.prism"),
    ),
    (
        "prism/collections/map_text",
        include_str!("../../../library/prism/collections/map_text.prism"),
    ),
    (
        "prism/collections/map_values",
        include_str!("../../../library/prism/collections/map_values.prism"),
    ),
    (
        "prism/collections/maps",
        include_str!("../../../library/prism/collections/maps.prism"),
    ),
    (
        "prism/collections/min_max",
        include_str!("../../../library/prism/collections/min_max.prism"),
    ),
    (
        "prism/collections/mutable_list_of",
        include_str!("../../../library/prism/collections/mutable_list_of.prism"),
    ),
    (
        "prism/collections/none",
        include_str!("../../../library/prism/collections/none.prism"),
    ),
    (
        "prism/collections/plus",
        include_str!("../../../library/prism/collections/plus.prism"),
    ),
    (
        "prism/collections/reduce",
        include_str!("../../../library/prism/collections/reduce.prism"),
    ),
    (
        "prism/collections/remove_all",
        include_str!("../../../library/prism/collections/remove_all.prism"),
    ),
    (
        "prism/collections/reverse",
        include_str!("../../../library/prism/collections/reverse.prism"),
    ),
    (
        "prism/collections/reversed",
        include_str!("../../../library/prism/collections/reversed.prism"),
    ),
    (
        "prism/collections/set",
        include_str!("../../../library/prism/collections/set.prism"),
    ),
    (
        "prism/collections/set_of",
        include_str!("../../../library/prism/collections/set_of.prism"),
    ),
    (
        "prism/collections/set_text",
        include_str!("../../../library/prism/collections/set_text.prism"),
    ),
    (
        "prism/collections/single",
        include_str!("../../../library/prism/collections/single.prism"),
    ),
    (
        "prism/collections/sort",
        include_str!("../../../library/prism/collections/sort.prism"),
    ),
    (
        "prism/collections/sort_in_place",
        include_str!("../../../library/prism/collections/sort_in_place.prism"),
    ),
    (
        "prism/collections/sorted",
        include_str!("../../../library/prism/collections/sorted.prism"),
    ),
    (
        "prism/collections/sum",
        include_str!("../../../library/prism/collections/sum.prism"),
    ),
    (
        "prism/collections/sum_of",
        include_str!("../../../library/prism/collections/sum_of.prism"),
    ),
    (
        "prism/collections/take",
        include_str!("../../../library/prism/collections/take.prism"),
    ),
    (
        "prism/collections/to_list",
        include_str!("../../../library/prism/collections/to_list.prism"),
    ),
    (
        "prism/collections/to_map",
        include_str!("../../../library/prism/collections/to_map.prism"),
    ),
    (
        "prism/collections/vararg_list",
        include_str!("../../../library/prism/collections/vararg_list.prism"),
    ),
    (
        "prism/collections/with_index",
        include_str!("../../../library/prism/collections/with_index.prism"),
    ),
    (
        "prism/collections/zip",
        include_str!("../../../library/prism/collections/zip.prism"),
    ),
    (
        "prism/text/case",
        include_str!("../../../library/prism/text/case.prism"),
    ),
    (
        "prism/text/char",
        include_str!("../../../library/prism/text/char.prism"),
    ),
    (
        "prism/text/get_or_null",
        include_str!("../../../library/prism/text/get_or_null.prism"),
    ),
    (
        "prism/text/index_of",
        include_str!("../../../library/prism/text/index_of.prism"),
    ),
    (
        "prism/text/is_blank",
        include_str!("../../../library/prism/text/is_blank.prism"),
    ),
    (
        "prism/text/lines",
        include_str!("../../../library/prism/text/lines.prism"),
    ),
    (
        "prism/text/pad",
        include_str!("../../../library/prism/text/pad.prism"),
    ),
    (
        "prism/text/replace",
        include_str!("../../../library/prism/text/replace.prism"),
    ),
    (
        "prism/text/split",
        include_str!("../../../library/prism/text/split.prism"),
    ),
    (
        "prism/text/starts_with",
        include_str!("../../../library/prism/text/starts_with.prism"),
    ),
    (
        "prism/text/substring",
        include_str!("../../../library/prism/text/substring.prism"),
    ),
    (
        "prism/text/substring_before",
        include_str!("../../../library/prism/text/substring_before.prism"),
    ),
    (
        "prism/text/to_list",
        include_str!("../../../library/prism/text/to_list.prism"),
    ),
    (
        "prism/text/to_number",
        include_str!("../../../library/prism/text/to_number.prism"),
    ),
    (
        "prism/text/trim",
        include_str!("../../../library/prism/text/trim.prism"),
    ),
    (
        "prism/system",
        include_str!("../../../library/prism/system.prism"),
    ),
    (
        "prism/composer",
        include_str!("../../../library/prism/composer.prism"),
    ),
    (
        "prism/compose/runtime/composition",
        include_str!("../../../library/prism/compose/runtime/composition.prism"),
    ),
    (
        "prism/compose/runtime/current_composer",
        include_str!("../../../library/prism/compose/runtime/current_composer.prism"),
    ),
    (
        "prism/compose/runtime/effects",
        include_str!("../../../library/prism/compose/runtime/effects.prism"),
    ),
    (
        "prism/compose/runtime/key",
        include_str!("../../../library/prism/compose/runtime/key.prism"),
    ),
    (
        "prism/compose/runtime/observer",
        include_str!("../../../library/prism/compose/runtime/observer.prism"),
    ),
    (
        "prism/compose/runtime/recompose_scope",
        include_str!("../../../library/prism/compose/runtime/recompose_scope.prism"),
    ),
    (
        "prism/compose/runtime/remember",
        include_str!("../../../library/prism/compose/runtime/remember.prism"),
    ),
    (
        "prism/compose/runtime/snapshot_mutation_policy",
        include_str!("../../../library/prism/compose/runtime/snapshot_mutation_policy.prism"),
    ),
    (
        "prism/compose/runtime/snapshot_state_list",
        include_str!("../../../library/prism/compose/runtime/snapshot_state_list.prism"),
    ),
    (
        "prism/compose/runtime/state",
        include_str!("../../../library/prism/compose/runtime/state.prism"),
    ),
    (
        "prism/compose/runtime/state_list_iterator",
        include_str!("../../../library/prism/compose/runtime/state_list_iterator.prism"),
    ),
    (
        "prism/compose/ui/alignment",
        include_str!("../../../library/prism/compose/ui/alignment.prism"),
    ),
    (
        "prism/compose/ui/color",
        include_str!("../../../library/prism/compose/ui/color.prism"),
    ),
    (
        "prism/compose/ui/constraints",
        include_str!("../../../library/prism/compose/ui/constraints.prism"),
    ),
    (
        "prism/compose/ui/dp",
        include_str!("../../../library/prism/compose/ui/dp.prism"),
    ),
    (
        "prism/compose/ui/handler_id",
        include_str!("../../../library/prism/compose/ui/handler_id.prism"),
    ),
    (
        "prism/compose/ui/layout",
        include_str!("../../../library/prism/compose/ui/layout.prism"),
    ),
    (
        "prism/compose/ui/layout_modifier",
        include_str!("../../../library/prism/compose/ui/layout_modifier.prism"),
    ),
    (
        "prism/compose/ui/measurable",
        include_str!("../../../library/prism/compose/ui/measurable.prism"),
    ),
    (
        "prism/compose/ui/measure_scope",
        include_str!("../../../library/prism/compose/ui/measure_scope.prism"),
    ),
    (
        "prism/compose/ui/modifier",
        include_str!("../../../library/prism/compose/ui/modifier.prism"),
    ),
    (
        "prism/compose/ui/node",
        include_str!("../../../library/prism/compose/ui/node.prism"),
    ),
    (
        "prism/compose/ui/placeable",
        include_str!("../../../library/prism/compose/ui/placeable.prism"),
    ),
    (
        "prism/compose/ui/role",
        include_str!("../../../library/prism/compose/ui/role.prism"),
    ),
    (
        "prism/compose/ui/run_app",
        include_str!("../../../library/prism/compose/ui/run_app.prism"),
    ),
    (
        "prism/compose/ui/shape",
        include_str!("../../../library/prism/compose/ui/shape.prism"),
    ),
    (
        "prism/compose/ui/text_style",
        include_str!("../../../library/prism/compose/ui/text_style.prism"),
    ),
    (
        "prism/compose/ui/text_unit",
        include_str!("../../../library/prism/compose/ui/text_unit.prism"),
    ),
    (
        "prism/compose/foundation/background",
        include_str!("../../../library/prism/compose/foundation/background.prism"),
    ),
    (
        "prism/compose/foundation/basic_text",
        include_str!("../../../library/prism/compose/foundation/basic_text.prism"),
    ),
    (
        "prism/compose/foundation/basic_text_field",
        include_str!("../../../library/prism/compose/foundation/basic_text_field.prism"),
    ),
    (
        "prism/compose/foundation/border",
        include_str!("../../../library/prism/compose/foundation/border.prism"),
    ),
    (
        "prism/compose/foundation/clickable",
        include_str!("../../../library/prism/compose/foundation/clickable.prism"),
    ),
    (
        "prism/compose/foundation/shapes",
        include_str!("../../../library/prism/compose/foundation/shapes.prism"),
    ),
    (
        "prism/compose/foundation/toggleable",
        include_str!("../../../library/prism/compose/foundation/toggleable.prism"),
    ),
    (
        "prism/compose/layout/arrangement",
        include_str!("../../../library/prism/compose/layout/arrangement.prism"),
    ),
    (
        "prism/compose/layout/box",
        include_str!("../../../library/prism/compose/layout/box.prism"),
    ),
    (
        "prism/compose/layout/column",
        include_str!("../../../library/prism/compose/layout/column.prism"),
    ),
    (
        "prism/compose/layout/offset",
        include_str!("../../../library/prism/compose/layout/offset.prism"),
    ),
    (
        "prism/compose/layout/padding",
        include_str!("../../../library/prism/compose/layout/padding.prism"),
    ),
    (
        "prism/compose/layout/row",
        include_str!("../../../library/prism/compose/layout/row.prism"),
    ),
    (
        "prism/compose/layout/row_column",
        include_str!("../../../library/prism/compose/layout/row_column.prism"),
    ),
    (
        "prism/compose/layout/size",
        include_str!("../../../library/prism/compose/layout/size.prism"),
    ),
    (
        "prism/compose/layout/spacer",
        include_str!("../../../library/prism/compose/layout/spacer.prism"),
    ),
    (
        "prism/compose/material3/button",
        include_str!("../../../library/prism/compose/material3/button.prism"),
    ),
    (
        "prism/compose/material3/checkbox",
        include_str!("../../../library/prism/compose/material3/checkbox.prism"),
    ),
    (
        "prism/compose/material3/color_scheme",
        include_str!("../../../library/prism/compose/material3/color_scheme.prism"),
    ),
    (
        "prism/compose/material3/material_theme",
        include_str!("../../../library/prism/compose/material3/material_theme.prism"),
    ),
    (
        "prism/compose/material3/surface",
        include_str!("../../../library/prism/compose/material3/surface.prism"),
    ),
    (
        "prism/compose/material3/text",
        include_str!("../../../library/prism/compose/material3/text.prism"),
    ),
    (
        "prism/compose/material3/text_field",
        include_str!("../../../library/prism/compose/material3/text_field.prism"),
    ),
    (
        "prism/compose/material3/typography",
        include_str!("../../../library/prism/compose/material3/typography.prism"),
    ),
];

/// The most lines a library file may have, comments included (D5 of `explicit-file-imports`):
/// a file holds one component or concept, and nothing grows into a monolith.
pub const MAXIMUM_LINES: usize = 200;

/// The member modules: `/prism/core/primitives`, `/prism/core/conversions` and
/// `/prism/core/bits` (D16 of `numeric-tower`) and `/prism/collections/list`, which declare
/// every member of the built-in types, intrinsic or written in Prism, and which every
/// workspace file sees without an import, and only those members (D2 of `explicit-library`, D3
/// of `core-library-in-prism`).
///
/// The six files of Kotlin's collection interfaces are member files too, by the user's decision
/// D-021 (2026-11-16): [`NAME_MODULES`]. The list is pinned by `library_tests.rs`; nothing joins
/// it without the user's decision.
pub const MEMBER_MODULES: &[&str] = &[
    "prism/core/primitives",
    "prism/core/conversions",
    "prism/core/bits",
    "prism/collections/list",
    "prism/collections/iterator",
    "prism/collections/iterable",
    "prism/collections/collection",
    "prism/collections/set",
    "prism/collections/maps",
];

/// The member modules whose exported names, the twelve collection interfaces (`Iterator`,
/// `MutableIterator`, `Iterable`, `MutableIterable`, `Collection`, `MutableCollection`, `List`,
/// `MutableList`, `Set`, `MutableSet`, `Map`, `MutableMap`), are in scope in every workspace
/// file without an import, below the file's own names and its imports' (D-021, the user's
/// decision of 2026-11-16). Nothing else of the library is.
pub const NAME_MODULES: &[&str] = &[
    "prism/collections/iterator",
    "prism/collections/iterable",
    "prism/collections/collection",
    "prism/collections/list",
    "prism/collections/set",
    "prism/collections/maps",
];

/// The member modules that every workspace file reads: those that declare members of the
/// built-in types (`42.toString()`, `s.length`), which any expression of the file may reach. The other member
/// modules, the declaration files of the collection interfaces, are read by a workspace file
/// only when it can name one of their interfaces ([`names_a_collection`]): a program that names
/// no collection pays nothing for them (the owner's decision of 2026-11-16 in
/// `kotlin-collections`). A value of an interface type that a file reaches through an import
/// brings its members with that import's signature, so it needs no member file.
pub const MEMBERS_OF_BUILT_IN_TYPES: &[&str] = &[
    "prism/core/primitives",
    "prism/core/conversions",
    "prism/core/bits",
];

/// Whether `source` can name one of the twelve collection interfaces of [`NAME_MODULES`]: each
/// of `Iterator`, `MutableIterator`, `Iterable`, `MutableIterable`, `Collection`,
/// `MutableCollection`, `List`, `MutableList`, `Set`, `MutableSet`, `Map` and `MutableMap`
/// contains `Iter`, `Collection`, `List`, `Set` or `Map`; and a file that declares a `vararg`
/// parameter or an enum class (whose `entries` is a `List`) makes a `List` without naming it
/// (D12 of `kotlin-collections`). A text that holds one of them elsewhere (a comment,
/// `MapView`) reads the files too, which is only work. A function of the
/// file's text, so a file's inputs are still read from the file itself.
pub fn names_a_collection(source: &str) -> bool {
    ["Iter", "Collection", "List", "Set", "Map", "vararg", "enum"]
        .iter()
        .any(|part| source.contains(part))
}

/// The root package that names the library, which no workspace file may declare (D2).
pub const ROOT_PACKAGE: &str = "prism";

/// A set of library modules and its member modules: the bundled library, or for tests that library
/// with modules added or replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    /// Shared, so that cloning a library (as every dependency graph does) copies a pointer.
    modules: Arc<Vec<LibraryModule>>,
    member_modules: Vec<String>,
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
            member_modules: MEMBER_MODULES.iter().map(|path| path.to_string()).collect(),
        })
    }

    /// The bundled library, shared: what the compiler's options hold by default.
    pub fn shared() -> Arc<Library> {
        static SHARED: OnceLock<Arc<Library>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Library::bundled().clone())))
    }

    /// The bundled library with `extra` modules, as `(module path, source)` pairs: each
    /// replaces the bundled module of its path or is added. For tests only (D13): the `prism`
    /// command line never injects modules, so what a program means never depends on anything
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

    /// Whether this is the bundled library itself, not one with injected test modules.
    pub fn is_bundled(&self) -> bool {
        Arc::ptr_eq(&self.modules, &Library::bundled().modules)
    }

    /// The module whose path is `path` (`prism/core`), if the library has one.
    pub fn module(&self, path: &str) -> Option<&LibraryModule> {
        self.modules.iter().find(|module| module.path == path)
    }

    /// Every module, bundled ones first, in the order of [`MODULES`].
    pub fn modules(&self) -> &[LibraryModule] {
        &self.modules
    }

    /// The member modules' paths, in the order check keys hash them.
    pub fn member_modules(&self) -> &[String] {
        &self.member_modules
    }

    /// The member modules a workspace file whose source is `source` reads, in the order of
    /// [`Self::member_modules`]: those of [`MEMBERS_OF_BUILT_IN_TYPES`], and the declaration
    /// files of the collection interfaces when the source can name one
    /// ([`names_a_collection`]).
    pub fn member_modules_for<'a>(&'a self, source: &str) -> impl Iterator<Item = &'a String> {
        let names = names_a_collection(source);
        self.member_modules
            .iter()
            .filter(move |module| names || MEMBERS_OF_BUILT_IN_TYPES.contains(&module.as_str()))
    }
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
        for path in library.member_modules() {
            assert!(library.module(path).is_some(), "{}", path);
        }
    }

    #[test]
    fn injected_modules_replace_or_add() {
        let library = Library::with_modules(vec![
            ("prism/system".to_string(), "package prism\n".to_string()),
            (
                "prism/test".to_string(),
                "package prism\nfun f() {}\n".to_string(),
            ),
        ]);
        assert_eq!(
            library.module("prism/system").unwrap().source,
            "package prism\n"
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
            Library::bundled().module("prism/system").unwrap().source,
            "package prism\n"
        );
    }
}
