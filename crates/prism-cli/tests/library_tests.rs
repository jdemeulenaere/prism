//! The bundled library's own checks (the `standard-library` spec, "The Library Passes Its Own
//! Checks"; D13 of `standard-library`): every embedded file passes the compiler's checks and
//! compiles, every external matches the runtime's entry point, every file is formatted and
//! small, the member files declare members of built-in types only, and the embedded file list
//! is exactly the library directory.

use prism_library::{Library, MAXIMUM_LINES, MEMBER_MODULES, MODULES, NAME_MODULES};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The library's sources: the top-level `library/prism` of the repository (D5 of
/// `explicit-library`).
fn library_directory() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library/prism")
}

/// The files of the library directory `directory` (`prism/compose/ui`), by module path, in the
/// library's order: its own files, not those of its subdirectories.
fn files_of(directory: &str) -> Vec<&'static str> {
    let prefix = format!("{}/", directory);
    MODULES
        .iter()
        .map(|(path, _)| *path)
        .filter(|path| {
            path.strip_prefix(&prefix)
                .is_some_and(|name| !name.contains('/'))
        })
        .collect()
}

/// The ABIs of every file of the library directories `directories`, as a program importing
/// them sees them.
fn abis_of(directories: &[&str]) -> Vec<prism_abi::FileAbi> {
    let files: Vec<&str> = directories
        .iter()
        .flat_map(|directory| files_of(directory))
        .collect();
    let abis = prism_cli::library_abis(&files).unwrap_or_else(|error| panic!("{}", error.render()));
    assert_eq!(abis.len(), files.len());
    abis
}

/// standard-library: "The files of each directory" (D5 of `explicit-file-imports`): Compose's
/// module split, then one file per component or concept.
#[test]
fn the_files_of_each_directory() {
    let sorted = |names: &[&str]| -> Vec<String> {
        let mut names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
        names.sort();
        names
    };
    let held = |directory: &str| -> Vec<String> {
        let names: Vec<&str> = files_of(directory)
            .into_iter()
            .map(|path| path.rsplit('/').next().unwrap())
            .collect();
        sorted(&names)
    };
    assert_eq!(held("prism"), sorted(&["core", "system", "composer"]));
    assert_eq!(
        held("prism/core"),
        sorted(&[
            "primitives",
            "conversions",
            "bits",
            "equality",
            "exceptions",
            "k_property",
            "lazy",
            "comparable",
            "comparator",
            "pair",
            "preconditions",
            "weak_reference",
        ])
    );
    assert_eq!(
        held("prism/collections"),
        sorted(&[
            "array",
            "iterator",
            "iterable",
            "collection",
            "set",
            "maps",
            "array_list",
            "array_list_iterator",
            "collection_text",
            "set_text",
            "map_text",
            "hash_index",
            "hash_map",
            "hash_map_views",
            "linked_hash_map",
            "hash_set",
            "mutable_list_of",
            "set_of",
            "map_of",
            "list",
            "list_of",
            "for_each",
            "map",
            "filter",
            "any",
            "all",
            "none",
            "count",
            "index_of_first",
            "fold",
            "sum_of",
            "join_to_string",
            "to_list",
            "reverse",
            "vararg_list",
            "sum",
            "min_max",
            "sort_in_place",
            "sorted",
            "sort",
            "map_values",
            "get_or_put",
            "remove_all",
            "plus",
            "reduce",
            "reversed",
            "to_map",
            "distinct",
            "associate",
            "group_by",
            "chunked",
            "take",
            "with_index",
            "zip",
            "flat_map",
            "find",
            "element_at",
            "empty",
            "single",
            "last",
            "first",
        ])
    );
    assert_eq!(
        held("prism/compose/runtime"),
        sorted(&[
            "composition",
            "current_composer",
            "remember",
            "key",
            "recompose_scope",
            "observer",
            "state",
            "snapshot_mutation_policy",
            "snapshot_state_list",
            "state_list_iterator",
            "effects",
        ])
    );
    assert_eq!(
        held("prism/compose/ui"),
        sorted(&[
            "modifier",
            "handler_id",
            "alignment",
            "color",
            "shape",
            "dp",
            "text_unit",
            "constraints",
            "text_style",
            "role",
            "node",
            "measurable",
            "placeable",
            "measure_scope",
            "layout",
            "layout_modifier",
            "run_app",
        ])
    );
    assert_eq!(
        held("prism/compose/foundation"),
        sorted(&[
            "background",
            "border",
            "clickable",
            "toggleable",
            "shapes",
            "basic_text",
            "basic_text_field",
        ])
    );
    assert_eq!(
        held("prism/compose/layout"),
        sorted(&[
            "arrangement",
            "box",
            "column",
            "row",
            "row_column",
            "spacer",
            "padding",
            "size",
            "offset",
        ])
    );
    assert_eq!(
        held("prism/compose/material3"),
        sorted(&[
            "color_scheme",
            "typography",
            "material_theme",
            "button",
            "surface",
            "text",
            "checkbox",
            "text_field",
        ])
    );
    // The string library, one family of `kotlin.text` per file (D20 of `strings-as-objects`).
    assert_eq!(
        held("prism/text"),
        sorted(&[
            "substring",
            "index_of",
            "starts_with",
            "substring_before",
            "trim",
            "is_blank",
            "case",
            "replace",
            "pad",
            "get_or_null",
            "to_number",
            "char",
            "split",
            "lines",
            "to_list",
        ])
    );
    // No other directory, and no file outside these.
    let listed: usize = [
        "prism",
        "prism/core",
        "prism/collections",
        "prism/compose/runtime",
        "prism/compose/ui",
        "prism/compose/foundation",
        "prism/compose/layout",
        "prism/compose/material3",
        "prism/text",
    ]
    .iter()
    .map(|directory| files_of(directory).len())
    .sum();
    assert_eq!(listed, MODULES.len());
    // A file's name is lower case with `_` between words.
    for (path, _) in MODULES {
        assert!(
            path.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '/'),
            "{} is not a lower-case path",
            path
        );
    }
}

/// standard-library: "A library file over the limit fails the library's tests" (D5 of
/// `explicit-file-imports`): a file holds one component or concept, and none grows into a
/// monolith.
#[test]
fn no_library_file_is_over_the_limit() {
    assert_eq!(MAXIMUM_LINES, 200);
    let over: Vec<String> = MODULES
        .iter()
        .filter(|(_, source)| source.lines().count() > MAXIMUM_LINES)
        .map(|(path, source)| format!("{} ({} lines)", path, source.lines().count()))
        .collect();
    assert!(
        over.is_empty(),
        "library files over {} lines, to split by component or concept: {:?}",
        MAXIMUM_LINES,
        over
    );
}

/// standard-library: "The library is checked by the compiler's tests".
#[test]
fn every_module_passes_the_compilers_checks() {
    let files = match prism_cli::check_library(Library::bundled()) {
        Ok(files) => files,
        Err(error) => panic!("the bundled library has errors:\n{}", error.render()),
    };
    let checked: BTreeSet<String> = files.iter().map(|file| file.module.clone()).collect();
    let embedded: BTreeSet<String> = MODULES.iter().map(|(path, _)| path.to_string()).collect();
    assert_eq!(checked, embedded, "every module is checked");
}

#[test]
fn every_module_is_formatted() {
    for (path, source) in MODULES {
        let formatted = prism_formatter::format_source(source)
            .unwrap_or_else(|error| panic!("{} does not format: {:?}", path, error));
        assert_eq!(
            &formatted, source,
            "{} is not formatted: run `prism fmt library/prism`",
            path
        );
    }
}

#[test]
fn every_declaration_says_what_it_does() {
    for (path, source) in MODULES {
        let lines: Vec<&str> = source.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let declares = [
                "public ",
                "package ",
                "private ",
                "fun ",
                "external ",
                "intrinsic ",
            ]
            .iter()
            .any(|start| line.starts_with(start));
            if declares {
                // A context parameter's line and an annotation's are part of the declaration
                // below them (D10 of `receiver-lambdas`, D2 of `compose-library-in-prism`), so
                // the comment is above them.
                let mut index = index;
                while index > 0
                    && (lines[index - 1].starts_with("context(")
                        || lines[index - 1].starts_with('@'))
                {
                    index -= 1;
                }
                assert!(
                    index > 0 && lines[index - 1].starts_with("//"),
                    "{}:{}: the declaration has no comment above it: {}",
                    path,
                    index + 1,
                    line
                );
            }
        }
    }
}

/// The member files declare the members of the built-in types (D2 of `explicit-library`, D5 of
/// `explicit-file-imports`): every extension they export, plain or intrinsic, function or
/// property, has a built-in receiver, since the member scope gives every workspace file each of
/// them, and they export no other function: `print` and `println` are `/prism/core`'s, which a
/// file imports. The six declaration files of the collection interfaces (D-021) export those
/// interfaces and nothing else but members of built-in types.
///
/// The lists are pinned: a member file is an input of every workspace file that its import
/// lines do not name, the one exception to the zero-marker invariant, and the user decided
/// exactly how far it goes (D-021, 2026-11-16). Extending it is a question for the user.
#[test]
fn the_member_modules_declare_members_of_built_in_types() {
    let library = Library::bundled();
    assert_eq!(
        MEMBER_MODULES,
        [
            "prism/core/primitives",
            "prism/core/conversions",
            "prism/core/bits",
            "prism/collections/list",
            "prism/collections/iterator",
            "prism/collections/iterable",
            "prism/collections/collection",
            "prism/collections/set",
            "prism/collections/maps",
        ],
        "the member files are the user's decision (D-021 in docs/decision-log.md, 2026-11-16: \
         the twelve collection interfaces of six declaration files, beside the members of the \
         built-in types, and nothing else); a file added here would be read by every program \
         without an import line naming it, which only the user may decide"
    );
    assert_eq!(
        NAME_MODULES,
        [
            "prism/collections/iterator",
            "prism/collections/iterable",
            "prism/collections/collection",
            "prism/collections/list",
            "prism/collections/set",
            "prism/collections/maps",
        ],
        "the files whose names are in scope without an import are the user's decision \
         (D-021 in docs/decision-log.md, 2026-11-16): six declaration files, nothing else"
    );
    assert!(NAME_MODULES
        .iter()
        .all(|module| MEMBER_MODULES.contains(module)));
    // Every workspace file reads the members of the built-in types; the interfaces' files only
    // a file that can name one of them (the owner's decision of 2026-11-16 in
    // `kotlin-collections`: a program that names no collection pays nothing for them).
    assert_eq!(
        prism_library::MEMBERS_OF_BUILT_IN_TYPES,
        [
            "prism/core/primitives",
            "prism/core/conversions",
            "prism/core/bits",
        ]
    );
    for (source, names) in [
        ("fun main() { println(1) }", false),
        ("val xs: List<Int> = listOf()", true),
        ("fun f(m: MutableMap<Int, Int>) {}", true),
        ("fun f(s: Set<Int>) {}", true),
        ("fun f(i: Iterator<Int>) {}", true),
        ("fun f(c: Collection<Int>) {}", true),
        ("fun f(c: MutableIterable<Int>) {}", true),
        // A vararg parameter and an enum class's `entries` are lists the text does not name
        // (D12 of `kotlin-collections`).
        ("fun f(vararg xs: Int) {}", true),
        ("enum class Mode { On, Off }", true),
    ] {
        assert_eq!(
            prism_library::names_a_collection(source),
            names,
            "{}",
            source
        );
    }
    assert_eq!(
        prism_typechecker::intrinsics::MEMBER_MODULES,
        MEMBER_MODULES,
        "the checker's member files are the library's (D-021)"
    );
    assert_eq!(
        prism_typechecker::intrinsics::NAME_MODULES,
        NAME_MODULES,
        "the checker's built-in names come from the library's declaration files (D-021)"
    );
    let mut interfaces: Vec<String> = Vec::new();
    for module in MEMBER_MODULES {
        let source = &library.module(module).expect("a member module").source;
        let file = prism_parser::parse_source(source).expect("the module parses");
        let no_definition = |_: &str, _: &str| None;
        let abi = prism_abi::FileAbi::extract_with_origin(
            &file,
            module,
            &prism_abi::no_imports,
            &no_definition,
            true,
        )
        .expect("the module's ABI");
        let mut members = 0;
        for symbol in &abi.symbols {
            let receiver = match symbol {
                prism_abi::ExportedSymbol::Function {
                    receiver: Some(receiver),
                    ..
                } => prism_abi::receiver_constructor(&receiver.ty),
                prism_abi::ExportedSymbol::ExtensionProperty { receiver, .. } => {
                    prism_abi::receiver_constructor(receiver)
                }
                prism_abi::ExportedSymbol::Class { name, class, .. }
                    if NAME_MODULES.contains(module) && class.kind.is_interface() =>
                {
                    interfaces.push(name.clone());
                    continue;
                }
                prism_abi::ExportedSymbol::Function { name, .. } => panic!(
                    "{} exports the function '{}', which is not a member",
                    module, name
                ),
                other => panic!("{} exports {:?}, which is not a member", module, other),
            };
            // `List<T>` without its type arguments.
            let receiver = receiver.split('<').next().unwrap_or_default().to_string();
            assert!(
                [
                    "Byte", "Short", "Int", "Long", "Float", "Double", "Boolean", "Char", "String",
                    "List", "Any"
                ]
                .contains(&receiver.as_str()),
                "{} declares a member of '{}', which is not a built-in type",
                module,
                receiver
            );
            members += 1;
        }
        assert!(
            members > 0 || NAME_MODULES.contains(module),
            "{} declares no member",
            module
        );
    }
    interfaces.sort();
    assert_eq!(
        interfaces,
        [
            "Collection",
            "Iterable",
            "Iterator",
            "List",
            "Map",
            "Map.Entry",
            "MutableCollection",
            "MutableIterable",
            "MutableIterator",
            "MutableList",
            "MutableMap",
            "MutableMap.MutableEntry",
            "MutableSet",
            "Set",
        ],
        "the declaration member files give the collection interfaces of D-021 and nothing else"
    );
}

/// standard-library: "Declarations of the core module", "Conversions in the ABI of the core
/// module" and "Declarations of Any's members" (`uniform-words`), and compilation-and-abi: "The
/// ABI of a library module": the member modules export intrinsic and ordinary members, each
/// entry with its kind, and no external; changing an entry from intrinsic to ordinary changes
/// its file's ABI hash.
#[test]
fn declarations_of_the_core_module() {
    let library = Library::bundled();
    let source_of = |module: &str| -> String {
        library
            .module(module)
            .unwrap_or_else(|| panic!("no library file {}", module))
            .source
            .clone()
    };
    let abi_of = |module: &str, source: &str| {
        let file = prism_parser::parse_source(source).expect("the module parses");
        let no_definition = |_: &str, _: &str| None;
        prism_abi::FileAbi::extract_with_origin(
            &file,
            module,
            &prism_abi::no_imports,
            &no_definition,
            true,
        )
        .expect("the module's ABI")
    };
    let texts_of = |module: &str| -> BTreeSet<String> {
        abi_of(module, &source_of(module))
            .symbols
            .iter()
            .filter_map(prism_abi::ExportedSymbol::declaration_text)
            .collect()
    };
    for (module, declarations) in [
        (
            "prism/core/primitives",
            &[
                "public fun Int.toString(): String",
                "public intrinsic val String.length: Int",
                // standard-library: "Declarations of Any's members".
                "public fun Any.hashCode(): Int",
                "public fun Any.toString(): String",
                // standard-library: "Number members in the ABI of the core module".
                "public fun Long.toString(): String",
                "public fun Byte.toString(): String",
            ][..],
        ),
        (
            "prism/core/conversions",
            &[
                // standard-library: "Conversions in the ABI of the core module".
                "public intrinsic fun Int.toDouble(): Double",
                "public intrinsic fun Double.toInt(): Int",
                // standard-library: "Number members in the ABI of the core module".
                "public intrinsic fun Int.toLong(): Long",
                "public intrinsic fun Double.toFloat(): Float",
                "public intrinsic val Char.code: Int",
                "public intrinsic fun Int.toChar(): Char",
            ][..],
        ),
        (
            "prism/core/bits",
            &[
                // standard-library: "Number members in the ABI of the core module".
                "public intrinsic fun Long.shl(bitCount: Int): Long",
                "public intrinsic fun Int.and(other: Int): Int",
                "public intrinsic fun Long.inv(): Long",
                "public intrinsic fun Boolean.xor(other: Boolean): Boolean",
            ][..],
        ),
    ] {
        let texts = texts_of(module);
        for expected in declarations {
            assert!(
                texts.contains(*expected),
                "{} is missing from {}: {:?}",
                expected,
                module,
                texts
            );
        }
        assert!(
            !texts.iter().any(|text| text.contains("external")),
            "{:?}",
            texts
        );
    }
    // `/prism/core` declares the two output functions and nothing else (D5 of
    // `explicit-file-imports`): it is the import of `println`.
    assert_eq!(
        texts_of("prism/core").into_iter().collect::<Vec<_>>(),
        [
            "public intrinsic fun <T> print(value: &T): Unit",
            "public intrinsic fun <T> println(value: &T): Unit"
        ]
    );
    let conversions = source_of("prism/core/conversions");
    let ordinary = conversions.replace(
        "public intrinsic fun Int.toLong(): Long",
        "public fun Int.toLong(): Long = 0L",
    );
    assert_ne!(conversions, ordinary);
    assert_ne!(
        abi_of("prism/core/conversions", &conversions).abi_hash,
        abi_of("prism/core/conversions", &ordinary).abi_hash
    );
}

#[test]
fn the_embedded_modules_are_the_library_directory() {
    // Every `.prism` file of the directory and its subdirectories, by module path: the file
    // `compose/runtime/remember.prism` is the module `prism/compose/runtime/remember`.
    let mut on_disk = BTreeMap::new();
    let root = library_directory();
    let mut directories = vec![root.clone()];
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                directories.push(path);
            } else if path.extension().is_some_and(|e| e == "prism") {
                let relative = path.strip_prefix(&root).unwrap().with_extension("");
                let segments: Vec<String> = relative
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy().to_string())
                    .collect();
                on_disk.insert(
                    format!("prism/{}", segments.join("/")),
                    std::fs::read_to_string(&path).unwrap(),
                );
            }
        }
    }
    let embedded: BTreeMap<String, String> = MODULES
        .iter()
        .map(|(path, source)| (path.to_string(), source.to_string()))
        .collect();
    assert_eq!(
        embedded.keys().collect::<Vec<_>>(),
        on_disk.keys().collect::<Vec<_>>(),
        "MODULES must list every file of library/prism"
    );
    assert_eq!(embedded, on_disk);
    for module in MEMBER_MODULES {
        assert!(embedded.contains_key(*module), "{} is a module", module);
    }
}

/// An injected module breaking a rule fails the check: what the library test reports for the
/// bundled modules.
#[test]
fn a_wrong_external_fails_the_library_check() {
    let library = Library::with_modules(vec![(
        "prism/test".to_string(),
        "package prism\n\n// Writes an Int.\nexternal fun prism_rt_print_int(value: Double): Unit\n"
            .to_string(),
    )]);
    let error = prism_cli::check_library(&library).expect_err("the external is wrong");
    let rendered = error.render();
    assert!(rendered.contains("error[E6005]"), "{}", rendered);
    assert!(rendered.contains("prism/test.prism"), "{}", rendered);
}

/// The member files that give built-in names are ingested once per process (D26 of
/// `kotlin-collections`): the bundled ones can be (each of their declarations public, their
/// ingestion writing only the tables a file installs), and two programs whose member files
/// have the same ABIs, as two reloads of a `--watch` session, share one member scope and so
/// one set of tables. Were a member file to declare something that each file must ingest
/// itself, every file that names a collection would pay for it again.
#[test]
fn the_member_files_tables_are_built_once_per_process() {
    let dir = std::env::temp_dir().join(format!(
        "prism_shared_member_tables_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let scope_of = |source: &str| {
        let entry = dir.join("main.prism");
        std::fs::write(&entry, source).unwrap();
        let graph = prism_resolver::DependencyGraph::from_entries_with_library(
            &[&entry],
            Library::bundled(),
        )
        .unwrap();
        let (abis, _) = prism_pipeline::extract_abis(&graph)
            .unwrap_or_else(|error| panic!("{}", error.render()));
        abis.members
            .expect("a workspace file reads the member scope")
    };
    let first = scope_of("fun size(xs: List<Int>): Int = xs.size\nfun main() {}\n");
    let second = scope_of("fun first(xs: List<Int>): Int = xs[0]\nfun main() {}\n");
    assert!(first.shares_member_tables());
    assert!(std::sync::Arc::ptr_eq(&first, &second));
    std::fs::remove_dir_all(&dir).ok();
}

/// package-resolution: "A diagnostic in a library file".
#[test]
fn a_diagnostic_in_a_library_file_names_its_module_path() {
    let dir = std::env::temp_dir().join(format!(
        "prism_library_diagnostic_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.prism"),
        "import /prism/test\nfun main() {}\n",
    )
    .unwrap();
    let options = prism_cli::CheckOptions {
        library: std::sync::Arc::new(Library::with_modules(vec![(
            "prism/test".to_string(),
            "package prism\n// Gives a number.\npublic fun number(): Int = \"one\"\n".to_string(),
        )])),
        ..prism_cli::CheckOptions::default()
    };
    let error = prism_cli::check_path_with(&dir.join("main.prism"), &options)
        .expect_err("the library module has a type error");
    let rendered = error.render();
    assert!(rendered.contains("--> prism/test.prism:3:"), "{}", rendered);
    std::fs::remove_dir_all(&dir).ok();
}

/// package-resolution: "A diagnostic in a library file", for a syntax error: the diagnostic
/// shows the line of the embedded source, which is not on disk.
#[test]
fn a_syntax_error_in_a_library_file_shows_its_source() {
    let dir = std::env::temp_dir().join(format!(
        "prism_library_syntax_error_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.prism"),
        "import /prism/test\nfun main() {}\n",
    )
    .unwrap();
    let options = prism_cli::CheckOptions {
        library: std::sync::Arc::new(Library::with_modules(vec![(
            "prism/test".to_string(),
            "package prism\n// Gives a number.\npublic fun number(): Int = )\n".to_string(),
        )])),
        ..prism_cli::CheckOptions::default()
    };
    let error = prism_cli::check_path_with(&dir.join("main.prism"), &options)
        .expect_err("the library module does not parse");
    let rendered = error.render();
    assert!(rendered.contains("error[E2001]"), "{}", rendered);
    assert!(rendered.contains("--> prism/test.prism:3:"), "{}", rendered);
    assert!(
        rendered.contains("public fun number(): Int = )"),
        "the snippet shows the embedded source:\n{}",
        rendered
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// standard-library: "Signatures of the compose module" and "Signatures of the state
/// declarations", and compilation-and-abi: "The ABI of the compose module": the public
/// declarations of the files of `/prism/compose/runtime`, taken together.
#[test]
fn signatures_of_the_compose_module() {
    let abis = abis_of(&["prism/compose/runtime"]);
    let symbols = || abis.iter().flat_map(|abi| abi.symbols.iter());
    let texts: BTreeSet<String> = symbols()
        .filter_map(prism_abi::ExportedSymbol::declaration_text)
        .filter(|text| text.split(' ').any(|word| word == "public"))
        .collect();
    for expected in [
        "@DrivesComposition public fun composition(content: @Composable () -> Unit): Composition",
        "@DrivesComposition public fun Composition.setContent(content: @Composable () -> Unit): Unit",
        "@DrivesComposition public fun Composition.recompose(): Boolean",
        "public fun Composition.dump(): String",
        "public intrinsic inline compose fun <T> remember(calculation: () -> T): T",
        "public intrinsic inline compose fun key(value: Int, content: @Composable () -> Unit): Unit",
        "public intrinsic compose fun currentComposer(): Long",
        "public compose fun currentRecomposeScope(): RecomposeScope",
        "public fun RecomposeScope.invalidate(): Unit",
        // standard-library: "Signatures of the state library" (`state-objects`).
        "@TrackCaller public fun <T> mutableStateOf(value: T): MutableState<T>",
        "@TrackCaller public fun <T> mutableStateOf(value: T, policy: SnapshotMutationPolicy<T>): MutableState<T>",
        "@TrackCaller public fun <T> mutableStateListOf(vararg elements: T): SnapshotStateList<T>",
        "public fun <T> structuralEqualityPolicy(): SnapshotMutationPolicy<T>",
        "public fun <T> referentialEqualityPolicy(): SnapshotMutationPolicy<T>",
        "public fun <T> neverEqualPolicy(): SnapshotMutationPolicy<T>",
        "public compose fun SideEffect(effect: () -> Unit): Unit",
        "public intrinsic fun <T> keepForReaders(value: T, record: Long): Unit",
    ] {
        assert!(
            texts.contains(expected),
            "{} is missing from {:?}",
            expected,
            texts
        );
    }
    // No state declaration is intrinsic, observable or embedded: a state is an object of a
    // class (`state-objects`).
    assert!(
        !texts.iter().any(|text| (text.contains("intrinsic")
            || text.contains("@ObservableRead")
            || text.contains("@Embedded"))
            && text.contains("State")),
        "{:?}",
        texts
    );
    // The structs written in Prism, with their private fields (`compose-library-in-prism` D6
    // and D7), `Composition` a keeper; no state is a struct (`state-objects`).
    let mut structs: Vec<String> = symbols()
        .filter_map(|symbol| match symbol {
            prism_abi::ExportedSymbol::Struct {
                name,
                fields,
                field_visibilities,
                keeper,
                embedded,
                visibility: prism_ast::Visibility::Public,
                ..
            } => Some(format!(
                "{}{}{} {:?} {:?}",
                if *keeper { "@Keeper " } else { "" },
                name,
                embedded.map_or(String::new(), |index| format!(" @Embedded({})", index)),
                fields
                    .iter()
                    .map(|(name, _, ty)| format!("{}: {}", name, ty))
                    .collect::<Vec<_>>(),
                field_visibilities
            )),
            _ => None,
        })
        .collect();
    structs.sort_by(|a, b| {
        let name = |text: &str| text.trim_start_matches("@Keeper ").to_string();
        name(a).cmp(&name(b))
    });
    assert_eq!(
        structs,
        [
            "@Keeper Composition [\"handle: Long\"] [Private]",
            "RecomposeScope [\"word: Long\"] [Private]",
        ]
    );
    assert!(
        texts.contains(
            "public inline operator fun <T> State<T>.getValue(thisObj: Any?, property: KProperty<*>): T"
        ),
        "{:?}",
        texts
    );
    assert!(
        texts.contains(
            "@TrackCaller public inline operator fun <T> MutableState<T>.setValue(thisObj: Any?, property: KProperty<*>, value: T): Unit"
        ),
        "{:?}",
        texts
    );
    assert_eq!(texts.len(), 19, "{:?}", texts);
}

/// compilation-and-abi: "Adding caller tracking changes the ABI" (`library-state`).
#[test]
fn adding_caller_tracking_changes_the_abi() {
    let abi_of = |source: &str| {
        let file = prism_parser::parse_source(source).expect("the module parses");
        let no_definition = |_: &str, _: &str| None;
        prism_abi::FileAbi::extract_with_origin(
            &file,
            "prism/test",
            &prism_abi::no_imports,
            &no_definition,
            true,
        )
        .expect("the module's ABI")
    };
    let plain = abi_of("package prism\n\npublic fun f(): Int = 1\n");
    let tracked = abi_of("package prism\n\n@TrackCaller\npublic fun f(): Int = 1\n");
    assert_ne!(plain.abi_hash, tracked.abi_hash);
    let texts: Vec<String> = tracked
        .symbols
        .iter()
        .filter_map(prism_abi::ExportedSymbol::declaration_text)
        .collect();
    assert_eq!(texts, ["@TrackCaller public fun f(): Int"]);
}

/// `ui-toolkit` task 11.1 (updated by `shared-function-values`): `prism-ui`'s mirrors of
/// `Modifier` and `ModifierElement` read the offsets `prism dump-layout` gives the
/// declarations of `/prism/compose/ui/modifier`.
#[test]
fn the_modifier_mirrors_match_the_layout_of_the_ui_module() {
    let library = Library::bundled();
    let source = &library.module("prism/compose/ui/modifier").unwrap().source;
    let start = source
        .find("public data class Modifier internal constructor(")
        .expect("Modifier data class header in /prism/compose/ui/modifier");
    let end = start + source[start..].find(')').unwrap() + 1;
    let header = source[start..end]
        .replace(
            "public data class Modifier internal constructor(",
            "data class ModifierMirror(",
        )
        .replace("Modifier?", "ModifierMirror?");
    let directory =
        std::env::temp_dir().join(format!("prism-modifier-layout-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let entry = directory.join("main.prism");
    std::fs::write(
        &entry,
        format!(
            "import /prism/compose/ui/modifier\n{}\nfun count(m: ModifierMirror, e: ModifierElement): Int = 0\n",
            header
        ),
    )
    .unwrap();
    let layout = prism_cli::dump_layout(&entry)
        .unwrap_or_else(|error| panic!("no layout:\n{}", error.render()));
    std::fs::remove_dir_all(&directory).unwrap();
    use prism_ui::modifier::{ElementMirror, ModifierObjectMirror, ELEMENT_SIZE};
    use std::mem::{offset_of, size_of};
    assert_eq!(size_of::<ElementMirror>(), ELEMENT_SIZE);
    for expected in [
        format!(
            "enum prism/compose/ui/modifier::ModifierElement : Copy (size {}, align 8, tag u8 at 0)",
            ELEMENT_SIZE
        ),
        "class main::ModifierMirror (size 8, align 8, reference)".to_string(),
        format!(
            "contents of main::ModifierMirror (size {}, align 8)",
            size_of::<ModifierObjectMirror>()
        ),
        format!(
            "  count: Int at {}\n  head: ModifierElement? at {}\n  callback: Any? at {}\n  previous: Rc<ModifierMirror>? at {}\n",
            offset_of!(ModifierObjectMirror, count),
            offset_of!(ModifierObjectMirror, element_tag),
            offset_of!(ModifierObjectMirror, callback),
            offset_of!(ModifierObjectMirror, previous),
        ),
        format!(
            "nullable ModifierElement? (size {}, align 8, tag u8 at 0)\n  payload ModifierElement at {}\n",
            offset_of!(ModifierObjectMirror, callback) - offset_of!(ModifierObjectMirror, element_tag),
            offset_of!(ModifierObjectMirror, element) - offset_of!(ModifierObjectMirror, element_tag),
        ),
    ] {
        assert!(layout.contains(&expected), "{} in:\n{}", expected, layout);
    }
    let element = layout
        .split("enum prism/compose/ui/modifier::ModifierElement ")
        .nth(1)
        .expect("the element enum");
    let variants: Vec<&str> = element
        .lines()
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .map(str::trim)
        .collect();
    assert_eq!(variants.len(), prism_ui::modifier::PAYLOAD_OFFSETS.len());
    for (variant, (name, offsets)) in variants.iter().zip(prism_ui::modifier::PAYLOAD_OFFSETS) {
        let printed: Vec<usize> = variant
            .split(" at ")
            .skip(1)
            .map(|rest| {
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                digits.parse().unwrap()
            })
            .collect();
        assert!(variant.starts_with(name), "{} is {}", variant, name);
        assert_eq!(printed, offsets, "the payloads of {}", variant);
    }
}

/// `layout-primitive` task 3.2: `prism-ui`'s mirrors of the measurement protocol's structs
/// (`Constraints`, `MeasuredSize`, `MeasureScope`, `MeasureResult`, `ParentData`,
/// `MeasuredChild`, `LineProperties`, `Alignment`) have the sizes and field offsets `prism
/// dump-layout` gives their declarations, so that their field order cannot drift. `ParentData`,
/// `MeasuredSize`, `MeasuredChild` and `LineProperties` are not public (the first three are
/// `internal`, which a workspace file cannot name), so their declarations are copied out of the
/// library into the probe as structs of its own. `Measurable` and `Placeable` are an interface
/// and a class (D14 of `kotlin-collections`), which cross as words.
#[test]
fn the_measurement_mirrors_match_the_layout_of_the_library() {
    use prism_ui::runtime::{
        AlignmentMirror, ConstraintsMirror, LinePropertiesMirror, MeasureResultMirror,
        MeasureScopeMirror, MeasuredChildMirror, MeasuredSizeMirror, ParentDataMirror,
    };
    use std::mem::{offset_of, size_of};
    let library = Library::bundled();
    // A declaration of `module`, as a struct of the probe.
    let copy = |module: &str, declaration: &str| {
        let source = &library.module(module).unwrap().source;
        let start = source
            .find(declaration)
            .unwrap_or_else(|| panic!("{} in /{}", declaration, module));
        let end = start + source[start..].find('}').unwrap() + 1;
        let (_, rest) = source[start..end].split_once("struct").unwrap();
        format!("struct{}\n", rest)
    };
    let private = copy("prism/compose/ui/measurable", "internal struct ParentData")
        + &copy(
            "prism/compose/ui/measurable",
            "internal struct MeasuredSize",
        )
        + &copy(
            "prism/compose/ui/measurable",
            "internal struct MeasuredChild",
        )
        + &copy(
            "prism/compose/layout/row_column",
            "private struct LineProperties",
        );
    let directory =
        std::env::temp_dir().join(format!("prism-measure-layout-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let entry = directory.join("main.prism");
    std::fs::write(
        &entry,
        format!(
            "import /prism/compose/ui/alignment\nimport /prism/compose/ui/constraints\nimport /prism/compose/ui/measurable\nimport /prism/compose/ui/measure_scope\nimport /prism/compose/ui/placeable\n{}\nfun f(c: Constraints, z: MeasuredSize, s: MeasureScope, r: MeasureResult, d: ParentData, k: MeasuredChild, a: LineProperties, l: Alignment): Int = 0\n",
            private
        ),
    )
    .unwrap();
    let layout = prism_cli::dump_layout(&entry)
        .unwrap_or_else(|error| panic!("no layout:\n{}", error.render()));
    std::fs::remove_dir_all(&directory).unwrap();
    // The alignment is the largest field's, as for the Rust mirror (D10 of `numeric-tower`).
    let expect = |name: &str, size: usize, fields: &[(&str, &str, usize)]| {
        let align = if fields
            .iter()
            .any(|(_, ty, _)| matches!(*ty, "Long" | "Double"))
        {
            8
        } else {
            4
        };
        let mut text = format!("{} : Copy (size {}, align {})\n", name, size, align);
        for (field, ty, offset) in fields {
            text.push_str(&format!("  {}: {} at {}\n", field, ty, offset));
        }
        assert!(layout.contains(&text), "{} in:\n{}", text, layout);
    };
    expect(
        "struct prism/compose/ui/constraints::Constraints",
        size_of::<ConstraintsMirror>(),
        &[
            ("minWidth", "Int", offset_of!(ConstraintsMirror, min_width)),
            ("maxWidth", "Int", offset_of!(ConstraintsMirror, max_width)),
            (
                "minHeight",
                "Int",
                offset_of!(ConstraintsMirror, min_height),
            ),
            (
                "maxHeight",
                "Int",
                offset_of!(ConstraintsMirror, max_height),
            ),
        ],
    );
    expect(
        "struct main::MeasuredSize",
        size_of::<MeasuredSizeMirror>(),
        &[
            ("width", "Int", offset_of!(MeasuredSizeMirror, width)),
            ("height", "Int", offset_of!(MeasuredSizeMirror, height)),
        ],
    );
    expect(
        "struct prism/compose/ui/measure_scope::MeasureScope",
        size_of::<MeasureScopeMirror>(),
        &[
            ("node", "Long", offset_of!(MeasureScopeMirror, node)),
            ("element", "Int", offset_of!(MeasureScopeMirror, element)),
        ],
    );
    expect(
        "struct prism/compose/ui/measure_scope::MeasureResult",
        size_of::<MeasureResultMirror>(),
        &[
            ("width", "Int", offset_of!(MeasureResultMirror, width)),
            ("height", "Int", offset_of!(MeasureResultMirror, height)),
            ("node", "Long", offset_of!(MeasureResultMirror, node)),
            ("element", "Int", offset_of!(MeasureResultMirror, element)),
        ],
    );
    expect(
        "struct main::ParentData",
        size_of::<ParentDataMirror>(),
        &[
            ("weight", "Double", offset_of!(ParentDataMirror, weight)),
            ("alignment", "Int", offset_of!(ParentDataMirror, alignment)),
            ("fill", "Boolean", offset_of!(ParentDataMirror, fill)),
        ],
    );
    expect(
        "struct main::MeasuredChild",
        size_of::<MeasuredChildMirror>(),
        &[
            ("width", "Int", offset_of!(MeasuredChildMirror, width)),
            ("height", "Int", offset_of!(MeasuredChildMirror, height)),
            (
                "alignment",
                "Int",
                offset_of!(MeasuredChildMirror, alignment),
            ),
        ],
    );
    expect(
        "struct main::LineProperties",
        size_of::<LinePropertiesMirror>(),
        &[
            ("code", "Int", offset_of!(LinePropertiesMirror, code)),
            ("space", "Int", offset_of!(LinePropertiesMirror, space)),
            (
                "alignment",
                "Int",
                offset_of!(LinePropertiesMirror, alignment),
            ),
        ],
    );
    expect(
        "struct prism/compose/ui/alignment::Alignment",
        size_of::<AlignmentMirror>(),
        &[("code", "Int", offset_of!(AlignmentMirror, code))],
    );
}

/// standard-library: "The public UI declarations" (`compose-library-in-prism` D8 to D10): the
/// ABIs of the files of `/prism/compose/ui` export `runApp` (`run_app`) with a default for each
/// of its first three parameters, `HandlerId` (`handler_id`) without an `equals` operator (D10
/// of `shareable-handlers`), and the unit properties (`dp`, `text_unit`), and none of the
/// `internal` node layer (`node`) as public.
#[test]
fn the_public_ui_declarations() {
    use prism_abi::ExportedSymbol;
    use prism_ast::Visibility;
    let abis = abis_of(&["prism/compose/ui"]);
    let symbols = || abis.iter().flat_map(|abi| abi.symbols.iter());
    let declared_by = |name: &str| -> Vec<&str> {
        abis.iter()
            .filter(|abi| abi.symbols.iter().any(|symbol| symbol.name() == name))
            .map(|abi| abi.module.as_str())
            .collect()
    };
    assert_eq!(declared_by("runApp"), ["prism/compose/ui/run_app"]);
    assert_eq!(declared_by("HandlerId"), ["prism/compose/ui/handler_id"]);
    assert_eq!(declared_by("NodeId"), ["prism/compose/ui/node"]);
    let visibility = |symbol: &ExportedSymbol| match symbol {
        ExportedSymbol::Function { visibility, .. }
        | ExportedSymbol::Struct { visibility, .. }
        | ExportedSymbol::Enum { visibility, .. }
        | ExportedSymbol::Var { visibility, .. }
        | ExportedSymbol::Class { visibility, .. }
        | ExportedSymbol::ExtensionProperty { visibility, .. } => *visibility,
    };
    let run_app = symbols()
        .find_map(|symbol| match symbol {
            ExportedSymbol::Function { name, params, .. } if name == "runApp" => {
                Some((symbol, params))
            }
            _ => None,
        })
        .expect("runApp is exported");
    assert_eq!(
        run_app.0.declaration_text().unwrap(),
        "@DrivesComposition public fun runApp(title: &String, width: Int, height: Int, content: @Composable () -> Unit): Unit"
    );
    let defaults: Vec<bool> = run_app.1.iter().map(|p| p.default.is_some()).collect();
    assert_eq!(defaults, [true, true, true, false]);
    let public: Vec<String> = symbols()
        .filter(|symbol| visibility(symbol) == Visibility::Public)
        .filter_map(ExportedSymbol::declaration_text)
        .collect();
    for expected in ["public val Int.dp: Dp", "public val Int.sp: TextUnit"] {
        assert!(
            public.iter().any(|text| text == expected),
            "{} in {:?}",
            expected,
            public
        );
    }
    // A handler id is the word of its handle, compared as such: no `equals` operator (D10 of
    // `shareable-handlers`).
    assert!(
        !public.iter().any(|text| text.contains("HandlerId.equals")),
        "{:?}",
        public
    );
    // `HandlerId` is a public struct over an `internal` word (`compose-library-in-prism` D8):
    // the files of the library read it, and no program does.
    let handler = symbols()
        .find_map(|symbol| match symbol {
            ExportedSymbol::Struct {
                name,
                visibility,
                marker,
                fields,
                field_visibilities,
                ..
            } if name == "HandlerId" => Some((
                *visibility,
                *marker,
                fields.clone(),
                field_visibilities.clone(),
            )),
            _ => None,
        })
        .expect("HandlerId is exported");
    assert_eq!(handler.0, Visibility::Public);
    assert_eq!(handler.1, Some(prism_ast::TypeMarker::Copy));
    assert_eq!(handler.2.len(), 1);
    assert_eq!(handler.2[0].0, "word");
    assert_eq!(handler.3, [Visibility::Internal]);
    for hidden in ["NodeId", "Node", "LeafNode"] {
        let named = |symbol: &&ExportedSymbol| match symbol {
            ExportedSymbol::Struct { name, .. } | ExportedSymbol::Function { name, .. } => {
                name == hidden
            }
            _ => false,
        };
        assert!(symbols().any(|symbol| named(&symbol)), "{}", hidden);
        assert!(
            symbols()
                .filter(named)
                .all(|symbol| visibility(symbol) == Visibility::Internal),
            "{} is internal",
            hidden
        );
    }
}

/// ui: "The toolkit's handler parameters in the ABI" (D7 of `composable-arguments-outlive`): the
/// handlers of the toolkit's clickable, toggleable and editable components are function
/// references.
#[test]
fn the_toolkit_s_handler_parameters_in_the_abi() {
    let abis = abis_of(&["prism/compose/material3", "prism/compose/foundation"]);
    let texts: Vec<String> = abis
        .iter()
        .flat_map(|abi| abi.symbols.iter())
        .filter_map(prism_abi::ExportedSymbol::declaration_text)
        .collect();
    let declaration = |prefix: &str| -> &String {
        texts
            .iter()
            .find(|text| text.starts_with(prefix))
            .unwrap_or_else(|| panic!("no declaration starting with {} in {:#?}", prefix, texts))
    };
    for (prefix, parameter) in [
        ("public compose fun Button(", "onClick: () -> Unit"),
        ("public fun Modifier.clickable(", "onClick: () -> Unit"),
        (
            "public compose fun Checkbox(",
            "onCheckedChange: ((Boolean) -> Unit)?",
        ),
        (
            "public fun Modifier.toggleable(",
            "onValueChange: (Boolean) -> Unit",
        ),
        (
            "public compose fun TextField(",
            "onValueChange: (String) -> Unit",
        ),
        (
            "public compose fun BasicTextField(",
            "onValueChange: (String) -> Unit",
        ),
    ] {
        let text = declaration(prefix);
        assert!(text.contains(parameter), "{} lacks {}", text, parameter);
    }
    // `ui`: "The toolkit's callback parameters in the ABI" — no parameter of material3 or
    // foundation is a reference to a function type or `escaping`.
    for text in &texts {
        assert!(
            !text.contains("escaping"),
            "toolkit ABI still mentions escaping: {}",
            text
        );
        assert!(
            !text.contains("&("),
            "toolkit ABI still has a function reference parameter: {}",
            text
        );
    }
    // Also check `/prism/compose/ui/layout` and `/prism/compose/ui/layout_modifier`.
    let ui_abis = abis_of(&[
        "prism/compose/ui/layout",
        "prism/compose/ui/layout_modifier",
    ]);
    let ui_texts: Vec<String> = ui_abis
        .iter()
        .flat_map(|abi| abi.symbols.iter())
        .filter_map(prism_abi::ExportedSymbol::declaration_text)
        .collect();
    for text in &ui_texts {
        assert!(
            !text.contains("escaping"),
            "ui ABI mentions escaping: {}",
            text
        );
        assert!(
            !text.contains("&("),
            "ui ABI has a function reference parameter: {}",
            text
        );
    }
}

/// Whether the type text `text` names a state type, `State` or `MutableState`, anywhere: as
/// the type itself, behind a borrow or nullable, as a type argument or inside a function type.
fn names_a_state_type(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| word == "State" || word == "MutableState")
}

/// ui: "Toolkit composables take no state" (`hoisted-state`): no public composable of the
/// toolkit modules takes a `State` or a `MutableState`, in a parameter, its receiver or its
/// context; each takes values and event callbacks, as Compose's do.
#[test]
fn toolkit_composables_take_no_state() {
    assert!(names_a_state_type("MutableState<Int>"));
    assert!(names_a_state_type(
        "(prism/compose/runtime::State<Bool>) -> Unit"
    ));
    assert!(!names_a_state_type("&(String) -> Unit"));
    assert!(!names_a_state_type("StateHolder"));
    let abis = abis_of(&[
        "prism/compose/ui",
        "prism/compose/foundation",
        "prism/compose/layout",
        "prism/compose/material3",
    ]);
    let mut checked = Vec::new();
    for symbol in abis.iter().flat_map(|abi| abi.symbols.iter()) {
        let prism_abi::ExportedSymbol::Function {
            visibility: prism_ast::Visibility::Public,
            is_compose: true,
            receiver,
            context,
            name,
            params,
            ..
        } = symbol
        else {
            continue;
        };
        let mut types: Vec<String> = params
            .iter()
            .map(prism_abi::AbiParameter::signature_text)
            .collect();
        types.extend(receiver.iter().map(|receiver| receiver.ty.to_string()));
        types.extend(context.iter().map(|context| context.to_string()));
        for text in types {
            assert!(
                !names_a_state_type(&text),
                "the toolkit composable {} takes a state ({}): take its value and a \
                 callback instead",
                name,
                text
            );
        }
        checked.push(name.clone());
    }
    for expected in ["Text", "Column", "Box", "Button", "Checkbox", "TextField"] {
        assert!(
            checked.iter().any(|name| name == expected),
            "{} is among the checked composables {:?}",
            expected,
            checked
        );
    }
}

/// standard-library: "listOf is written in Prism" (D10 of `vararg`): an ordinary generic
/// function with a vararg, which the intrinsic catalog no longer lists.
#[test]
fn list_of_is_written_in_prism() {
    let source = MODULES
        .iter()
        .find(|(path, _)| *path == "prism/collections/list_of")
        .map(|(_, source)| *source)
        .expect("the file of listOf");
    assert!(
        source.contains("\npublic fun <T> listOf(vararg elements: T): List<T> = elements\n"),
        "collections/list_of declares listOf in Prism"
    );
    assert!(prism_typechecker::intrinsics::CATALOG
        .iter()
        .all(|intrinsic| intrinsic.name != "listOf"));
}

/// standard-library: "Misused fact annotations in the library". Each of the four is `E4029`,
/// naming the rule it breaks.
#[test]
fn misused_fact_annotations_in_the_library() {
    let library = Library::with_modules(vec![(
        "prism/test".to_string(),
        "package prism\n\n\
         @Asserts public fun a(n: Int): Unit {}\n\
         @Asserts public fun b(): Unit {}\n\
         @TrueForNull public fun c(s: &String?): Int = 1\n\
         @TrueForNull public fun d(s: String): Boolean = true\n\
         @Asserts public fun fine(value: Boolean): Unit {}\n\
         @Asserts public fun <T> present(value: &T?): Unit {}\n\
         @TrueForNull public fun empty(s: &String?): Boolean = true\n"
            .to_string(),
    )]);
    let error = prism_cli::check_library(&library).expect_err("four annotations are misused");
    let rendered = error.render();
    assert_eq!(rendered.matches("error[E4029]").count(), 4, "{}", rendered);
    assert_eq!(
        rendered
            .matches("'@Asserts' applies only to a function whose first parameter is a 'Boolean', a nullable ('T?') or a reference to one ('&T?')")
            .count(),
        2,
        "{}",
        rendered
    );
    assert!(
        rendered.contains("'@TrueForNull' applies only to a function that returns 'Boolean'"),
        "{}",
        rendered
    );
    assert!(
        rendered.contains(
            "'@TrueForNull' applies only to a function whose first parameter is a nullable ('T?') or a reference to one ('&T?')"
        ),
        "{}",
        rendered
    );
}

/// What differs between `image` and the bundled library compiled from its sources in this
/// process, one line per file: a file without an entry, or each output of an entry that is not
/// byte for byte the fresh compilation's (`standard-library`, "The Precompiled Library Matches
/// Its Sources").
fn differences_from_sources(image: &prism_pipeline::image::LibraryImage) -> Vec<String> {
    let graph = prism_resolver::DependencyGraph::from_library(Library::bundled()).unwrap();
    let (abis, definitions) =
        prism_pipeline::extract_abis(&graph).unwrap_or_else(|error| panic!("{}", error.render()));
    let mut linker = prism_codegen::Linker::new().unwrap();
    let mut differences = Vec::new();
    for cluster in graph.topological_order() {
        for path in &cluster.files {
            let fresh = prism_pipeline::image::compile_library_file(
                &graph,
                &abis,
                &definitions,
                &mut linker,
                path,
            )
            .unwrap_or_else(|error| panic!("{}", error.render()));
            let Some(entry) = image
                .entry(&fresh.module)
                .and_then(|entry| entry.to_module())
            else {
                differences.push(format!("{}: no entry", fresh.module));
                continue;
            };
            for (output, same) in [
                ("source", entry.source == fresh.source),
                ("package", entry.package == fresh.package),
                ("imports", entry.imports == fresh.imports),
                ("ABI hash", entry.abi_hash == fresh.abi_hash),
                ("ABI", entry.abi == fresh.abi),
                ("headers", entry.headers == fresh.headers),
                ("definitions", entry.definitions == fresh.definitions),
                (
                    "initializer hashes",
                    entry.initializers == fresh.initializers,
                ),
                ("summary", entry.summary == fresh.summary),
                ("records", entry.records == fresh.records),
                ("unit", entry.unit == fresh.unit),
                ("links", entry.links == fresh.links),
            ] {
                if !same {
                    differences.push(format!("{}: {}", fresh.module, output));
                }
            }
        }
    }
    differences
}

/// The codec of a file's ABI (D8 of `precompiled-library`) round-trips every bundled library
/// file exactly: the decoded ABI equals the one Phase 1 extracts, its hash computed again is the
/// extracted hash, and a truncated encoding decodes to nothing. With the exhaustive matches of
/// `prism_mir::abi_codec`, a field added to the ABI's types cannot be left out of the image.
#[test]
fn every_library_abi_round_trips_its_encoding() {
    let graph = prism_resolver::DependencyGraph::from_library(Library::bundled()).unwrap();
    let (abis, _) =
        prism_pipeline::extract_abis(&graph).unwrap_or_else(|error| panic!("{}", error.render()));
    assert_eq!(abis.len(), MODULES.len());
    for (path, abi) in abis.iter() {
        let bytes = prism_mir::codec::encode(abi);
        let decoded: prism_abi::FileAbi = prism_mir::codec::decode(&bytes)
            .unwrap_or_else(|| panic!("{} does not decode", path.display()));
        assert_eq!(&decoded, abi, "{}", path.display());
        assert_eq!(decoded.computed_hash(), abi.abi_hash, "{}", path.display());
        assert_eq!(prism_mir::codec::encode(&decoded), bytes);
        for length in [0, bytes.len() / 2, bytes.len() - 1] {
            assert!(
                prism_mir::codec::decode::<prism_abi::FileAbi>(&bytes[..length]).is_none(),
                "{} at {}",
                path.display(),
                length
            );
        }
    }
}

/// What the shipped image gives Phase 1 is what Phase 1 extracts from the sources: a program
/// whose library files are all taken from the image has the ABIs and type definitions of one
/// that parses them all (D8 of `precompiled-library`).
#[test]
fn the_image_s_phase_one_is_the_sources() {
    let image = prism_cli::shipped_library_image().expect("the build script built an image");
    let graph = prism_resolver::DependencyGraph::from_library(Library::bundled()).unwrap();
    let (abis, definitions) = prism_pipeline::extract_abis(&graph).unwrap();
    let (served_abis, served_definitions) =
        prism_pipeline::extract_abis_with(&graph, Some(image)).unwrap();
    assert_eq!(served_abis.files, abis.files);
    assert_eq!(served_definitions, definitions);
}

/// standard-library: "The shipped library is the library": every bundled file has an entry in
/// the precompiled library this binary ships, for this process's target, and each entry is
/// byte for byte what compiling the file from its embedded source gives.
#[test]
fn the_shipped_library_is_the_library() {
    let image = prism_cli::shipped_library_image().expect("the build script built an image");
    let target = prism_codegen::isa::target_identity().unwrap();
    assert!(image.is_for(&target), "{}", image.target_identity());
    assert_eq!(image.modules().count(), MODULES.len());
    let differences = differences_from_sources(image);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// The comparison of "The shipped library is the library" names an entry one byte of whose
/// unit was changed.
#[test]
fn a_changed_entry_is_not_the_library() {
    let image = prism_cli::shipped_library_image().unwrap();
    let unit = image.entry("prism/core/pair").unwrap().unit;
    let offset = unit.as_ptr() as usize - prism_library_image::IMAGE.as_ptr() as usize;
    let mut bytes = prism_library_image::IMAGE.to_vec();
    bytes[offset + unit.len() / 2] ^= 1;
    let changed = prism_pipeline::image::LibraryImage::parse(Box::leak(bytes.into_boxed_slice()))
        .expect("an image");
    assert_eq!(
        differences_from_sources(&changed),
        vec!["prism/core/pair: unit".to_string()]
    );
}

/// standard-library: "A broken library module is compiled at run time": the builder leaves
/// out a module with a type error and every module that imports it, and a program that reaches
/// it reports the error at the module's path, as without a precompiled library.
#[test]
fn a_broken_library_module_is_compiled_at_run_time() {
    let pair = &Library::bundled().module("prism/core/pair").unwrap().source;
    let broken = std::sync::Arc::new(Library::with_modules(vec![(
        "prism/core/pair".to_string(),
        format!("{}\npublic fun broken(): Int = \"text\"\n", pair),
    )]));
    let (bytes, left_out) = prism_pipeline::image::build_library_image(&broken).unwrap();
    let left_out: BTreeSet<String> = left_out.into_iter().map(|file| file.module).collect();
    // `pair` and every file that imports it, directly or not.
    let graph = prism_resolver::DependencyGraph::from_library(&broken).unwrap();
    let mut expected = BTreeSet::from(["prism/core/pair".to_string()]);
    loop {
        let before = expected.len();
        for node in graph.nodes.values() {
            if node.direct_imports.iter().any(|import| {
                expected.contains(&prism_pipeline::module_path(
                    graph.get_node(import).unwrap(),
                ))
            }) {
                expected.insert(prism_pipeline::module_path(node));
            }
        }
        if expected.len() == before {
            break;
        }
    }
    assert!(expected.contains("prism/collections/map_of"));
    assert_eq!(left_out, expected);
    let image = prism_pipeline::image::LibraryImage::parse(Box::leak(bytes.into_boxed_slice()))
        .expect("an image");
    assert_eq!(image.modules().count(), MODULES.len() - expected.len());

    let directory =
        std::env::temp_dir().join(format!("prism_broken_library_{}", std::process::id()));
    std::fs::create_dir_all(directory.join("app")).unwrap();
    let entry = directory.join("app/main.prism");
    std::fs::write(
        &entry,
        "package app\nimport /prism/collections/map_of\nfun main() {}\n",
    )
    .unwrap();
    let error_with = |image| {
        let options = prism_cli::RunOptions {
            library: std::sync::Arc::clone(&broken),
            library_image: image,
            ..prism_cli::RunOptions::default()
        };
        match prism_cli::compile_program_with(&entry, &options) {
            Ok(_) => panic!("the broken module compiled"),
            Err(error) => error.render(),
        }
    };
    let with_image = error_with(Some(&*Box::leak(Box::new(image))));
    assert!(
        with_image.contains("prism/core/pair.prism"),
        "{}",
        with_image
    );
    assert_eq!(with_image, error_with(None));
    std::fs::remove_dir_all(&directory).ok();
}

/// ui, "The toolkit's layouts read their children without a cast" (the owner's decision 1 of
/// `kotlin-collections` after its tasks 5.1 to 5.3): the policies of `Box`, `Row`, `Column`,
/// `Surface` and `Spacer` are lent their children's own `NodeMeasurable`s, so no toolkit
/// policy's body casts or tests a measurable, which cost the resize frame a class test per child.
#[test]
fn the_toolkit_s_layouts_read_their_children_without_a_cast() {
    for file in [
        "compose/layout/box",
        "compose/layout/row_column",
        "compose/layout/row",
        "compose/layout/column",
        "compose/layout/spacer",
        "compose/material3/surface",
    ] {
        let path = library_directory().join(format!("{}.prism", file));
        let source = std::fs::read_to_string(&path).unwrap();
        let code: String = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for word in [" as ", " as? ", " is ", " !is "] {
            assert!(
                !code.contains(word),
                "{} holds `{}`: its policy reads its lent NodeMeasurables directly",
                file,
                word.trim()
            );
        }
        if file != "compose/layout/row_column" {
            assert!(
                source.contains("ToolkitLayoutNode(") || source.contains("ToolkitLeafLayoutNode("),
                "{} registers its policy as a toolkit layout's",
                file
            );
        }
    }
}

/// `count-optimizer` D5, the proof obligation "no Rust code writes a `val` property of a Prism
/// object after construction": the properties of Prism classes that the runtimes and the
/// backend's hand-written code write into, each of which must be declared `var`. A value read
/// through a `val` property is lent to a call without a count, which a write behind the
/// compiler's back would turn into a use after free.
///
/// The table is the inventory of 2026-11-20 (every raw store of `prism-runtime`, `prism-ui`,
/// `prism-compose`, `prism-desktop`, `prism-object` and of the backend outside the lowering of
/// assignments): the one class whose layout Rust mirrors is `ArrayList`
/// (`prism_object::ArrayListContents`), written by `prism_runtime::array::array_list_refill`
/// for the toolkit's lent lists. Everything else Rust writes is a header, an array's
/// elements, a box, a list value, an environment, a slot or a `Copy` struct behind an
/// out-pointer. Add a row with any new write into a class's contents (a new field of the
/// mirror, whose size `prism-object`'s own test pins, is one).
#[test]
fn the_properties_rust_writes_are_vars() {
    const WRITTEN: &[(&str, &str, &str)] = &[
        (
            "collections/array_list.prism",
            "storage",
            "array_list_refill",
        ),
        (
            "collections/array_list.prism",
            "length",
            "array_list_refill",
        ),
        (
            "collections/array_list.prism",
            "modifications",
            "array_list_refill",
        ),
        ("core/exceptions.prism", "location", "ObjectAllocate"),
    ];
    for (file, property, writer) in WRITTEN {
        let source = std::fs::read_to_string(library_directory().join(file))
            .unwrap_or_else(|error| panic!("{}: {}", file, error));
        let declared_var = source.lines().any(|line| {
            let line = line.trim_start();
            let declaration = line
                .strip_prefix("internal var ")
                .or_else(|| line.strip_prefix("public var "))
                .or_else(|| line.strip_prefix("private var "))
                .or_else(|| line.strip_prefix("var "));
            declaration.is_some_and(|rest| {
                rest.strip_prefix(property)
                    .is_some_and(|after| after.starts_with(':') || after.starts_with(' '))
            })
        });
        assert!(
            declared_var,
            "`{}` of {} is written by `{}` and must be declared `var`",
            property, file, writer
        );
    }
}

/// D1 and D9 of `exceptions-surface`: `/prism/core/exceptions` is imported explicitly, so a
/// program that does not import it neither checks nor links it.
#[test]
fn a_program_without_exceptions_does_not_link_the_exceptions_module() {
    let directory =
        std::env::temp_dir().join(format!("prism_no_exceptions_link_{}", std::process::id()));
    std::fs::create_dir_all(directory.join("app")).unwrap();
    let entry = directory.join("app/main.prism");
    std::fs::write(
        &entry,
        "package app\nimport /prism/core\nfun main() { println(1) }\n",
    )
    .unwrap();
    let compiled = prism_cli::compile_program_with(&entry, &prism_cli::RunOptions::default())
        .expect("compiles");
    let has_exceptions = compiled
        .files
        .iter()
        .any(|(path, _)| path.to_string_lossy().contains("prism/core/exceptions"));
    std::fs::remove_dir_all(&directory).ok();
    assert!(
        !has_exceptions,
        "prism/core/exceptions was linked into a program that did not import it"
    );
}

/// ui: "Content Parameters the Composition Keeps Are Not Inline", and `shared-function-values`
/// task 4.4: higher-order library operators are `inline`, `sortBy`/`sortedBy` mark `selector`
/// `crossinline`, and composables that keep their `content` (`Column`, `Row`, `Box`, `Layout`,
/// `Button`, `Surface`, `runApp`) are not `inline`.
#[test]
fn inline_modifiers_of_the_library() {
    let is_inline = |module: &str, name: &str| {
        let abis =
            prism_cli::library_abis(&[module]).unwrap_or_else(|error| panic!("{}", error.render()));
        abis.iter()
            .flat_map(|abi| abi.symbols.iter())
            .any(|symbol| {
                matches!(
                    symbol,
                    prism_abi::ExportedSymbol::Function {
                        name: n, is_inline: true, ..
                    } if n == name
                )
            })
    };
    for (module, name) in [
        ("prism/collections/for_each", "forEach"),
        ("prism/collections/map", "map"),
        ("prism/collections/filter", "filter"),
        ("prism/collections/fold", "fold"),
        ("prism/collections/sum_of", "sumOf"),
        ("prism/collections/sort_in_place", "sortBy"),
        ("prism/collections/sorted", "sortedBy"),
        ("prism/text/is_blank", "ifEmpty"),
        ("prism/text/is_blank", "ifBlank"),
        ("prism/compose/runtime/remember", "remember"),
        ("prism/compose/runtime/key", "key"),
        ("prism/compose/ui/measure_scope", "layout"),
        ("prism/core/preconditions", "require"),
        ("prism/core/preconditions", "requireNotNull"),
        ("prism/core/preconditions", "check"),
        ("prism/core/preconditions", "checkNotNull"),
        ("prism/core/preconditions", "use"),
    ] {
        assert!(
            is_inline(module, name),
            "{} in {} must be declared `inline`",
            name,
            module
        );
    }
    for (module, name) in [
        ("prism/compose/layout/column", "Column"),
        ("prism/compose/layout/row", "Row"),
        ("prism/compose/layout/box", "Box"),
        ("prism/compose/ui/layout", "Layout"),
        ("prism/compose/material3/button", "Button"),
        ("prism/compose/material3/surface", "Surface"),
        ("prism/compose/ui/run_app", "runApp"),
    ] {
        assert!(
            !is_inline(module, name),
            "{} in {} keeps its content and must not be `inline`",
            name,
            module
        );
    }
}

/// D4 and D9 of `exceptions-surface`: `try`/`finally` without `catch` does not pull in
/// `/prism/core/exceptions`.
#[test]
fn a_program_with_try_finally_without_catch_does_not_link_the_exceptions_module() {
    let directory = std::env::temp_dir().join(format!(
        "prism_try_finally_no_exceptions_link_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(directory.join("app")).unwrap();
    let entry = directory.join("app/main.prism");
    std::fs::write(
        &entry,
        "package app\nimport /prism/core\nfun main() { try { println(1) } finally { println(2) } }\n",
    )
    .unwrap();
    let compiled = prism_cli::compile_program_with(&entry, &prism_cli::RunOptions::default())
        .expect("compiles");
    let has_exceptions = compiled
        .files
        .iter()
        .any(|(path, _)| path.to_string_lossy().contains("prism/core/exceptions"));
    std::fs::remove_dir_all(&directory).ok();
    assert!(
        !has_exceptions,
        "prism/core/exceptions was linked into a try/finally program without catch"
    );
}

/// `code-generation` ("Protected call in try IR") and D9 of `exceptions-surface`:
/// `try { work() } catch (e: Exception) { 0 }` calls its outlined `try` body through
/// `prism_rt_protected_call` and, because `e` is unused, never calls `materializeRuntimeError`.
#[test]
fn protected_call_in_try_ir_and_unused_catch_omits_materialize() {
    let directory = std::env::temp_dir().join(format!("prism_try_clif_ir_{}", std::process::id()));
    std::fs::create_dir_all(directory.join("app")).unwrap();
    let entry = directory.join("app/main.prism");
    std::fs::write(
        &entry,
        concat!(
            "package app\n",
            "import /prism/core/exceptions\n",
            "fun work(): Int = 1\n",
            "fun unusedCatch(): Int = try { work() } catch (e: Exception) { 0 }\n",
            "fun usedCatch(): Int = try { work() } catch (e: Exception) { if (e.message == null) 0 else 1 }\n",
        ),
    )
    .unwrap();
    let ir = prism_cli::dump_clif(&entry).expect("dump-clif succeeds");
    std::fs::remove_dir_all(&directory).ok();
    assert!(
        ir.contains("app/main::unusedCatch#try0"),
        "expected outlined try body in CLIF IR:\n{}",
        ir
    );
    assert!(
        ir.contains("prism_rt_protected_call"),
        "expected prism_rt_protected_call in CLIF IR:\n{}",
        ir
    );
    // Split IR per function so we verify unusedCatch never calls materializeRuntimeError while
    // usedCatch does.
    let function_ir = |symbol: &str| -> &str {
        let header = format!("function {}\n", symbol);
        let start = ir
            .find(&header)
            .unwrap_or_else(|| panic!("no {} in:\n{}", header, ir));
        let rest = &ir[start..];
        let end = rest.find("\n\nfunction ").unwrap_or(rest.len());
        &rest[..end]
    };
    let unused_ir = function_ir("app/main::unusedCatch");
    assert!(
        unused_ir.contains("prism_rt_protected_call"),
        "unusedCatch must call prism_rt_protected_call:\n{}",
        unused_ir
    );
    assert!(
        !unused_ir.contains("materializeRuntimeError"),
        "D9: unusedCatch must not materialize a RuntimeError:\n{}",
        unused_ir
    );
    let used_ir = function_ir("app/main::usedCatch");
    assert!(
        used_ir.contains("materializeRuntimeError"),
        "usedCatch must call materializeRuntimeError:\n{}",
        used_ir
    );
}

/// D7 of `exceptions-surface`: `require`/`check`/`requireNotNull`/`checkNotNull` with a capturing
/// `lazyMessage` lambda are `inline`, so passing them a true condition / non-null value allocates
/// zero heap objects across 1,000 iterations.
#[test]
fn require_lazy_message_allocates_nothing_when_true() {
    let directory =
        std::env::temp_dir().join(format!("prism_preconditions_alloc_{}", std::process::id()));
    std::fs::create_dir_all(directory.join("app")).unwrap();
    let entry = directory.join("app/main.prism");
    std::fs::write(
        &entry,
        concat!(
            "package app\n",
            "import /prism/core/preconditions\n",
            "fun main() {\n",
            "    var i = 0\n",
            "    val label = \"item\"\n",
            "    val s: String? = \"ok\"\n",
            "    while (i < 1000) {\n",
            "        require(i >= 0) { \"$label $i\" }\n",
            "        check(i < 2000) { \"$label $i\" }\n",
            "        val v = requireNotNull(s) { \"$label $i\" }\n",
            "        val w = checkNotNull(s) { \"$label $i\" }\n",
            "        if (v.length != w.length) return\n",
            "        i += 1\n",
            "    }\n",
            "}\n",
        ),
    )
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .env("PRISM_INSTRUCTION_STATS", "1")
        .args(["run", "--timings", "--check-allocations"])
        .arg(&entry)
        .output()
        .expect("failed to run prism");
    std::fs::remove_dir_all(&directory).ok();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}", stderr);
    assert!(
        stderr.contains("timing: instructions of main "),
        "expected timing stats in:\n{}",
        stderr
    );
    // `run.rs` omits `timing: allocations of main` when `allocations_made == 0`.
    let allocations: u64 = stderr
        .lines()
        .find_map(|line| line.strip_prefix("timing: allocations of main "))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    assert_eq!(
        allocations, 0,
        "expected 0 allocations when preconditions hold across 1,000 iterations:\n{}",
        stderr
    );
}
