//! Rust modules (`rust-packages`, the `rust-interop` spec): programs that import a crate, run by
//! the `prism` binary.
//!
//! The tests that need a compiled crate say so in their name (D9). They build the crates through
//! one directory every test and every run share, `<target>/tmp/prism-rust-tests`, so that the
//! fixture crates (`examples/rust/greet/core` and `tests/rust/echo/core`) and the `prism` crates
//! are compiled once and then found fresh: cargo locks its target directory, so tests that need
//! one library at once wait for the first to build it instead of building it twice, and the
//! nested cargo runs `--offline` with the job limit of the repository's `.cargo/config.toml`,
//! which it finds from the generated crate's directory. A test that edits a crate edits a copy
//! of its own. The other tests start no cargo.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The directory every test builds Rust modules in.
fn rust_build() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("prism-rust-tests")
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf()
}

/// A new, empty directory `name` of this test file's own. Its name is the same in every run, so
/// that the crates a test copies there keep their paths and cargo reuses what it compiled for
/// them: the shared build directory does not grow with each run.
fn temporary(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("rust-modules-{}", name));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

/// `prism <arguments>` in `directory`, with the cache `cache` and the shared Rust build.
fn prism(directory: &Path, arguments: &[&str], cache: &Path) -> Output {
    prism_with(directory, arguments, cache, &rust_build())
}

fn prism_with(directory: &Path, arguments: &[&str], cache: &Path, rust: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(arguments)
        .current_dir(directory)
        .env("PRISM_CACHE", cache)
        .env("PRISM_RUST_BUILD", rust)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Whether cargo ran: it always reports a build it ran.
fn cargo_ran(output: &Output) -> bool {
    stderr(output).contains("Finished `dev` profile")
}

fn greet() -> PathBuf {
    repository().join("examples/rust/greet")
}

fn echo() -> PathBuf {
    repository().join("crates/prism-cli/tests/rust/echo")
}

/// A copy of `examples/rust/greet` in a directory of its own, its crate depending on the
/// `prism` crate by an absolute path.
fn greet_copy(name: &str) -> PathBuf {
    let root = temporary(name);
    for file in ["ui/main.prism", "core/Cargo.toml", "core/src/lib.rs"] {
        let target = root.join(file);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        // Written, not copied: a copy may keep the original's modification time, older than
        // what cargo built from the last copy, and cargo judges a source by its time.
        fs::write(&target, fs::read(greet().join(file)).unwrap()).unwrap();
    }
    let manifest = root.join("core/Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap().replace(
        "../../../../crates/prism-rust",
        &repository().join("crates/prism-rust").display().to_string(),
    );
    fs::write(&manifest, text).unwrap();
    root
}

fn files_of(root: &Path) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            files.insert(path);
        }
    }
    files
}

/// rust-interop: "A function called", on the example.
#[test]
fn a_function_called_with_a_compiled_crate() {
    let cache = temporary("called");
    let output = prism(
        &greet(),
        &["run", "--check-allocations", "ui/main.prism"],
        &cache,
    );
    assert_eq!(
        stdout(&output),
        "Hello, Ada!\n7\n12586269025\nGrace\n",
        "{}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

/// rust-interop: "Strings Cross Without a Copy When They Can" and "Rust Types Become Prism
/// Types": every type, an empty string, text that is not ASCII, a lone surrogate, under the
/// allocation check.
#[test]
fn values_of_every_type_cross_with_a_compiled_crate() {
    let cache = temporary("types");
    let output = prism(
        &echo(),
        &["run", "--check-allocations", "ui/main.prism"],
        &cache,
    );
    assert_eq!(
        stdout(&output),
        "[]\nhéllo ✓\ntrue\n3\nowned\n42\n6.75\ntrue\n6\n9\n4\n4\n4\n",
        "{}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

/// rust-interop: "A panic in main"; execution: "A panic with a formatted message".
#[test]
fn a_panic_in_main_with_a_compiled_crate() {
    let cache = temporary("panic");
    let output = prism(
        &echo(),
        &["run", "--check-allocations", "ui/panic.prism"],
        &cache,
    );
    assert_eq!(stdout(&output), "before\n");
    let errors = stderr(&output);
    assert!(
        errors.ends_with("panic: RustPanicException: no such user\n  at ui/panic.prism:8:5\n"),
        "{}",
        errors
    );
    // Rust's own report is not written.
    assert!(!errors.contains("panicked at"), "{}", errors);
    assert_eq!(output.status.code(), Some(101));
}

/// execution: "A panic whose payload is not text".
#[test]
fn a_panic_whose_payload_is_not_text_with_a_compiled_crate() {
    let cache = temporary("payload");
    let output = prism(
        &echo(),
        &["run", "--check-allocations", "ui/edge.prism"],
        &cache,
    );
    assert!(
        stderr(&output)
            .ends_with("panic: RustPanicException: Box<dyn Any>\n  at ui/edge.prism:8:17\n"),
        "{}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(101));
}

/// rust-interop: "A value out of a Rust type's range".
#[test]
fn a_value_out_of_a_rust_types_range_with_a_compiled_crate() {
    let cache = temporary("range");
    let output = prism(&echo(), &["run", "ui/negative.prism"], &cache);
    assert!(
        stderr(&output).ends_with(
            "panic: RustPanicException: -1 is not a usize\n  at ui/negative.prism:7:13\n"
        ),
        "{}",
        stderr(&output)
    );
}

/// rust-interop: "A wrong argument".
#[test]
fn a_wrong_argument_with_a_compiled_crate() {
    let cache = temporary("wrong");
    let output = prism(&echo(), &["check", "ui/wrong.prism"], &cache);
    let errors = stderr(&output);
    assert!(
        errors.contains("error[E4004]: argument type mismatch: expected 'String', found 'Int'"),
        "{}",
        errors
    );
    assert!(errors.contains("--> ui/wrong.prism:6:29"), "{}", errors);
    assert_eq!(output.status.code(), Some(1));
}

/// rust-interop: "A second run"; build-cache: "Two programs share a crate".
#[test]
fn a_second_run_starts_no_cargo_with_a_compiled_crate() {
    let first = temporary("second-a");
    let second = temporary("second-b");
    let output = prism(&greet(), &["run", "ui/main.prism"], &first);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    for cache in [&first, &second] {
        let output = prism(&greet(), &["run", "ui/main.prism"], cache);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert!(!cargo_ran(&output), "{}", stderr(&output));
        assert_eq!(stderr(&output), "");
    }
}

/// rust-interop: "Printing a Rust Module", "The bindings of a crate".
#[test]
fn the_bindings_of_a_crate_with_a_compiled_crate() {
    let cache = temporary("bindings");
    let output = prism(
        &repository(),
        &["bindings", "examples/rust/greet/core"],
        &cache,
    );
    assert_eq!(
        stdout(&output),
        "public fun countCharacters(text: String): Long\n\
         public fun fibonacci(n: Int): Long\n\
         public fun greet(name: String): String\n\
         public fun userName(id: Int): String\n",
        "{}",
        stderr(&output)
    );
}

/// rust-interop: "A file of the same name wins": the crate, which does not build, is never
/// built.
#[test]
fn a_file_of_the_same_name_wins() {
    let root = temporary("same-name");
    let rust = root.join("rust-build");
    fs::create_dir_all(root.join("ui")).unwrap();
    fs::create_dir_all(root.join("core/src")).unwrap();
    fs::write(
        root.join("ui/main.prism"),
        "package ui\n\nimport /core\nimport /prism/core\n\nfun main() {\n    println(greet(\"Ada\"))\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("core.prism"),
        "public fun greet(name: String): String = \"file \" + name\n",
    )
    .unwrap();
    fs::write(root.join("core/Cargo.toml"), "this is not a manifest").unwrap();
    fs::write(root.join("core/src/lib.rs"), "fn {").unwrap();
    let output = prism_with(&root, &["run", "ui/main.prism"], &root.join("cache"), &rust);
    assert_eq!(stdout(&output), "file Ada\n", "{}", stderr(&output));
    assert!(!rust.exists());
}

/// rust-interop: "A Rust Edit Recompiles No Prism File Unless a Signature It Names Changed",
/// its three scenarios; build-cache: "An item a file does not name"; system-invariants: "A Rust
/// body edit" and "A crate needs no Prism file".
#[test]
fn rust_edits_recheck_only_what_they_name_with_a_compiled_crate() {
    let root = greet_copy("edits");
    let cache = temporary("edits-cache");
    let explain = ["run", "--explain-cache", "ui/main.prism"];
    let output = prism(&root, &explain, &cache);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let before = files_of(&root);

    // A body edit: the crate is rebuilt, every Prism file reused, the new text printed.
    let library = root.join("core/src/lib.rs");
    let source = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        source.replace("Hello, {name}!", "Welcome, {name}!"),
    )
    .unwrap();
    let output = prism(&root, &explain, &cache);
    assert!(
        stdout(&output).starts_with("Welcome, Ada!\n"),
        "{}",
        stderr(&output)
    );
    let errors = stderr(&output);
    assert!(cargo_ran(&output), "{}", errors);
    assert!(errors.contains("  reused ui/main.prism\n"), "{}", errors);
    assert!(errors.contains("  reused core\n"), "{}", errors);

    // An unrelated new function: every Prism file reused.
    let source = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        format!("{}\n#[prism::export]\npub fn farewell(name: &str) -> String {{ format!(\"Bye, {{name}}\") }}\n", source),
    )
    .unwrap();
    let output = prism(&root, &explain, &cache);
    let errors = stderr(&output);
    assert!(errors.contains("  reused ui/main.prism\n"), "{}", errors);
    assert!(errors.contains("  checked core\n"), "{}", errors);

    // A changed signature: the file that calls it is checked again and reports the argument.
    let source = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        source.replace(
            "pub fn greet(name: &str)",
            "pub fn greet(name: &str, loud: bool)",
        ),
    )
    .unwrap();
    let output = prism(&root, &["check", "ui/main.prism"], &cache);
    let errors = stderr(&output);
    assert!(errors.contains("ui/main.prism:11:13"), "{}", errors);
    assert_eq!(output.status.code(), Some(1));

    // The workspace holds the files it held: the compiler wrote none in it.
    assert_eq!(files_of(&root), before);
}

/// rust-interop: "An unsupported type" and "A crate that does not build".
#[test]
fn an_unsupported_type_is_an_error_at_the_type_with_a_compiled_crate() {
    let root = greet_copy("unsupported");
    let library = root.join("core/src/lib.rs");
    let source = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        format!(
            "{}\n#[prism::export]\npub fn many(names: Vec<String>) -> usize {{ names.len() }}\n",
            source
        ),
    )
    .unwrap();
    let output = prism(
        &root,
        &["check", "ui/main.prism"],
        &temporary("unsupported-cache"),
    );
    let errors = stderr(&output);
    assert!(
        errors.contains("`Vec<String>` cannot be a parameter of a function exported to Prism"),
        "{}",
        errors
    );
    assert!(
        errors.contains("error[E1011]: the Rust module does not build"),
        "{}",
        errors
    );
    assert!(errors.contains("--> ui/main.prism:7:1"), "{}", errors);
    assert_eq!(output.status.code(), Some(1));
}

/// rust-interop: "A panic in a click handler": a headless session whose second click calls a
/// function that panics; the error is reported as uncaught in an event handler and the third
/// click runs.
#[test]
fn a_panic_in_a_click_handler_with_a_compiled_crate() {
    let cache = temporary("click");
    let output = prism(
        &echo(),
        &[
            "run",
            "--check-allocations",
            "--headless",
            "--events",
            "ui/click.events",
            "ui/click.prism",
        ],
        &cache,
    );
    assert_eq!(
        stdout(&output),
        "clicked 1\nclicked 3\n",
        "{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).ends_with(
            "panic: RustPanicException: no such user\n  at ui/click.prism:20:17\n  uncaught in an event handler\n"
        ),
        "{}",
        stderr(&output)
    );
    // A run that reported an error where it went on ends with status 101.
    assert_eq!(output.status.code(), Some(101));
}

/// code-generation: "A Library Is Refused Unless It Matches", for a library built with
/// `panic = "abort"`, which the generated crate's profile gives under a test-only variable.
#[test]
fn a_library_that_aborts_on_panic_is_refused_with_a_compiled_crate() {
    let cache = temporary("abort");
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(["run", "ui/main.prism"])
        .current_dir(echo())
        .env("PRISM_CACHE", &cache)
        .env("PRISM_RUST_BUILD", rust_build())
        .env("PRISM_RUST_TEST_PANIC_ABORT", "1")
        .output()
        .unwrap();
    let errors = stderr(&output);
    assert!(
        errors.contains("error[E6006]: the library of the program's Rust modules is refused"),
        "{}",
        errors
    );
    assert!(errors.contains("panic = \"abort\""), "{}", errors);
    assert_eq!(stdout(&output), "");
    assert_eq!(output.status.code(), Some(1));
}

/// D8 of `rust-packages`: a foreign call over two `Int`s against a call of the same function in
/// Prism, a million each, in instructions of `main`. Measured in release builds only:
/// `cargo test --release -p prism-cli --test rust_modules -- --ignored --nocapture`.
#[test]
#[ignore]
fn a_foreign_call_costs_little_more_than_a_prism_call_with_a_compiled_crate() {
    let cache = temporary("call-cost");
    let instructions = |program: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_prism"))
            .args(["run", "--timings", program])
            .current_dir(echo())
            .env("PRISM_CACHE", &cache)
            .env("PRISM_RUST_BUILD", rust_build())
            .env("PRISM_INSTRUCTION_STATS", "1")
            .output()
            .unwrap();
        let errors = stderr(&output);
        let line = errors
            .lines()
            .find_map(|line| line.strip_prefix("timing: instructions of main "))
            .unwrap_or_else(|| panic!("{}", errors));
        line.trim().parse::<f64>().unwrap()
    };
    // The first run of each builds and caches what it needs.
    let rust = instructions("ui/bench_rust.prism").min(instructions("ui/bench_rust.prism"));
    let prism = instructions("ui/bench_prism.prism").min(instructions("ui/bench_prism.prism"));
    let per_call = (rust - prism) / 1_000_000.0;
    println!(
        "a foreign call: {:.1} instructions over a Prism call, its shim included",
        per_call
    );
    assert!(per_call < 24.0, "{:.1} instructions a call", per_call);
}
