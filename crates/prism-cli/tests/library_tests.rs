//! The bundled library's own checks (the `standard-library` spec, "The Library Passes Its Own
//! Checks"; D13 of `standard-library`): every embedded file passes the compiler's checks and
//! compiles, every external matches the runtime's entry point, every file is formatted, the
//! member files declare members of built-in types only, the embedded file list is exactly the
//! library directory, and each file declares the package its directory names (D13 of
//! `packages-and-imports`).

use prism_library::{Library, MEMBER_FILES, MODULES};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The library's sources: the top-level `library` of the repository (D5 of
/// `explicit-library`), laid out as a workspace under the reserved roots.
fn library_directory() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library")
}

/// The ABIs of the library files `files`, as a program reaching them sees them.
fn abis_of(files: &[&str]) -> Vec<prism_abi::FileAbi> {
    let abis = prism_cli::library_abis(files).unwrap_or_else(|error| panic!("{}", error.render()));
    assert_eq!(
        abis.len(),
        files.len(),
        "every file of {:?} is bundled",
        files
    );
    abis
}

/// The files that took over the former modules `modules` (`prism/compose/ui`).
fn files_of(modules: &[&str]) -> Vec<&'static str> {
    modules
        .iter()
        .flat_map(|module| prism_library::legacy_module(module).expect("a former module"))
        .copied()
        .collect()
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
            "{} is not formatted: run `prism fmt library`",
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
                "internal ",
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

/// The member files declare the members of the built-in types (D2 of `explicit-library`, D3
/// of `core-library-in-prism`, "Member Files" of `packages-and-imports`): every extension they
/// export, plain or intrinsic, function or property, has a built-in receiver, since the
/// checker puts each of them above every extension, and they export nothing else.
#[test]
fn the_member_files_declare_members_of_built_in_types() {
    assert_eq!(
        MEMBER_FILES,
        ["kotlin/Primitives", "kotlin/collections/List"]
    );
    assert_eq!(MEMBER_FILES, prism_typechecker::intrinsics::MEMBER_FILES);
    for (module, abi) in MEMBER_FILES.iter().zip(abis_of(MEMBER_FILES)) {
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
                other => panic!("{} exports {:?}, which is not a member", module, other),
            };
            // `List<T>` without its type arguments.
            let receiver = receiver.split('<').next().unwrap_or_default().to_string();
            assert!(
                ["Int", "Double", "Boolean", "Char", "String", "List", "Any"]
                    .contains(&receiver.as_str()),
                "{} declares a member of '{}', which is not a built-in type",
                module,
                receiver
            );
            members += 1;
        }
        assert!(members > 0, "{} declares no member", module);
    }
}

/// standard-library: "Declarations of the core module", "Conversions in the ABI of the core
/// module" and "Declarations of Any's members" (`uniform-words`), and compilation-and-abi: "The
/// ABI of a library module": the member files export intrinsic and ordinary members, each
/// entry with its kind, and no external; changing an entry from intrinsic to ordinary changes
/// its file's ABI hash.
#[test]
fn declarations_of_the_core_module() {
    let library = Library::bundled();
    let abi_of = |module: &str, source: &str| {
        let file = prism_parser::parse_source(source).expect("the file parses");
        let no_definition = |_: &str, _: &str| None;
        prism_abi::FileAbi::extract_with_origin(
            &file,
            module,
            &prism_abi::no_imports,
            &no_definition,
            true,
        )
        .expect("the file's ABI")
    };
    let source_of = |module: &str| &library.module(module).expect("a member file").source;
    let texts: BTreeSet<String> = MEMBER_FILES
        .iter()
        .flat_map(|module| abi_of(module, source_of(module)).symbols)
        .filter_map(|symbol| symbol.declaration_text())
        .collect();
    for expected in [
        "public fun Int.toString(): String",
        "public intrinsic val String.length: Int",
        "public intrinsic val <T> List<T>.size: Int",
        "public fun <T> List<T>.isEmpty(): Boolean",
        "public val <T> List<T>.indices: Range",
        "public intrinsic mut fun <T> List<T>.add(element: T): Unit",
        // standard-library: "Conversions in the ABI of the core module".
        "public intrinsic fun Int.toDouble(): Double",
        "public intrinsic fun Double.toInt(): Int",
        // standard-library: "Declarations of Any's members".
        "public fun Any.hashCode(): Int",
        "public fun Any.toString(): String",
    ] {
        assert!(
            texts.contains(expected),
            "{} is missing from {:?}",
            expected,
            texts
        );
    }
    assert!(
        !texts.iter().any(|text| text.contains("external")),
        "{:?}",
        texts
    );
    let list = "kotlin/collections/List";
    let ordinary = abi_of(
        list,
        &source_of(list).replace(
            "public intrinsic mut fun <T> List<T>.add(element: T): Unit",
            "public mut fun <T> List<T>.add(element: T): Unit {}",
        ),
    );
    assert_ne!(abi_of(list, source_of(list)).abi_hash, ordinary.abi_hash);
}

#[test]
fn the_embedded_modules_are_the_library_directory() {
    // Every `.prism` file of the directory and its subdirectories, by module path: the file
    // `kotlin/io/Console.prism` is the module `kotlin/io/Console`.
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
                on_disk.insert(segments.join("/"), std::fs::read_to_string(&path).unwrap());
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
        "MODULES must list every file of library/"
    );
    assert_eq!(embedded, on_disk);
    for module in MEMBER_FILES {
        assert!(embedded.contains_key(*module), "{} is a file", module);
    }
    // The former modules name files of the library, and each file took over one of them.
    let mut legacy: Vec<&str> = prism_library::LEGACY_MODULES
        .iter()
        .flat_map(|(_, files)| files.iter().copied())
        .collect();
    legacy.sort_unstable();
    assert_eq!(legacy, embedded.keys().collect::<Vec<_>>());
}

/// standard-library: "The library is checked by the compiler's tests": each file declares the
/// package its directory names, under one of the reserved roots (D13 of
/// `packages-and-imports`).
#[test]
fn every_file_declares_its_directory_s_package() {
    for (path, source) in MODULES {
        let file = prism_parser::parse_source(source).expect("the file parses");
        let package = file
            .package
            .as_ref()
            .unwrap_or_else(|| panic!("{} declares no package", path))
            .path
            .join("/");
        let (directory, _) = path.rsplit_once('/').expect("a file of a directory");
        assert_eq!(package, directory, "the package of {}", path);
        let root = path.split('/').next().unwrap();
        assert!(
            prism_library::is_reserved_root(root),
            "{} is under no reserved root",
            path
        );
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
/// declarations", and compilation-and-abi: "The ABI of the compose module".
#[test]
fn signatures_of_the_compose_module() {
    // The files that took over `/prism/compose/runtime`: the runtime and the state list.
    let abis = abis_of(&files_of(&["prism/compose/runtime"]));
    let symbols = || abis.iter().flat_map(|abi| abi.symbols.iter());
    let texts: BTreeSet<String> = symbols()
        .filter_map(prism_abi::ExportedSymbol::declaration_text)
        .collect();
    for expected in [
        "@DrivesComposition public fun composition(content: @Composable () -> Unit): Composition",
        "@DrivesComposition public fun Composition.setContent(content: @Composable () -> Unit): Unit",
        "@DrivesComposition public fun Composition.recompose(): Boolean",
        "public fun Composition.dump(): String",
        "public intrinsic compose fun <T> remember(calculation: () -> T): T",
        "public intrinsic compose fun key(value: Int, content: @Composable () -> Unit): Unit",
        "public intrinsic compose fun currentComposer(): Int",
        "public compose fun currentRecomposeScope(): RecomposeScope",
        "public fun RecomposeScope.invalidate(): Unit",
        // standard-library: "Signatures of the state library" (`library-state`).
        "@TrackCaller public fun <T> mutableStateOf(value: T): MutableState<T>",
        "@ObservableRead @TrackCaller public val <T> State<T>.value: &T",
        "@ObservableRead @TrackCaller public var <T> MutableState<T>.value: &T",
        "@TrackCaller public fun <T> MutableState<T>.update(transform: (&T) -> T): Unit",
        "@TrackCaller public fun <T> mutableStateListOf(vararg elements: T): SnapshotStateList<T>",
        "public compose fun SideEffect(effect: &() -> Unit): Unit",
        "public intrinsic fun <T> keepForReaders(value: T, record: Int): Unit",
    ] {
        assert!(
            texts.contains(expected),
            "{} is missing from {:?}",
            expected,
            texts
        );
    }
    // No state declaration is intrinsic (`library-state`).
    assert!(
        !texts
            .iter()
            .any(|text| text.contains("intrinsic") && text.contains("State")),
        "{:?}",
        texts
    );
    // The structs written in Prism, with their private fields (`compose-library-in-prism` D6
    // and D7), `Composition` a keeper, `MutableState` embedding its `State` (`library-state`).
    let mut structs: Vec<String> = symbols()
        .filter_map(|symbol| match symbol {
            prism_abi::ExportedSymbol::Struct {
                name,
                fields,
                field_visibilities,
                keeper,
                embedded,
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
    structs.sort();
    // The state list is in `snapshots`, as Compose's is, so the fields its members read and
    // the observer record it shares with `State` are `internal` (D14 of
    // `packages-and-imports`): hidden from programs, visible across the library's packages.
    assert_eq!(
        structs,
        [
            "@Keeper Composition [\"handle: Int\"] [Private]",
            "MutableState @Embedded(0) [\"state: State<T>\"] [Private]",
            // A field without a modifier is as visible as its struct, here the library.
            "Observer [\"word: Int\"] [Public]",
            "RecomposeScope [\"word: Int\"] [Private]",
            "SnapshotStateList [\"items: List<T>\", \"length: Int\", \"observer: Observer\"] [Internal, Internal, Internal]",
            "State [\"stored: Rc<T>\", \"observer: Observer\"] [Private, Private]",
        ]
    );
    assert_eq!(texts.len(), 30, "{:?}", texts);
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

/// `ui-toolkit` task 11.1: `prism-ui`'s mirrors of `Modifier`, `ModifierElements` and
/// `ModifierElement` read the offsets `prism dump-layout` gives the declarations of
/// `androidx/compose/ui/Modifier`.
#[test]
fn the_modifier_mirrors_match_the_layout_of_the_ui_module() {
    let directory =
        std::env::temp_dir().join(format!("prism-modifier-layout-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let entry = directory.join("main.prism");
    std::fs::write(
        &entry,
        "import /prism/compose/ui\nfun count(m: Modifier, e: ModifierElement): Int = 0\n",
    )
    .unwrap();
    let layout = prism_cli::dump_layout(&entry)
        .unwrap_or_else(|error| panic!("no layout:\n{}", error.render()));
    std::fs::remove_dir_all(&directory).unwrap();
    for (line, expected) in [
        (
            "struct androidx/compose/ui/Modifier::Modifier",
            "(size 648, align 8)",
        ),
        (
            "struct androidx/compose/ui/Modifier::ModifierElements",
            "(size 320, align 8)",
        ),
        (
            "enum androidx/compose/ui/Modifier::ModifierElement",
            "(size 40, align 8, tag u8 at 0)",
        ),
    ] {
        assert!(
            layout.contains(&format!("{} : Copy {}", line, expected)),
            "{} {} in:\n{}",
            line,
            expected,
            layout
        );
    }
    assert!(layout.contains("  first: ModifierElements at 8\n  second: ModifierElements at 328\n"));
    let element = layout
        .split("enum androidx/compose/ui/Modifier::ModifierElement ")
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
/// (`Constraints`, `Measurable`, `Placeable`, `MeasureScope`, `MeasureResult`, `ParentData`,
/// `MeasuredChild`, `LineProperties`, `Alignment`) have the sizes and field offsets `prism
/// dump-layout` gives their declarations, so that their field order cannot drift. `ParentData`,
/// `MeasuredChild` and `LineProperties` are not public, so their declarations are copied out
/// of the library's files into the probe as structs of its own.
#[test]
fn the_measurement_mirrors_match_the_layout_of_the_library() {
    use prism_ui::runtime::{
        AlignmentMirror, ConstraintsMirror, LinePropertiesMirror, MeasurableMirror,
        MeasureResultMirror, MeasureScopeMirror, MeasuredChildMirror, ParentDataMirror,
        PlaceableMirror,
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
    let private = copy(
        "androidx/compose/ui/layout/Layout",
        "internal struct ParentData",
    ) + &copy(
        "androidx/compose/ui/layout/Layout",
        "internal struct MeasuredChild",
    ) + &copy(
        "androidx/compose/foundation/layout/Layout",
        "private struct LineProperties",
    );
    let directory =
        std::env::temp_dir().join(format!("prism-measure-layout-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let entry = directory.join("main.prism");
    std::fs::write(
        &entry,
        format!(
            "import /prism/compose/ui\nimport /prism/compose/layout\n{}\nfun f(c: Constraints, m: Measurable, p: Placeable, s: MeasureScope, r: MeasureResult, d: ParentData, k: MeasuredChild, a: LineProperties, l: Alignment): Int = 0\n",
            private
        ),
    )
    .unwrap();
    let layout = prism_cli::dump_layout(&entry)
        .unwrap_or_else(|error| panic!("no layout:\n{}", error.render()));
    std::fs::remove_dir_all(&directory).unwrap();
    let expect = |name: &str, size: usize, fields: &[(&str, &str, usize)]| {
        let mut text = format!("{} : Copy (size {}, align 8)\n", name, size);
        for (field, ty, offset) in fields {
            text.push_str(&format!("  {}: {} at {}\n", field, ty, offset));
        }
        assert!(layout.contains(&text), "{} in:\n{}", text, layout);
    };
    expect(
        "struct androidx/compose/ui/unit/Units::Constraints",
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
        "struct androidx/compose/ui/layout/Layout::Measurable",
        size_of::<MeasurableMirror>(),
        &[
            ("node", "Int", offset_of!(MeasurableMirror, node)),
            ("element", "Int", offset_of!(MeasurableMirror, element)),
        ],
    );
    expect(
        "struct androidx/compose/ui/layout/Layout::MeasureScope",
        size_of::<MeasureScopeMirror>(),
        &[
            ("node", "Int", offset_of!(MeasureScopeMirror, node)),
            ("element", "Int", offset_of!(MeasureScopeMirror, element)),
        ],
    );
    expect(
        "struct androidx/compose/ui/layout/Layout::Placeable",
        size_of::<PlaceableMirror>(),
        &[
            ("node", "Int", offset_of!(PlaceableMirror, node)),
            ("element", "Int", offset_of!(PlaceableMirror, element)),
            ("width", "Int", offset_of!(PlaceableMirror, width)),
            ("height", "Int", offset_of!(PlaceableMirror, height)),
        ],
    );
    expect(
        "struct androidx/compose/ui/layout/Layout::MeasureResult",
        size_of::<MeasureResultMirror>(),
        &[
            ("width", "Int", offset_of!(MeasureResultMirror, width)),
            ("height", "Int", offset_of!(MeasureResultMirror, height)),
            ("node", "Int", offset_of!(MeasureResultMirror, node)),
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
        "struct androidx/compose/ui/Modifier::Alignment",
        size_of::<AlignmentMirror>(),
        &[("code", "Int", offset_of!(AlignmentMirror, code))],
    );
}

/// standard-library: "The public UI declarations" (`compose-library-in-prism` D8 to D10): the
/// ABIs of the files that took over `/prism/compose/ui` export `runApp` with a default for
/// each of its first three parameters, `HandlerId` without an `equals` operator (D10 of
/// `shareable-handlers`), and the unit properties, and the node layer as `internal`
/// declarations, which no program sees (D14 of `packages-and-imports`).
#[test]
fn the_public_ui_declarations() {
    use prism_abi::ExportedSymbol;
    use prism_ast::Visibility;
    let abis = abis_of(&[
        "prism/compose/ui/App",
        "androidx/compose/ui/Modifier",
        "androidx/compose/ui/node/Nodes",
        "androidx/compose/ui/unit/Units",
    ]);
    let symbols = || abis.iter().flat_map(|abi| abi.symbols.iter());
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
    // `HandlerId` is a public struct over an `internal` word (`compose-library-in-prism` D8).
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
        let found: Vec<&ExportedSymbol> = symbols().filter(named).collect();
        assert!(!found.is_empty(), "{} is declared", hidden);
        assert!(
            found
                .iter()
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
    let abis = abis_of(&files_of(&[
        "prism/compose/material3",
        "prism/compose/foundation",
    ]));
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
        ("public compose fun Button(", "onClick: &() -> Unit"),
        ("public fun Modifier.clickable(", "onClick: &() -> Unit"),
        (
            "public compose fun Checkbox(",
            "onCheckedChange: &(Boolean) -> Unit",
        ),
        (
            "public fun Modifier.toggleable(",
            "onValueChange: &(Boolean) -> Unit",
        ),
        (
            "public compose fun TextField(",
            "onValueChange: &(String) -> Unit",
        ),
        (
            "public compose fun BasicTextField(",
            "onValueChange: &(String) -> Unit",
        ),
    ] {
        let text = declaration(prefix);
        assert!(text.contains(parameter), "{} lacks {}", text, parameter);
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
    assert!(names_a_state_type("&MutableState<Int>"));
    assert!(names_a_state_type(
        "(androidx/compose/runtime/Runtime::State<Bool>) -> Unit"
    ));
    assert!(!names_a_state_type("&(String) -> Unit"));
    assert!(!names_a_state_type("StateHolder"));
    let modules = [
        "prism/compose/ui",
        "prism/compose/foundation",
        "prism/compose/layout",
        "prism/compose/material3",
    ];
    let abis = abis_of(&files_of(&modules));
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
        .find(|(path, _)| *path == "kotlin/collections/Collections")
        .map(|(_, source)| *source)
        .expect("the file of the list helpers");
    assert!(
        source.contains("\npublic fun <T> listOf(vararg elements: T): List<T> = elements\n"),
        "collections declares listOf in Prism"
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
