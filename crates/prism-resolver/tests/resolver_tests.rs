//! Integration and acceptance test suite for `prism-resolver`.
//!
//! Conforms strictly to `openspec/specs/package-resolution/spec.md` and
//! `openspec/specs/system-invariants/spec.md`.

use prism_ast::{ImportDecl, ImportKind, Span};
use prism_resolver::{
    candidate_target_path, discover_root, discover_root_from_segments, scan_directory,
    DependencyGraph, ResolveError,
};
use std::path::{Path, PathBuf};

/// Helper RAII test directory for disk-backed fixtures.
struct TestWorkspace {
    root: PathBuf,
}

impl TestWorkspace {
    fn new(test_name: &str) -> Self {
        let unique = format!(
            "prism_resolver_{}_{}_{}",
            test_name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&root).expect("failed to create test workspace root");
        Self { root }
    }

    fn write_file(&self, rel_path: &str, content: &str) -> PathBuf {
        let full_path = self.root.join(rel_path);
        if let Some(parent) = full_path.parent() {
            std::fs::create_dir_all(parent).expect("failed to create parent dir");
        }
        std::fs::write(&full_path, content).expect("failed to write test file");
        full_path
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 1: Standard Nested Package Root Discovery
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_1_standard_nested_package_pure_path() {
    // Scenario "Matching nested package declaration": /demo/app/ui/views.prism with package app.ui ==> Root is /demo
    let source_path = Path::new("/demo/app/ui/views.prism");
    let pkg_segments = vec!["app", "ui"];

    let root = discover_root_from_segments(source_path, &pkg_segments)
        .expect("pure-path discovery should succeed");
    assert_eq!(root, Path::new("/demo"));
}

#[test]
fn test_fixture_1_standard_nested_package_disk() {
    let ws = TestWorkspace::new("fixture1");
    let file = ws.write_file(
        "app/ui/views.prism",
        "package app.ui\npublic fun render() {}\n",
    );

    let content = std::fs::read_to_string(&file).unwrap();
    let ast = prism_parser::parse_source(&content).unwrap();
    let root = discover_root(&file, ast.package.as_ref()).expect("discovery should succeed");

    assert_eq!(root, ws.path());
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 2: Root File Root Discovery (Empty Package)
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_2_root_file_pure_path() {
    // Scenario "Root-level file with empty package": /demo/main.prism with no package statement ==> Root is /demo
    let source_path = Path::new("/demo/main.prism");
    let empty_pkg: Vec<&str> = vec![];

    let root = discover_root_from_segments(source_path, &empty_pkg)
        .expect("empty package at root should succeed");
    assert_eq!(root, Path::new("/demo"));
}

#[test]
fn test_fixture_2_root_file_disk() {
    let ws = TestWorkspace::new("fixture2");
    let file = ws.write_file("main.prism", "fun main() {}\n");

    let content = std::fs::read_to_string(&file).unwrap();
    let ast = prism_parser::parse_source(&content).unwrap();
    let root =
        discover_root(&file, ast.package.as_ref()).expect("root file discovery should succeed");

    assert_eq!(root, ws.path());
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 3: Leading Slash Root Import
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_3_leading_slash_root_import() {
    // Scenario "Root-anchored import with leading slash": From /demo/app/ui/views.prism: import /core/fmt ==> /demo/core/fmt.prism
    let ws = TestWorkspace::new("fixture3");
    let views = ws.write_file(
        "app/ui/views.prism",
        "package app.ui\nimport /core/fmt\npublic fun render() {}\n",
    );
    let fmt = ws.write_file("core/fmt.prism", "package core\npublic fun println() {}\n");

    let views_content = std::fs::read_to_string(&views).unwrap();
    let views_ast = prism_parser::parse_source(&views_content).unwrap();
    assert_eq!(views_ast.imports.len(), 1);

    let resolved = prism_resolver::resolve_import(&views, &views_ast.imports[0], ws.path())
        .expect("root-anchored import should resolve");

    assert_eq!(resolved, fmt);
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 4: Sibling Import
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_4_sibling_import() {
    // Scenario "Sibling import without leading slash": From /demo/app/ui/views.prism: import widgets ==> /demo/app/ui/widgets.prism
    let ws = TestWorkspace::new("fixture4");
    let views = ws.write_file(
        "app/ui/views.prism",
        "package app.ui\nimport widgets\npublic fun render() {}\n",
    );
    let widgets = ws.write_file(
        "app/ui/widgets.prism",
        "package app.ui\npackage fun button() {}\n",
    );

    let views_content = std::fs::read_to_string(&views).unwrap();
    let views_ast = prism_parser::parse_source(&views_content).unwrap();
    assert_eq!(views_ast.imports.len(), 1);

    let resolved = prism_resolver::resolve_import(&views, &views_ast.imports[0], ws.path())
        .expect("sibling import should resolve");

    assert_eq!(resolved, widgets);
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 5: Directory Mismatch Rejection (E1001)
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_5_directory_mismatch_pure_path() {
    // Scenario "Directory path does not match declared package": /demo/app/ui/views.prism with package app.models ==> Returns E1001
    let source_path = Path::new("/demo/app/ui/views.prism");
    let mismatch_pkg = vec!["app", "models"];

    let err = discover_root_from_segments(source_path, &mismatch_pkg)
        .expect_err("should reject package-directory mismatch");

    assert_eq!(err.code(), "E1001");
    match err {
        ResolveError::PackagePathMismatch {
            declared_package,
            expected_suffix,
            ..
        } => {
            assert_eq!(declared_package, "app.models");
            assert_eq!(expected_suffix, "app/models");
        }
        _ => panic!("expected PackagePathMismatch variant"),
    }
}

#[test]
fn test_fixture_5_directory_mismatch_disk() {
    let ws = TestWorkspace::new("fixture5");
    let file = ws.write_file("app/ui/views.prism", "package app.models\n");

    let content = std::fs::read_to_string(&file).unwrap();
    let ast = prism_parser::parse_source(&content).unwrap();

    let err = discover_root(&file, ast.package.as_ref())
        .expect_err("should reject package-directory mismatch on disk");
    assert_eq!(err.code(), "E1001");
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 6: Import-Directed Isolation
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_6_import_directed_isolation() {
    // Scenario "Unimported sibling files ignored": compiling /demo/app/main.prism, which only
    // imports widgets.prism, outlines the unimported /demo/app/draft.prism for its package's
    // index and does not parse it: the error in its body is not reported.
    let ws = TestWorkspace::new("fixture6");
    let main = ws.write_file(
        "app/main.prism",
        "package app\nimport widgets\nfun main() {}\n",
    );
    let widgets = ws.write_file("app/widgets.prism", "package app\nfun button() {}\n");

    // An unimported draft whose body does not parse, but whose declarations are delimited.
    let draft = ws.write_file(
        "app/draft.prism",
        "package app\npackage fun draft(): Int { return 1 + }\n",
    );

    let graph = DependencyGraph::from_entry(&main).expect("graph build should succeed");

    assert_eq!(workspace_len(&graph), 2);
    assert!(graph.get_node(&main).is_some());
    assert!(graph.get_node(&widgets).is_some());
    assert!(graph.get_node(&draft).is_none());
    let outlined: Vec<&Path> = graph.outlined_files().collect();
    assert_eq!(outlined, vec![draft.as_path()]);
}

/// package-resolution: "A sibling that cannot be outlined": a file of a referenced package
/// whose declarations cannot be delimited fails every program that references the package.
#[test]
fn a_sibling_that_cannot_be_outlined() {
    let ws = TestWorkspace::new("unoutlined");
    let main = ws.write_file("app/main.prism", "package app\nfun main(): Int = 1\n");
    let draft = ws.write_file(
        "app/draft.prism",
        "!!! THIS IS COMPLETELY BROKEN SYNTAX &&& !!!",
    );
    match DependencyGraph::from_entry(&main).expect_err("the package does not outline") {
        ResolveError::Parse { path, error, .. } => {
            assert_eq!(path, draft);
            assert_eq!(error.code, "E2001");
        }
        other => panic!("{}", other),
    }
}

/// package-resolution: "A declaration of another file of the package" and "A file is reached
/// through a name": a name resolves into the file of the package that declares it, which is
/// reached; a file none of whose names is mentioned is outlined only.
#[test]
fn a_file_is_reached_through_a_name() {
    let ws = TestWorkspace::new("reached_by_name");
    let main = ws.write_file(
        "app/main.prism",
        "package app\nfun main(): Int = button()\n",
    );
    let widgets = ws.write_file(
        "app/widgets.prism",
        "package app\npackage fun button(): Int = 1\nfun secret(): Int = 2\n",
    );
    let extra = ws.write_file(
        "app/extra.prism",
        "package app\npackage fun unused(): Int = 2\n",
    );
    let graph = DependencyGraph::from_entry(&main).unwrap();
    assert_eq!(workspace_len(&graph), 2);
    let node = graph.get_node(&main).unwrap();
    assert_eq!(node.dependencies, vec![widgets.clone()]);
    assert!(node.path_imports.is_empty());
    let button = node.candidates("button");
    assert_eq!(button.len(), 1);
    assert_eq!(button[0].level, prism_resolver::LEVEL_PACKAGE);
    assert_eq!(button[0].file, widgets);
    // A private name is no candidate, and a name nothing declares has none.
    assert!(node.candidates("secret").is_empty());
    assert!(node.candidates("main").is_empty());
    assert!(graph.get_node(&extra).is_none());
}

/// package-resolution: "Two files of a package that use each other": the files form one
/// cluster, with no import.
#[test]
fn two_files_of_a_package_that_use_each_other() {
    let ws = TestWorkspace::new("package_cycle");
    let a = ws.write_file(
        "app/a.prism",
        "package app\npackage fun ping(n: Int): Int = if (n == 0) 0 else pong(n - 1)\n",
    );
    let b = ws.write_file(
        "app/b.prism",
        "package app\npackage fun pong(n: Int): Int = ping(n)\n",
    );
    let graph = DependencyGraph::from_entry(&a).unwrap();
    assert!(graph.is_cyclic());
    let sccs = workspace_sccs(&graph);
    assert_eq!(sccs.len(), 1);
    assert_eq!(sccs[0].files, vec![a, b]);
}

/// package-resolution: "Unreferenced packages are not read": building the graph of a file
/// lists the directories of the packages it references once each, reads each of their files
/// once, and never lists another package's directory.
#[test]
fn unreferenced_packages_are_not_read() {
    let ws = TestWorkspace::new("directory_reads");
    let main = ws.write_file(
        "app/main.prism",
        "package app\nimport lib.shout\nfun f(): Int = shout() + shout() + local()\n\
         fun local(): Int = shout()\n",
    );
    let text = ws.write_file(
        "lib/text.prism",
        "package lib\npublic fun shout(): Int = 1\n",
    );
    for index in 0..1000 {
        ws.write_file(
            &format!("big/file{}.prism", index),
            "package big\npublic fun shout(): Int = 2\n",
        );
    }
    let mut store = prism_resolver::SourceStore::new();
    let graph = DependencyGraph::from_entry_with(&main, &mut store).unwrap();
    assert_eq!(workspace_len(&graph), 2);
    assert_eq!(graph.get_node(&main).unwrap().dependencies, vec![text]);
    let listed = store.directories_read();
    let count = |directory: &str| {
        listed
            .iter()
            .filter(|path| **path == ws.root.join(directory))
            .count()
    };
    assert_eq!(count("app"), 1, "{:?}", listed);
    assert_eq!(count("lib"), 1, "{:?}", listed);
    assert_eq!(count("big"), 0, "{:?}", listed);
    // The two files are read once each and parsed once each. `lib/text.prism` was outlined
    // for the index of `lib` before the name resolved into it; its content was read once.
    assert_eq!(store.reads(), 2);
    assert_eq!(store.parses(), 2);
    assert_eq!(store.outlines(), 1);
}

/// The files of a referenced package that the program does not reach are read and outlined
/// once each, whatever the number of names that resolve into the package.
#[test]
fn the_files_of_a_referenced_package_are_outlined_once() {
    let ws = TestWorkspace::new("outline_reads");
    let mut body = String::from("package app\nimport lib.*\nfun f(): Int = 0");
    for index in 0..8 {
        body.push_str(&format!(" + name{}()", index));
    }
    let main = ws.write_file("app/main.prism", &format!("{}\n", body));
    for index in 0..40 {
        ws.write_file(
            &format!("lib/file{}.prism", index),
            &format!("package lib\npublic fun name{}(): Int = 1\n", index),
        );
    }
    let mut store = prism_resolver::SourceStore::new();
    let graph = DependencyGraph::from_entry_with(&main, &mut store).unwrap();
    // The entry and the eight files it mentions a name of.
    assert_eq!(workspace_len(&graph), 9);
    assert_eq!(graph.outlined_files().count(), 32);
    assert_eq!(store.reads(), 41, "each file is read once");
    assert_eq!(store.parses(), 9);
    assert_eq!(
        store.outlines(),
        40,
        "the entry is parsed before its package is indexed"
    );
    assert_eq!(store.directories_read().len(), 3, "the root, app and lib");
}

/// The error of the graph of `entry`, with its code.
fn graph_error(entry: &Path) -> (String, String) {
    let error = DependencyGraph::from_entry(entry).expect_err("the graph does not build");
    (error.code().to_string(), error.to_string())
}

/// package-resolution: "A name declared by two files", in each form: two values, a value and
/// a function, and two types.
#[test]
fn a_name_declared_by_two_files() {
    for (form, first, second) in [
        (
            "values",
            "package val helper: Int = 1",
            "package val helper: Int = 1",
        ),
        (
            "value",
            "public val helper: Int = 1",
            "package fun helper(): Int = 1",
        ),
        (
            "type",
            "public struct helper { val n: Int }",
            "public enum helper { A }",
        ),
    ] {
        let ws = TestWorkspace::new(&format!("two_files_{}", form));
        ws.write_file("app/a.prism", &format!("package app\n{}\n", first));
        ws.write_file("app/b.prism", &format!("package app\n{}\n", second));
        let main = ws.write_file("app/main.prism", "package app\nfun main() {}\n");
        let (code, message) = graph_error(&main);
        assert_eq!(code, "E1009", "{}: {}", form, message);
        for part in ["helper", "a.prism", "b.prism", "the package 'app'"] {
            assert!(message.contains(part), "{}: {}", form, message);
        }
    }
}

/// package-resolution: "Functions of one name in two files": functions of one name, and
/// extensions of one name and receiver, are overloads whatever their files, so the package's
/// index is built; those of equal parameter types are found by the type checker where a call
/// fits both (`E4012`).
#[test]
fn functions_of_one_name_in_two_files() {
    for (form, first, second) in [
        (
            "functions",
            "package fun helper(x: Int): Int = 1",
            "package fun helper(x: String): Int = 2",
        ),
        (
            "equal",
            "package fun helper(): Int = 1",
            "package fun helper(): Int = 2",
        ),
        (
            "extensions",
            "package fun Int.helper(): Int = 1",
            "package fun Int.helper(times: Int): Int = 2",
        ),
    ] {
        let ws = TestWorkspace::new(&format!("overloads_in_two_files_{}", form));
        let a = ws.write_file("app/a.prism", &format!("package app\n{}\n", first));
        let b = ws.write_file("app/b.prism", &format!("package app\n{}\n", second));
        let graph = DependencyGraph::from_entries(&[&a, &b]).unwrap();
        assert_eq!(workspace_len(&graph), 2, "{}", form);
    }
}

/// package-resolution: "Private names and extensions of different receivers do not clash".
#[test]
fn private_names_and_extensions_of_different_receivers_do_not_clash() {
    let ws = TestWorkspace::new("no_clash");
    let a = ws.write_file(
        "app/a.prism",
        "package app\nfun helper(): Int = 1\npackage fun Int.label(): String = \"i\"\n",
    );
    let b = ws.write_file(
        "app/b.prism",
        "package app\nfun helper(): Int = 2\npackage fun String.label(): String = \"s\"\n",
    );
    let graph = DependencyGraph::from_entries(&[&a, &b]).unwrap();
    assert_eq!(workspace_len(&graph), 2);
}

/// package-resolution: "A struct and a value of one name in two files": a companion value is
/// declared in its struct's file.
#[test]
fn a_struct_and_a_value_of_one_name_in_two_files() {
    let ws = TestWorkspace::new("split_companion");
    let a = ws.write_file(
        "app/a.prism",
        "package app\npackage struct Gap : Copy { val size: Int }\n",
    );
    let b = ws.write_file("app/b.prism", "package app\npackage val Gap: Int = 0\n");
    let error = DependencyGraph::from_entries(&[&a, &b]).expect_err("a clash");
    assert_eq!(error.code(), "E1009");
    // In one file they are a struct and its companion value.
    let ws = TestWorkspace::new("companion");
    let both = ws.write_file(
        "app/a.prism",
        "package app\npackage struct Gap : Copy { val size: Int }\npackage val Gap: Int = 0\n",
    );
    DependencyGraph::from_entry(&both).unwrap();
}

/// package-resolution: "A stray file in a referenced package": a file of a referenced
/// directory that declares another package fails the program, whether or not it is used.
#[test]
fn a_stray_file_in_a_referenced_package() {
    let ws = TestWorkspace::new("stray");
    let main = ws.write_file("app/main.prism", "package app\nfun main() {}\n");
    let old = ws.write_file("app/old.prism", "package legacy\nfun f() {}\n");
    match DependencyGraph::from_entry(&main).expect_err("a stray file") {
        ResolveError::PackageHeterogeneity {
            file,
            declared_package,
            expected_package,
            ..
        } => {
            assert_eq!(file, old);
            assert_eq!(declared_package, "legacy");
            assert_eq!(expected_package, "app");
        }
        other => panic!("{}", other),
    }
}

/// package-resolution: "Importing one name", "Importing a package", "An aliased import" and
/// "An import that names nothing": what each form brings, by level.
#[test]
fn package_imports_resolve_by_level() {
    let ws = TestWorkspace::new("import_forms");
    let text = ws.write_file(
        "lib/text.prism",
        "package lib\npublic fun shout(): Int = 1\npublic fun whisper(): Int = 2\n\
         fun hidden(): Int = 3\n",
    );
    let names = ws.write_file(
        "app/names.prism",
        "package app\npackage fun shout(): Int = 4\n",
    );
    let levels = |imports: &str, mention: &str| -> Vec<(u8, PathBuf, String)> {
        let main = ws.write_file(
            "app/main.prism",
            &format!("package app\n{}\nfun f(): Int = {}()\n", imports, mention),
        );
        let graph = DependencyGraph::from_entry(&main).unwrap();
        graph
            .get_node(&main)
            .unwrap()
            .candidates(mention)
            .iter()
            .map(|c| (c.level, c.file.clone(), c.declared.clone()))
            .collect()
    };
    // One name: the import, then the package's own declaration of it.
    assert_eq!(
        levels("import lib.shout", "shout"),
        vec![
            (1, text.clone(), "shout".to_string()),
            (2, names.clone(), "shout".to_string())
        ]
    );
    assert!(levels("import lib.shout", "whisper").is_empty());
    // A star import brings every name, below the package.
    assert_eq!(
        levels("import lib.*", "shout"),
        vec![
            (2, names.clone(), "shout".to_string()),
            (3, text.clone(), "shout".to_string())
        ]
    );
    assert_eq!(
        levels("import lib.*", "whisper"),
        vec![(3, text.clone(), "whisper".to_string())]
    );
    // An alias brings the name under the alias alone.
    assert_eq!(
        levels("import lib.whisper as yell", "yell"),
        vec![(1, text.clone(), "whisper".to_string())]
    );
    assert!(levels("import lib.whisper as yell", "whisper").is_empty());

    for (import, part) in [
        (
            "import lib.nothing",
            "the package 'lib' declares no 'nothing'",
        ),
        ("import nowhere.thing", "there is no package 'nowhere'"),
        ("import nowhere.*", "there is no package 'nowhere'"),
        (
            "import lib.hidden",
            "'hidden' is private to 'lib/text.prism'",
        ),
    ] {
        let main = ws.write_file(
            "app/main.prism",
            &format!("package app\n{}\nfun f(): Int = 1\n", import),
        );
        let (code, message) = graph_error(&main);
        assert_eq!(code, "E1010", "{}: {}", import, message);
        assert!(message.contains(part), "{}: {}", import, message);
    }
}

/// package-resolution: "A root-anchored import beside a package import" and "An unused
/// root-anchored import still checks its file": a path import is an edge whether or not a name
/// of its file is mentioned.
#[test]
fn a_path_import_is_an_edge_without_a_mention() {
    let ws = TestWorkspace::new("path_edge");
    let text = ws.write_file(
        "lib/text.prism",
        "package lib\npublic fun shout(): Int = 1\n",
    );
    let main = ws.write_file(
        "app/main.prism",
        "package app\nimport /lib/text\nimport lib.shout\nfun f(): Int = 1\n",
    );
    let graph = DependencyGraph::from_entry(&main).unwrap();
    let node = graph.get_node(&main).unwrap();
    assert_eq!(node.path_imports, vec![text.clone()]);
    assert_eq!(node.dependencies, vec![text]);
    assert!(node.resolved.is_empty(), "no name of the file is mentioned");
}

/// package-resolution: "Files of the root package": the files directly in the root share a
/// namespace, with no package declaration.
#[test]
fn files_of_the_root_package() {
    let ws = TestWorkspace::new("root_package");
    let util = ws.write_file("util.prism", "public fun twice(n: Int): Int = n * 2\n");
    let main = ws.write_file("main.prism", "fun main(): Int = twice(2)\n");
    let graph = DependencyGraph::from_entry(&main).unwrap();
    assert_eq!(graph.get_node(&main).unwrap().dependencies, vec![util]);
}

/// package-resolution: "An entry given under another case": on a file system that ignores
/// case, an entry opened as `app/Main.prism` is the file its directory lists, `main.prism`.
/// Kept under the spelling it was given, it would not be the file its package's index names,
/// so its own non-private names would resolve into a second copy of itself.
#[test]
fn an_entry_given_under_another_case() {
    let ws = TestWorkspace::new("entry_case");
    let main = ws.write_file(
        "app/main.prism",
        "package app\npackage fun helper(): Int = 1\nfun main(): Int = helper()\n",
    );
    let given = ws.root.join("app/Main.prism");
    if !given.exists() {
        // The file system tells the two names apart: there is no such entry to give.
        return;
    }
    let graph = DependencyGraph::from_entry(&given).unwrap();
    assert_eq!(workspace_len(&graph), 1, "the entry is one file");
    let node = graph.get_node(&main).expect("under its listed name");
    assert!(node.dependencies.is_empty(), "{:?}", node.dependencies);
}

/// An outline cache that holds nothing and counts what it is asked.
#[derive(Default)]
struct CountingOutlines {
    reads: std::cell::Cell<usize>,
    writes: std::cell::Cell<usize>,
}

impl prism_resolver::OutlineCache for CountingOutlines {
    fn read(&self, _files: &[(&str, &str)]) -> Option<Vec<prism_parser::Outline>> {
        self.reads.set(self.reads.get() + 1);
        None
    }

    fn write(&self, _files: &[(&str, &str)], _outlines: &[&prism_parser::Outline]) {
        self.writes.set(self.writes.get() + 1);
    }
}

/// build-cache: "A small package has no index entry": the one small file of a star-imported
/// package is outlined directly, an entry costing more to read than the file to lex; a package
/// of eight files to outline, or of one file of eight kilobytes, asks for its entry and
/// records it.
#[test]
fn a_small_package_has_no_index_entry() {
    let build = |ws: &TestWorkspace| {
        let main = ws.write_file(
            "app/main.prism",
            "package app\nimport lib.*\nfun f(): Int = name0()\n",
        );
        let cache = CountingOutlines::default();
        DependencyGraph::from_entries_cached(
            &[&main],
            &mut prism_resolver::SourceStore::new(),
            prism_library::Library::bundled(),
            Some(&cache),
        )
        .unwrap();
        (cache.reads.get(), cache.writes.get())
    };
    let declaration = |index: usize| format!("package lib\npublic fun name{}(): Int = 1\n", index);

    let small = TestWorkspace::new("index_small");
    small.write_file("lib/file0.prism", &declaration(0));
    assert_eq!(build(&small), (0, 0), "one small file is lexed");

    let many = TestWorkspace::new("index_many");
    for index in 0..8 {
        many.write_file(&format!("lib/file{}.prism", index), &declaration(index));
    }
    assert_eq!(build(&many), (1, 1), "eight files to outline");

    let large = TestWorkspace::new("index_large");
    large.write_file(
        "lib/file0.prism",
        &format!("{}// {}\n", declaration(0), "x".repeat(8 * 1024)),
    );
    assert_eq!(build(&large), (1, 1), "eight kilobytes to outline");
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 7: Mutual Recursion in SCC
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_7_mutual_recursion_scc() {
    // Scenario "Mutually recursive sibling imports": a.prism imports b, b.prism imports a
    // ==> Grouped into single SCC cluster of size 2 without fatal graph cycle error.
    let ws = TestWorkspace::new("fixture7");
    let a = ws.write_file("demo/a.prism", "package demo\nimport b\nfun foo() {}\n");
    let b = ws.write_file("demo/b.prism", "package demo\nimport a\nfun bar() {}\n");

    let graph = DependencyGraph::from_entry(&a).expect("cyclic imports must succeed into SCC");

    assert_eq!(workspace_len(&graph), 2);
    assert!(graph.is_cyclic());

    let sccs = &workspace_sccs(&graph);
    assert_eq!(sccs.len(), 1);
    assert_eq!(sccs[0].files.len(), 2);
    assert!(sccs[0].files.contains(&a));
    assert!(sccs[0].files.contains(&b));
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 8: CLI Directory Scanning & Homogeneity (E1003)
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_8_cli_directory_scanning_and_homogeneity() {
    // Scenario "Homogeneous folder": scan_directory("/demo/app/ui") finds views.prism and widgets.prism,
    // but rejects if any file in that folder declares a different package (E1003).
    let ws = TestWorkspace::new("fixture8");
    let views = ws.write_file("app/ui/views.prism", "package app.ui\nfun v() {}\n");
    let widgets = ws.write_file("app/ui/widgets.prism", "package app.ui\nfun w() {}\n");

    // Hidden file and subdirectory to verify filtering
    ws.write_file("app/ui/.DS_Store", "dummy hidden data");
    ws.write_file("app/ui/sub/nested.prism", "package app.ui.sub\n");

    let ui_dir = ws.path().join("app/ui");
    let scanned = scan_directory(&ui_dir).expect("scan should find homogeneous files");

    assert_eq!(scanned.len(), 2);
    assert_eq!(scanned, vec![views, widgets]);

    // Now introduce a conflicting file with package app.other
    let conflicting = ws.write_file("app/ui/conflict.prism", "package app.other\n");

    let err = scan_directory(&ui_dir).expect_err("should reject heterogeneous package");
    assert_eq!(err.code(), "E1003");
    match err {
        ResolveError::PackageHeterogeneity {
            file,
            declared_package,
            expected_package,
            ..
        } => {
            assert_eq!(file, conflicting);
            assert_eq!(declared_package, "app.other");
            assert_eq!(expected_package, "app.ui");
        }
        _ => panic!("expected PackageHeterogeneity variant"),
    }
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 9: Workspace Jail Enforcement (E1005 & E1006)
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_9_workspace_jail_relative_traversal() {
    // Scenario "Import attempting directory traversal": Parent traversal forbidden (E1006)
    let dummy_file = Path::new("/demo/app/main.prism");
    let dummy_root = Path::new("/demo");

    let invalid_import = ImportDecl {
        kind: ImportKind::Root,
        path: vec!["..".to_string(), "etc".to_string(), "passwd".to_string()],
        span: Span::dummy(),
    };

    let err = prism_resolver::resolve_import(dummy_file, &invalid_import, dummy_root)
        .expect_err("should reject .. in import path");

    assert_eq!(err.code(), "E1006");
}

#[cfg(unix)]
#[test]
fn test_fixture_9_workspace_jail_symlink_escaping() {
    // Scenario "Import target escaping workspace boundary": Import target escaping root (e.g. symlink to /tmp/outside.prism) ==> E1005
    let outside_ws = TestWorkspace::new("fixture9_outside");
    let outside_file = outside_ws.write_file("secret.prism", "package secret\n");

    let inside_ws = TestWorkspace::new("fixture9_inside");
    let app_file = inside_ws.write_file("app.prism", "import secret\n");

    // Create symlink inside inside_ws pointing to outside_file
    let symlink_path = inside_ws.path().join("secret.prism");
    std::os::unix::fs::symlink(&outside_file, &symlink_path)
        .expect("symlink creation should succeed");

    let app_content = std::fs::read_to_string(&app_file).unwrap();
    let app_ast = prism_parser::parse_source(&app_content).unwrap();

    let err = prism_resolver::resolve_import(&app_file, &app_ast.imports[0], inside_ws.path())
        .expect_err("symlink escaping workspace must be rejected");

    assert_eq!(err.code(), "E1005");
}

// ---------------------------------------------------------------------------
// Acceptance Fixture 10: Strict Case-Sensitivity Enforcement (E1001 / E1002)
// ---------------------------------------------------------------------------

#[test]
fn test_fixture_10_strict_case_sensitivity_root_discovery() {
    // Scenario "Strict case-sensitivity enforcement": Directory Foo/Bar with package foo.bar on macOS/Windows ==> Returns E1001
    let ws = TestWorkspace::new("fixture10");
    let file = ws.write_file("Foo/Bar/views.prism", "package foo.bar\n");

    let content = std::fs::read_to_string(&file).unwrap();
    let ast = prism_parser::parse_source(&content).unwrap();

    let err = discover_root(&file, ast.package.as_ref())
        .expect_err("should fail when disk casing Foo/Bar differs from package foo.bar");

    assert_eq!(err.code(), "E1001");
}

#[test]
fn test_fixture_10_strict_case_sensitivity_import() {
    // Target exists as Fmt.prism (capital F) on disk, import is /core/fmt (lowercase f)
    // On macOS APFS, file exists case-insensitively, but resolver must strictly enforce case -> E1002
    let ws = TestWorkspace::new("fixture10_import");
    let views = ws.write_file("views.prism", "import /core/fmt\n");
    ws.write_file("core/Fmt.prism", "package core\npublic fun println() {}\n");

    let views_content = std::fs::read_to_string(&views).unwrap();
    let views_ast = prism_parser::parse_source(&views_content).unwrap();

    let err = prism_resolver::resolve_import(&views, &views_ast.imports[0], ws.path())
        .expect_err("import case mismatch must return FileNotFound E1002");

    assert_eq!(err.code(), "E1002");
}

// ---------------------------------------------------------------------------
// Additional Invariants & Edge Cases
// ---------------------------------------------------------------------------

#[test]
fn test_filesystem_root_file() {
    // /main.prism with empty package -> root is /
    let root = discover_root_from_segments(Path::new("/main.prism"), &[] as &[&str])
        .expect("filesystem root file should resolve to /");
    assert_eq!(root, Path::new("/"));

    // /main.prism with package foo -> E1001
    let err = discover_root_from_segments(Path::new("/main.prism"), &["foo"])
        .expect_err("filesystem root cannot have non-empty package");
    assert_eq!(err.code(), "E1001");
}

#[test]
fn test_windows_drive_root_discovery() {
    // C:\main.prism with empty package -> root is C:\
    let root = discover_root_from_segments(Path::new("C:\\main.prism"), &[] as &[&str])
        .expect("Windows root file should resolve to C:\\");
    assert_eq!(root, Path::new("C:\\"));

    // C:\demo\foo\bar\app.prism with package foo.bar -> root is C:\demo
    let root =
        discover_root_from_segments(Path::new("C:\\demo\\foo\\bar\\app.prism"), &["foo", "bar"])
            .expect("Windows nested package should strip suffix");
    assert_eq!(root, Path::new("C:\\demo"));
}

#[test]
fn test_inconsistent_workspace_root_e1004() {
    // Case A: Imported file dep.prism in core/ declares no package, resolving to <ws>/core,
    // which conflicts with the workspace root <ws> discovered from main.prism -> E1004
    let ws = TestWorkspace::new("fixture_e1004");
    let main = ws.write_file("main.prism", "import /core/dep\n");
    let dep = ws.write_file("core/dep.prism", "fun helper() {}\n");

    let err = DependencyGraph::from_entry(&main)
        .expect_err("transitive file with conflicting root must return E1004");
    assert_eq!(err.code(), "E1004");
    match err {
        ResolveError::InconsistentWorkspaceRoot {
            file,
            file_root,
            workspace_root,
        } => {
            assert_eq!(file, dep);
            assert_ne!(file_root, workspace_root);
        }
        _ => panic!("expected InconsistentWorkspaceRoot variant"),
    }

    // Case B: Multi-entry graph where entry 1 and entry 2 reside in different workspaces -> E1004
    let ws_a = TestWorkspace::new("fixture_e1004_a");
    let entry_a = ws_a.write_file("main.prism", "fun a() {}\n");
    let ws_b = TestWorkspace::new("fixture_e1004_b");
    let entry_b = ws_b.write_file("main.prism", "fun b() {}\n");

    let err2 = DependencyGraph::from_entries(&[&entry_a, &entry_b])
        .expect_err("multi-entry across different workspaces must return E1004");
    assert_eq!(err2.code(), "E1004");
}

#[test]
fn test_dependency_first_topological_sort() {
    // A -> B -> C (linear dependency chain)
    // Topological order must be [C, B, A] (dependency-first)
    let ws = TestWorkspace::new("topological_test");
    let a = ws.write_file("a.prism", "import b\n");
    let b = ws.write_file("b.prism", "import c\n");
    let c = ws.write_file("c.prism", "fun leaf() {}\n");

    let graph = DependencyGraph::from_entry(&a).expect("graph should build");
    assert_eq!(workspace_len(&graph), 3);
    assert!(!graph.is_cyclic());

    let sccs = &workspace_sccs(&graph);
    assert_eq!(sccs.len(), 3);
    assert_eq!(sccs[0].files, vec![c]);
    assert_eq!(sccs[1].files, vec![b]);
    assert_eq!(sccs[2].files, vec![a]);
}

#[test]
fn test_sibling_import_multi_identifier_rejected() {
    let dummy_file = Path::new("/demo/app/main.prism");
    let dummy_root = Path::new("/demo");

    let invalid_sibling = ImportDecl {
        kind: ImportKind::Sibling,
        path: vec!["foo".to_string(), "bar".to_string()],
        span: Span::dummy(),
    };

    let err = prism_resolver::resolve_import(dummy_file, &invalid_sibling, dummy_root)
        .expect_err("sibling import with multiple identifiers must be rejected");

    assert_eq!(err.code(), "E1006");
}

#[test]
fn test_candidate_target_path_helper() {
    let source_file = Path::new("/demo/app/ui/views.prism");
    let root = Path::new("/demo");

    let root_import = ImportDecl {
        kind: ImportKind::Root,
        path: vec!["core".to_string(), "fmt".to_string()],
        span: Span::dummy(),
    };
    let candidate = candidate_target_path(source_file, &root_import, root).unwrap();
    assert_eq!(candidate, Path::new("/demo/core/fmt.prism"));

    let sibling_import = ImportDecl {
        kind: ImportKind::Sibling,
        path: vec!["widgets".to_string()],
        span: Span::dummy(),
    };
    let candidate = candidate_target_path(source_file, &sibling_import, root).unwrap();
    assert_eq!(candidate, Path::new("/demo/app/ui/widgets.prism"));
}

// ---------------------------------------------------------------------------
// Adversarial Audit Verifications (ADV-01 through ADV-08)
// ---------------------------------------------------------------------------

#[test]
fn test_adv01_relative_path_case_sensitivity() {
    // ADV-01: When relative path is provided, disk case check must not be skipped.
    let ws = TestWorkspace::new("adv01_rel_case");
    // Create App/Ui on disk (capitalized)
    let file = ws.write_file("App/Ui/views.prism", "package app.ui\n");

    // Change current directory or pass relative path from parent
    let parent = file.parent().unwrap().parent().unwrap();
    let original_cwd = std::env::current_dir().unwrap();
    std::env::set_current_dir(parent).unwrap();

    let rel_path = Path::new("App/Ui/views.prism");
    let err = discover_root_from_segments(rel_path, &["app", "ui"])
        .expect_err("should reject case mismatch even on relative path");
    assert_eq!(err.code(), "E1001");

    // Sibling import from relative single-file
    let sibling_file = Path::new("views.prism");
    let import_decl = ImportDecl {
        kind: ImportKind::Sibling,
        path: vec!["helper".to_string()],
        span: Span::dummy(),
    };
    ws.write_file("Helper.prism", "fun help() {}\n");
    let sibling_err = prism_resolver::resolve_import(sibling_file, &import_decl, Path::new("."))
        .expect_err("sibling import on relative file must enforce case check");
    assert_eq!(sibling_err.code(), "E1002");

    std::env::set_current_dir(original_cwd).unwrap();
}

#[test]
fn test_adv02_leading_parent_traversal_normalization() {
    // ADV-02: Leading .. must be retained in relative paths
    assert_eq!(
        prism_resolver::normalize_path(Path::new("../a/b")),
        PathBuf::from("../a/b")
    );
    assert_eq!(
        prism_resolver::normalize_path(Path::new("../../secret.prism")),
        PathBuf::from("../../secret.prism")
    );
    assert_eq!(
        prism_resolver::normalize_path(Path::new("a/../../b")),
        PathBuf::from("../b")
    );
    // Root paths still clamp .. at filesystem root
    assert_eq!(
        prism_resolver::normalize_path(Path::new("/..")),
        PathBuf::from("/")
    );
    assert_eq!(
        prism_resolver::normalize_path(Path::new("/a/..")),
        PathBuf::from("/")
    );
}

#[test]
fn test_adv03_windows_verbatim_path_normalization() {
    // ADV-03: Windows verbatim (\\?\) paths must not be corrupted
    assert_eq!(
        prism_resolver::normalize_path(Path::new(r"\\?\C:\foo\bar")),
        PathBuf::from(r"\\?\C:\foo\bar")
    );
}

#[test]
fn test_adv04_self_import_rejected() {
    // ADV-04: File importing itself must be rejected
    let ws = TestWorkspace::new("adv04_self_import");
    let self_file = ws.write_file("self.prism", "import self\n");
    let content = std::fs::read_to_string(&self_file).unwrap();
    let ast = prism_parser::parse_source(&content).unwrap();

    let err = prism_resolver::resolve_import(&self_file, &ast.imports[0], ws.path())
        .expect_err("self-import must be rejected");
    assert_eq!(err.code(), "E1006");
}

#[test]
fn test_adv05_empty_import_path_component_rejected() {
    // ADV-05: Empty path component in import must return E1006
    let dummy_file = Path::new("/demo/main.prism");
    let dummy_root = Path::new("/demo");

    let invalid_import = ImportDecl {
        kind: ImportKind::Root,
        path: vec!["core".to_string(), "".to_string(), "fmt".to_string()],
        span: Span::dummy(),
    };

    let err = prism_resolver::resolve_import(dummy_file, &invalid_import, dummy_root)
        .expect_err("empty path component must be rejected");
    assert_eq!(err.code(), "E1006");
}

#[test]
fn test_adv_diamond_dependency_topological_sort() {
    // A -> B, C; B, C -> D (diamond dependency)
    // Topological order must place D before B and C, and B and C before A.
    let ws = TestWorkspace::new("diamond_test");
    let a = ws.write_file("a.prism", "import b\nimport c\n");
    let b = ws.write_file("b.prism", "import d\n");
    let c = ws.write_file("c.prism", "import d\n");
    let d = ws.write_file("d.prism", "fun base() {}\n");

    let graph = DependencyGraph::from_entry(&a).expect("diamond graph must build");
    assert_eq!(workspace_len(&graph), 4);
    assert!(!graph.is_cyclic());

    let sccs = &workspace_sccs(&graph);
    assert_eq!(sccs.len(), 4);

    let order: Vec<PathBuf> = sccs.iter().flat_map(|c| c.files.clone()).collect();
    let pos_a = order.iter().position(|x| x == &a).unwrap();
    let pos_b = order.iter().position(|x| x == &b).unwrap();
    let pos_c = order.iter().position(|x| x == &c).unwrap();
    let pos_d = order.iter().position(|x| x == &d).unwrap();

    // D must compile before B and C; B and C must compile before A
    assert!(pos_d < pos_b);
    assert!(pos_d < pos_c);
    assert!(pos_b < pos_a);
    assert!(pos_c < pos_a);
}

#[test]
fn test_adv_three_node_mutual_recursion_scc() {
    // A -> B -> C -> A (3-node mutual cycle)
    let ws = TestWorkspace::new("three_node_scc");
    let a = ws.write_file("a.prism", "import b\n");
    let b = ws.write_file("b.prism", "import c\n");
    let c = ws.write_file("c.prism", "import a\n");

    let graph = DependencyGraph::from_entry(&a).expect("3-node cycle must group into SCC");
    assert_eq!(workspace_len(&graph), 3);
    assert!(graph.is_cyclic());

    let sccs = &workspace_sccs(&graph);
    assert_eq!(sccs.len(), 1);
    assert_eq!(sccs[0].files.len(), 3);
    assert!(sccs[0].files.contains(&a));
    assert!(sccs[0].files.contains(&b));
    assert!(sccs[0].files.contains(&c));
}

// ---------------------------------------------------------------------------
// The source store of a watch session (D9 and D16 of `hot-reload`)
// ---------------------------------------------------------------------------

#[test]
fn a_source_store_parses_only_changed_files() {
    let workspace = TestWorkspace::new("store_parses");
    workspace.write_file(
        "lib/math.prism",
        "package lib\npublic fun twice(n: Int): Int = n * 2\n",
    );
    let entry = workspace.write_file(
        "app/main.prism",
        "package app\nimport /lib/math\nfun main() { println(twice(1)) }\n",
    );
    let mut store = prism_resolver::SourceStore::new();
    let first = DependencyGraph::from_entry_with(&entry, &mut store).unwrap();
    assert_eq!(workspace_len(&first), 2);
    assert_eq!(store.parses(), 2);
    let again = DependencyGraph::from_entry_with(&entry, &mut store).unwrap();
    assert_eq!(workspace_len(&again), 2);
    assert_eq!(store.parses(), 2, "an unchanged file is not parsed again");

    let math = workspace.path().join("lib/math.prism");
    std::fs::write(
        &math,
        "package lib\npublic fun twice(n: Int): Int = n * 3\n",
    )
    .unwrap();
    assert!(store.has_changed(&math));
    store.invalidate(std::slice::from_ref(&math));
    DependencyGraph::from_entry_with(&entry, &mut store).unwrap();
    assert_eq!(store.parses(), 3, "only the edited file is parsed again");
    assert!(!store.has_changed(&math));
    // Rewriting the same content is no change.
    std::fs::write(
        &math,
        "package lib\npublic fun twice(n: Int): Int = n * 3\n",
    )
    .unwrap();
    assert!(!store.has_changed(&math));
}

#[test]
fn an_overlay_hides_the_disk_and_can_add_a_file() {
    let workspace = TestWorkspace::new("store_overlay");
    let entry = workspace.write_file("main.prism", "fun main() { println(1) }\n");
    let mut store = prism_resolver::SourceStore::new();
    DependencyGraph::from_entry_with(&entry, &mut store).unwrap();
    let entry_path = prism_resolver::absolute_path(&entry);
    // The overlay imports a file that exists only in the overlay.
    store.set_overlay(
        entry_path.clone(),
        "import helper\nfun main() { println(two()) }\n".to_string(),
    );
    store.set_overlay(
        workspace.path().join("helper.prism"),
        "package\npublic fun two(): Int = 2\n".replace("package\n", ""),
    );
    let graph = DependencyGraph::from_entry_with(&entry, &mut store).unwrap();
    assert_eq!(workspace_len(&graph), 2, "the new import adds a node");
    assert!(graph
        .get_node(&entry_path)
        .unwrap()
        .source
        .contains("two()"));
    assert_eq!(
        std::fs::read_to_string(&entry).unwrap(),
        "fun main() { println(1) }\n",
        "the disk is unchanged"
    );
}

/// The number of workspace files of `graph`, without the library modules every workspace file
/// reaches through its member modules (D2 of `explicit-library`).
fn workspace_len(graph: &DependencyGraph) -> usize {
    graph
        .nodes
        .values()
        .filter(|node| !node.is_library())
        .count()
}

/// The clusters of `graph` that hold workspace files, in order.
fn workspace_sccs(graph: &DependencyGraph) -> Vec<prism_resolver::SccCluster> {
    graph
        .sccs()
        .iter()
        .filter(|cluster| {
            cluster
                .files
                .iter()
                .any(|file| !graph.get_node(file).unwrap().is_library())
        })
        .cloned()
        .collect()
}

/// compilation-and-abi: a file that mentions no member depends on no member file. A program
/// reaches the library files that declare a name it mentions and no other (D13 of
/// `packages-and-imports`).
#[test]
fn a_file_reaches_the_library_files_its_mentions_name() {
    let ws = TestWorkspace::new("member_nodes");
    let empty = ws.write_file(
        "empty.prism",
        "fun main() {}
",
    );
    let graph = DependencyGraph::from_entry(&empty).unwrap();
    assert!(graph.get_node(&empty).unwrap().dependencies.is_empty());
    assert_eq!(graph.len(), 1, "no name, no library file");

    let main = ws.write_file(
        "main.prism",
        "fun main() {
    println(\"abc\".length)
}
",
    );
    let graph = DependencyGraph::from_entry(&main).unwrap();
    let node = graph.get_node(&main).unwrap();
    assert_eq!(
        node.dependencies,
        vec![
            PathBuf::from("kotlin/Primitives.prism"),
            PathBuf::from("kotlin/io/Console.prism"),
        ],
        "`length` is a member of the default package `kotlin`, `println` of `kotlin.io`"
    );
    assert!(node.path_imports.is_empty());
    let order: Vec<PathBuf> = graph.sccs().iter().flat_map(|c| c.files.clone()).collect();
    assert_eq!(order.last(), Some(&main), "library nodes come first");
    for key in &node.dependencies {
        assert!(graph.get_node(key).unwrap().is_library());
    }
}

#[test]
fn a_library_node_is_never_read_from_disk() {
    // A workspace directory `kotlin` holding the library's files beside the entry changes
    // nothing: a reserved root is resolved in the library alone.
    let ws = TestWorkspace::new("library_not_disk");
    ws.write_file("kotlin/io/Console.prism", "!!! not Prism !!!");
    ws.write_file("kotlin/system/Process.prism", "!!! not Prism !!!");
    let main = ws.write_file(
        "main.prism",
        "import kotlin.system.exitProcess
fun main() {
    println(1)
    exitProcess(0)
}
",
    );
    let graph = DependencyGraph::from_entry(&main).unwrap();
    let system = graph
        .get_node(Path::new("kotlin/system/Process.prism"))
        .unwrap();
    assert!(system.is_library());
    assert!(system.source.contains("exitProcess"));
    assert!(graph
        .get_node(Path::new("kotlin/io/Console.prism"))
        .unwrap()
        .source
        .contains("intrinsic"));
}

/// standard-library: a program with the former imports. `import /prism/<module>` is a path
/// import of each file the former module became.
#[test]
fn a_former_module_path_names_its_files() {
    let ws = TestWorkspace::new("legacy_modules");
    let main = ws.write_file(
        "main.prism",
        "import /prism/system
import /prism/collections
fun main() {}
",
    );
    let graph = DependencyGraph::from_entry(&main).unwrap();
    assert_eq!(
        graph.get_node(&main).unwrap().path_imports,
        vec![
            PathBuf::from("kotlin/system/Process.prism"),
            PathBuf::from("kotlin/collections/Collections.prism"),
        ]
    );
}

#[test]
fn the_library_graph_holds_every_module() {
    let library = prism_library::Library::bundled();
    let graph = DependencyGraph::from_library(library).unwrap();
    assert_eq!(graph.len(), library.modules().len());
    assert!(graph.nodes.values().all(|node| node.is_library()));
}

/// standard-library: library modules in a subdirectory (`compose-transform`, task 2.1): a
/// sibling import of a file of the library names another file of its directory.
#[test]
fn a_library_subdirectory_resolves_sibling_imports() {
    let library = prism_library::Library::with_modules(vec![(
        "androidx/compose/runtime/Extra".to_string(),
        "package androidx.compose.runtime\n\nimport Runtime\n\n// Gives a number.\npublic fun number(): Int = 1\n".to_string(),
    )]);
    let graph = DependencyGraph::from_library(&library).unwrap();
    let extra = graph
        .get_node(Path::new("androidx/compose/runtime/Extra.prism"))
        .expect("the injected module");
    assert_eq!(
        extra.path_imports,
        vec![PathBuf::from("androidx/compose/runtime/Runtime.prism")]
    );
    assert_eq!(
        extra.package,
        vec![
            "androidx".to_string(),
            "compose".to_string(),
            "runtime".to_string()
        ]
    );
}
