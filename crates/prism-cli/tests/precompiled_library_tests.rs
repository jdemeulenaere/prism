//! Scenarios of the precompiled library (`precompiled-library`): when a library file is served
//! from it (`compilation-and-abi`, "A Precompiled Library File Serves Only Its Own Inputs"), that
//! a served file bypasses the build cache (`build-cache`, "Precompiled Library Files Bypass the
//! Cache"), and that a cold start compiles no library file (`standard-library`).
//!
//! Programs are compiled in this process, with test libraries and images that the command line
//! never uses; a program whose output is compared runs in a child process of this test binary
//! (`run_in_child`), since its output is the process's.

use prism_cli::CacheOutcome::{self, Checked, Precompiled};
use prism_cli::{CompiledProgram, RunOptions};
use prism_library::Library;
use prism_pipeline::image::{encode_image, ImageModule, LibraryImage};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// The variable that makes this test binary run one program and exit (`run_in_child`).
const CHILD: &str = "PRISM_PRECOMPILED_LIBRARY_CHILD";

fn temporary_directory(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "prism_precompiled_{}_{}_{}",
        name,
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

/// A workspace of `files` in a new temporary directory.
fn workspace(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = temporary_directory(name);
    for (path, source) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    root
}

/// The bundled library with `prism/core/pair`'s source followed by `extra`.
fn replaced_pair(extra: &str) -> Arc<Library> {
    let pair = &Library::bundled()
        .module("prism/core/pair")
        .expect("a bundled module")
        .source;
    Arc::new(Library::with_modules(vec![(
        "prism/core/pair".to_string(),
        format!("{}{}", pair, extra),
    )]))
}

/// The shipped image re-encoded for the target identity `target`, which no process has.
fn image_for_target(target: &str) -> &'static LibraryImage {
    let shipped = prism_cli::shipped_library_image().expect("the shipped image");
    let modules: Vec<ImageModule> = shipped
        .modules()
        .map(|module| shipped.entry(module).unwrap().to_module().unwrap())
        .collect();
    let bytes: &'static [u8] = Box::leak(encode_image(target, &modules).into_boxed_slice());
    Box::leak(Box::new(LibraryImage::parse(bytes).expect("an image")))
}

/// The outcome of the library file `module` (`prism/core/pair`) in `program`.
fn outcome(program: &CompiledProgram, module: &str) -> Option<CacheOutcome> {
    let key = PathBuf::from(format!("{}.prism", module));
    program
        .files
        .iter()
        .find(|(path, _)| *path == key)
        .map(|(_, outcome)| *outcome)
}

/// The library files of `program`, by module path, with their outcomes.
fn library_outcomes(program: &CompiledProgram) -> Vec<(String, CacheOutcome)> {
    program
        .files
        .iter()
        .filter(|(path, _)| path.is_relative())
        .map(|(path, outcome)| {
            let module = path.to_string_lossy();
            (module.trim_end_matches(".prism").to_string(), *outcome)
        })
        .collect()
}

/// The library modules of the program of `entry` with `library` that import `module`
/// directly.
fn direct_importers(entry: &Path, library: &Library, module: &str) -> Vec<String> {
    let graph = prism_resolver::DependencyGraph::from_entries_with_library(&[entry], library)
        .expect("a graph");
    let key = prism_resolver::library_key(module);
    graph
        .nodes
        .values()
        .filter(|node| node.is_library() && node.direct_imports.contains(&key))
        .map(prism_pipeline::module_path)
        .collect()
}

const MAP_MAIN: &str = "package app\nimport /prism/collections/map_of\nimport /prism/core/pair\nimport /prism/core\nfun main() {\n    val map = mutableMapOf(Pair(\"a\", 1))\n    println(1)\n}\n";

/// compilation-and-abi: "A replaced module with a new ABI recompiles its importers".
#[test]
fn a_replaced_module_with_a_new_abi_recompiles_its_importers() {
    let root = workspace("new_abi", &[("app/main.prism", MAP_MAIN)]);
    let entry = root.join("app/main.prism");
    let library = replaced_pair("public fun another(): Int = 1\n");
    let options = RunOptions {
        library: Arc::clone(&library),
        ..RunOptions::default()
    };
    let program = prism_cli::compile_program_with(&entry, &options)
        .unwrap_or_else(|error| panic!("{}", error.render()));
    let importers = direct_importers(&entry, &library, "prism/core/pair");
    assert!(
        importers
            .iter()
            .any(|module| module == "prism/collections/map_of"),
        "{:?}",
        importers
    );
    for (module, outcome) in library_outcomes(&program) {
        let expected = if module == "prism/core/pair" || importers.contains(&module) {
            Checked
        } else {
            Precompiled
        };
        assert_eq!(outcome, expected, "{}", module);
    }
    fs::remove_dir_all(&root).ok();
}

/// compilation-and-abi: "A replaced module with the same ABI is compiled alone", whose program
/// prints what it prints with the bundled library.
#[test]
fn a_replaced_module_with_the_same_abi_is_compiled_alone() {
    let root = workspace("same_abi", &[("app/main.prism", MAP_MAIN)]);
    let entry = root.join("app/main.prism");
    if std::env::var_os(CHILD).is_some() {
        let options = RunOptions {
            library: replaced_pair("private fun another(): Int = 1\n"),
            ..RunOptions::default()
        };
        run_in_child(&entry, options);
    }
    let options = RunOptions {
        library: replaced_pair("private fun another(): Int = 1\n"),
        ..RunOptions::default()
    };
    let program = prism_cli::compile_program_with(&entry, &options)
        .unwrap_or_else(|error| panic!("{}", error.render()));
    assert_eq!(outcome(&program, "prism/core/pair"), Some(Checked));
    for (module, outcome) in library_outcomes(&program) {
        if module != "prism/core/pair" {
            assert_eq!(outcome, Precompiled, "{}", module);
        }
    }
    let output = child_output("a_replaced_module_with_the_same_abi_is_compiled_alone", "");
    assert_eq!(program_stdout(&output), "1\n");
    fs::remove_dir_all(&root).ok();
}

/// compilation-and-abi: "Another target compiles the library": the todo app headless with a
/// precompiled library recorded for another target identity checks every library file, and its
/// first frame is the one the shipped library gives.
#[test]
fn another_target_compiles_the_library() {
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/apps/todo/main.prism");
    if let Some(mode) = std::env::var_os(CHILD) {
        let image = match mode.to_str() {
            Some("another target") => Some(image_for_target("another target")),
            _ => prism_cli::shipped_library_image(),
        };
        let options = RunOptions {
            explain_cache: true,
            library_image: image,
            headless: Some(prism_cli::HeadlessOptions {
                size: Some((480, 640)),
                commands: prism_ui::script::parse_script("dump\n").unwrap(),
            }),
            ..RunOptions::default()
        };
        run_in_child(&entry, options);
    }
    let other = child_output("another_target_compiles_the_library", "another target");
    let shipped = child_output("another_target_compiles_the_library", "shipped");
    let library_lines = |output: &Output| -> Vec<String> {
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .filter(|line| line.contains(" prism/") && !line.contains("instan"))
            .map(|line| line.trim().to_string())
            .collect()
    };
    let (other_lines, shipped_lines) = (library_lines(&other), library_lines(&shipped));
    assert!(other_lines.len() > 10, "{:?}", other_lines);
    assert!(
        other_lines.iter().all(|line| line.starts_with("checked ")),
        "{:?}",
        other_lines
    );
    assert!(
        shipped_lines
            .iter()
            .all(|line| line.starts_with("precompiled ")),
        "{:?}",
        shipped_lines
    );
    assert_eq!(other_lines.len(), shipped_lines.len());
    let frame = program_stdout(&other);
    assert!(frame.contains("window 480x640"), "{}", frame);
    assert_eq!(frame, program_stdout(&shipped));
}

/// build-cache: "A cold and a warm run of a program over the library".
#[test]
fn a_cold_and_a_warm_run_of_a_program_over_the_library() {
    let root = workspace(
        "cold_and_warm",
        &[(
            "app/main.prism",
            "package app\nimport /prism/core\nimport /prism/collections/list_of\nfun main() { println(listOf(1, 2).size) }\n",
        )],
    );
    let cache = root.join("cache");
    let options = RunOptions {
        cache: Some(prism_cli::BuildCache::open(
            &cache,
            prism_abi::ContentHash::of(b"a compiler"),
        )),
        ..RunOptions::default()
    };
    let entry = root.join("app/main.prism");
    let instance = "prism/collections/list_of::listOf<Int>";
    for reused in [false, true] {
        let program = prism_cli::compile_program_with(&entry, &options)
            .unwrap_or_else(|error| panic!("{}", error.render()));
        let library = library_outcomes(&program);
        assert!(library.len() >= 5, "{:?}", library);
        assert!(library.iter().all(|(_, outcome)| *outcome == Precompiled));
        assert_eq!(program.instances.len(), 1);
        assert_eq!(program.instances[0].instance, instance);
        assert_eq!(program.instances[0].reused, reused);
    }
    // The cache holds the workspace file's check and unit entries and the instance's, and no
    // entry of a library file: no record, no library entry.
    assert_eq!(
        entry_kinds(&cache),
        vec!["check", "instance", "unit"],
        "{:?}",
        entry_kinds(&cache)
    );
    fs::remove_dir_all(&root).ok();
}

/// build-cache: "A program the precompiled library serves writes no library entry".
#[test]
fn a_program_the_precompiled_library_serves_writes_no_library_entry() {
    let root = workspace(
        "no_library_entry",
        &[(
            "app/main.prism",
            "package app\nimport /prism/compose/runtime/remember\nimport /prism/core\nfun main() { println(1) }\n",
        )],
    );
    let cache = prism_cli::BuildCache::open(
        root.join("cache"),
        prism_abi::ContentHash::of(b"a compiler"),
    );
    let options = RunOptions {
        cache: Some(cache),
        ..RunOptions::default()
    };
    let entry = root.join("app/main.prism");
    prism_cli::compile_program_with(&entry, &options).unwrap();
    let cache = options.cache.as_ref().unwrap();
    // The first start writes the workspace file's check and unit entries, and reads nothing.
    assert_eq!((cache.reads(), cache.writes()), (0, 2));
    prism_cli::compile_program_with(&entry, &options).unwrap();
    // The second reads the workspace file's unit entry alone.
    assert_eq!((cache.reads(), cache.writes()), (1, 2));
    assert_eq!(entry_kinds(&root.join("cache")), vec!["check", "unit"]);
    fs::remove_dir_all(&root).ok();
}

/// The kinds of the entries of the cache at `directory`, one per entry, sorted.
fn entry_kinds(directory: &Path) -> Vec<String> {
    let mut kinds = Vec::new();
    let mut directories = vec![directory.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                directories.push(path);
                continue;
            }
            let bytes = fs::read(&path).unwrap();
            let header = String::from_utf8_lossy(&bytes[..bytes.len().min(64)]).to_string();
            if let Some(kind) = header
                .lines()
                .find_map(|line| line.strip_prefix("kind "))
                .filter(|_| header.starts_with("prism-cache "))
            {
                kinds.push(kind.to_string());
            }
        }
    }
    kinds.sort();
    kinds
}

/// Runs the program of `entry` with `options` in this process, which is a child of a test
/// (`child_output`), and exits with its status.
fn run_in_child(entry: &Path, options: RunOptions) -> ! {
    use std::io::Write;
    print!("{}", MARKER);
    std::io::stdout().flush().unwrap();
    let status = prism_cli::run_file(entry, &options).unwrap_or_else(|error| {
        eprint!("{}", error.render());
        std::process::exit(1)
    });
    std::process::exit(status);
}

/// Runs the test `test` of this binary in a child process with `CHILD` set to `mode`.
fn child_output(test: &str, mode: &str) -> Output {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--test-threads=1", "--nocapture"])
        .env(CHILD, mode)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// The line a child prints before its program runs.
const MARKER: &str = "--- the program's output ---\n";

/// The program's part of a child's stdout: what follows [`MARKER`].
fn program_stdout(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let start = stdout.find(MARKER).expect("the child's marker") + MARKER.len();
    stdout[start..].to_string()
}

/// standard-library: "A cold start compiles no library file": the todo app and a program that
/// prints one string, run by `prism` without the build cache, take every library file they
/// reach from the precompiled library.
#[test]
fn a_cold_start_compiles_no_library_file() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let hello = workspace(
        "cold_start",
        &[(
            "hello/main.prism",
            "package hello\nimport /prism/core\nfun main() { println(\"hello\") }\n",
        )],
    );
    for (directory, entry, workspace_files) in [
        (examples.clone(), "apps/todo/main.prism", 3),
        (hello.clone(), "hello/main.prism", 1),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_prism"))
            .current_dir(&directory)
            .env("PRISM_CACHE", "off")
            .args(["run", "--explain-cache", "--headless", entry])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{}", stderr);
        let files: Vec<&str> = stderr
            .lines()
            .map(str::trim)
            .filter(|line| !line.contains("instan") && line.ends_with(".prism"))
            .collect();
        let (library, own): (Vec<&str>, Vec<&str>) =
            files.iter().partition(|line| line.contains(" prism/"));
        assert!(library.len() >= 5, "{}", stderr);
        assert!(
            library.iter().all(|line| line.starts_with("precompiled ")),
            "{}",
            stderr
        );
        assert_eq!(own.len(), workspace_files, "{}", stderr);
        assert!(
            own.iter().all(|line| line.starts_with("checked ")),
            "{}",
            stderr
        );
    }
    fs::remove_dir_all(&hello).ok();
}
