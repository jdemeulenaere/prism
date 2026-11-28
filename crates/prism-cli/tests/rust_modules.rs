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
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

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

// --- Watch sessions with Rust crates (D7 of `rust-packages`)

fn line_channel(stream: impl std::io::Read + Send + 'static) -> Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else {
                break;
            };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    receiver
}

/// A live `prism run --watch` child whose stdout and stderr are read line-by-line without fixed
/// sleeps; dropping kills and reaps it so a panicking test leaves no process behind.
struct WatchedRustProgram {
    child: Child,
    stdout: Receiver<String>,
    stderr: Receiver<String>,
    printed: Vec<String>,
    errors: Vec<String>,
}

impl WatchedRustProgram {
    fn start(directory: &Path, arguments: &[&str], cache: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_prism"))
            .args(arguments)
            .current_dir(directory)
            .env("PRISM_CACHE", cache)
            .env("PRISM_RUST_BUILD", rust_build())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("prism run --watch starts");
        let stdout = line_channel(child.stdout.take().unwrap());
        let stderr = line_channel(child.stderr.take().unwrap());
        Self {
            child,
            stdout,
            stderr,
            printed: Vec::new(),
            errors: Vec::new(),
        }
    }

    fn wait_stdout(&mut self, wanted: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.stdout.recv_timeout(left) {
                Ok(line) => {
                    self.printed.push(line.clone());
                    if wanted(&line) {
                        return line;
                    }
                }
                Err(_) => {
                    // Drain whatever stderr arrived for diagnostics.
                    while let Ok(line) = self.stderr.try_recv() {
                        self.errors.push(line);
                    }
                    panic!(
                        "timed out waiting for stdout;\nstdout so far: {:#?}\nstderr so far: {:#?}",
                        self.printed, self.errors
                    );
                }
            }
        }
    }

    fn wait_stderr(&mut self, wanted: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.stderr.recv_timeout(left) {
                Ok(line) => {
                    self.errors.push(line.clone());
                    if wanted(&line) {
                        return line;
                    }
                }
                Err(_) => {
                    while let Ok(line) = self.stdout.try_recv() {
                        self.printed.push(line);
                    }
                    panic!(
                        "timed out waiting for stderr;\nstdout so far: {:#?}\nstderr so far: {:#?}",
                        self.printed, self.errors
                    );
                }
            }
        }
    }

    fn drain_stderr(&mut self) {
        while let Ok(line) = self.stderr.try_recv() {
            self.errors.push(line);
        }
    }

    fn stop(mut self) -> (Vec<String>, Vec<String>) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        while let Ok(line) = self.stdout.try_recv() {
            self.printed.push(line);
        }
        while let Ok(line) = self.stderr.try_recv() {
            self.errors.push(line);
        }
        (
            std::mem::take(&mut self.printed),
            std::mem::take(&mut self.errors),
        )
    }
}

impl Drop for WatchedRustProgram {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// hot-reload: "A Rust body edit under watch" and "Only the Program's Files Are Watched":
/// editing the body of `greet` rebuilds the Rust library, announces the restart, runs the
/// restarted process with the updated greeting, and loads every unchanged Prism unit from the
/// cache without recompiling it. Unimported files beside the crate trigger nothing.
#[test]
fn a_rust_body_edit_restarts_watch_without_recompiling_prism_with_a_compiled_crate() {
    let root = greet_copy("watch-body");
    let cache = temporary("watch-body-cache");
    let mut session = WatchedRustProgram::start(
        &root,
        &[
            "run",
            "--watch",
            "--headless",
            "--explain-cache",
            "--check-allocations",
            "ui/main.prism",
        ],
        &cache,
    );
    session.wait_stdout(|line| line == "Hello, Ada!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");

    // Creating unimported files beside the crate and saving unchanged Rust content trigger
    // neither a rebuild nor a restart.
    fs::write(root.join("core/notes.txt"), "not a crate input").unwrap();
    fs::write(root.join("core/src/unused.rs"), "pub fn broken(: {{{").unwrap();
    let library = root.join("core/src/lib.rs");
    let source = fs::read_to_string(&library).unwrap();
    fs::write(&library, &source).unwrap();

    // A Rust body edit: rebuilds, announces restart, reuses every Prism unit from the cache.
    fs::write(
        &library,
        source.replace("Hello, {name}!", "Welcome, {name}!"),
    )
    .unwrap();
    session.wait_stderr(|line| line == "watch: rebuilt the Rust library; restarting");
    let restart_index = session.errors.len() - 1;
    session.wait_stdout(|line| line == "Welcome, Ada!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");

    let (_, errors) = session.stop();
    let after_restart = &errors[restart_index + 1..];
    assert!(
        after_restart
            .iter()
            .any(|line| line == "  reused ui/main.prism"),
        "expected ui/main.prism reused from cache after restart:\n{:#?}",
        after_restart
    );
    assert!(
        after_restart.iter().any(|line| line == "  reused core"),
        "expected core reused from cache after restart:\n{:#?}",
        after_restart
    );
    assert!(
        !after_restart
            .iter()
            .any(|line| line.starts_with("  checked ") || line.starts_with("  compiled ")),
        "expected no Prism unit checked or compiled after a Rust body edit:\n{:#?}",
        after_restart
    );
    let restarts = errors
        .iter()
        .filter(|line| line.as_str() == "watch: rebuilt the Rust library; restarting")
        .count();
    assert_eq!(restarts, 1, "expected exactly one restart:\n{:#?}", errors);
}

/// hot-reload: "A Rust Edit Restarts the Program" while the program is actively running:
/// the library rebuilds in the background while the old program keeps running, then restarts in
/// a fresh process cleanly (tested on the default `watch_with_windows` path without `--headless`,
/// since this CLI program opens no window).
#[test]
fn a_rust_edit_while_running_rebuilds_in_background_and_restarts_with_a_compiled_crate() {
    let root = greet_copy("watch-running");
    let cache = temporary("watch-running-cache");
    fs::write(
        root.join("ui/main.prism"),
        "package ui\n\n\
         import /core\n\
         import /prism/core\n\n\
         fun label(): String = greet(\"Ada\")\n\n\
         fun main() {\n\
             while (label() == \"Hello, Ada!\") {\n\
                 var i = 0\n\
                 while (i < 10000) { i += 1 }\n\
             }\n\
             println(label())\n\
         }\n",
    )
    .unwrap();

    let mut session = WatchedRustProgram::start(
        &root,
        &["run", "--watch", "--timings", "ui/main.prism"],
        &cache,
    );
    session.wait_stderr(|line| line.starts_with("timing: total to main"));

    // Edit Rust while `main()` is still running its loop.
    let library = root.join("core/src/lib.rs");
    let source = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        source.replace("Hello, {name}!", "Greetings, {name}!"),
    )
    .unwrap();

    session.wait_stderr(|line| line == "watch: rebuilt the Rust library; restarting");
    session.wait_stdout(|line| line == "Greetings, Ada!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");

    let (_, errors) = session.stop();
    let restarts = errors
        .iter()
        .filter(|line| line.as_str() == "watch: rebuilt the Rust library; restarting")
        .count();
    assert_eq!(restarts, 1, "expected exactly one restart:\n{:#?}", errors);
}

/// hot-reload: "A Rust Edit Restarts the Program": both a Rust compile error and a breaking
/// signature change report errors and keep the running program alive; once the mismatch is
/// resolved (here by updating Prism to match the new signature), the session restarts cleanly.
#[test]
fn a_rust_error_under_watch_keeps_running_and_recovers_on_fix_with_a_compiled_crate() {
    let root = greet_copy("watch-error");
    let cache = temporary("watch-error-cache");
    let main_path = root.join("ui/main.prism");
    let initial_main = "package ui\n\n\
         import /core\n\
         import /prism/core\n\n\
         fun label(): String = greet(\"Ada\")\n\n\
         fun main() {\n\
             while (label() == \"Hello, Ada!\") {\n\
                 var i = 0\n\
                 while (i < 10000) { i += 1 }\n\
             }\n\
             println(label())\n\
         }\n";
    fs::write(&main_path, initial_main).unwrap();

    let mut session = WatchedRustProgram::start(
        &root,
        &["run", "--watch", "--headless", "--timings", "ui/main.prism"],
        &cache,
    );
    session.wait_stderr(|line| line.starts_with("timing: total to main"));

    // 1. Introduce a Rust compile error while the program runs.
    let library = root.join("core/src/lib.rs");
    let original_rust = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        original_rust.replace("format!(\"Hello, {name}!\")", "123"),
    )
    .unwrap();
    session.wait_stderr(|line| line.contains("error[E1011]: the Rust module does not build"));
    session.wait_stderr(|line| {
        line == "reload: not applied; the program keeps running its previous code"
    });
    assert!(
        !session
            .errors
            .iter()
            .any(|line| line == "watch: rebuilt the Rust library; restarting"),
        "a failed Rust build must not restart:\n{:#?}",
        session.errors
    );

    // 2. Fix Rust compilation, but break the signature of `greet` so Prism fails to check.
    fs::write(
        &library,
        original_rust
            .replace(
                "pub fn greet(name: &str) -> String",
                "pub fn greet(name: &str, loud: bool) -> String",
            )
            .replace(
                "format!(\"Hello, {name}!\")",
                "if loud { format!(\"HELLO, {name}!\") } else { format!(\"Hello, {name}!\") }",
            ),
    )
    .unwrap();
    session.wait_stderr(|line| line.contains("ui/main.prism"));
    session.wait_stderr(|line| {
        line == "reload: not applied; the program keeps running its previous code"
    });
    assert!(
        !session
            .errors
            .iter()
            .any(|line| line == "watch: rebuilt the Rust library; restarting"),
        "a breaking Rust signature change must not restart:\n{:#?}",
        session.errors
    );

    // 3. Update Prism to pass the new argument: checks cleanly against the rebuilt library and
    // restarts in a fresh process.
    fs::write(
        &main_path,
        initial_main.replace("greet(\"Ada\")", "greet(\"Ada\", true)"),
    )
    .unwrap();
    session.wait_stderr(|line| line == "watch: rebuilt the Rust library; restarting");
    session.wait_stdout(|line| line == "HELLO, Ada!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");
    session.stop();
}

/// Adding a Rust import to a running watch session, editing Prism beside the crate without
/// restarting, and then editing the crate to trigger a process restart.
#[test]
fn prism_edit_and_new_rust_import_under_watch_with_a_compiled_crate() {
    let root = greet_copy("watch-prism-and-rust");
    let cache = temporary("watch-prism-and-rust-cache");
    let main_path = root.join("ui/main.prism");
    let template = |imports: &str, body: &str| {
        format!(
            "package ui\n\n\
             {imports}\n\
             import /prism/core\n\n\
             fun label(): String = {body}\n\n\
             fun main() {{\n\
                 while (label() == \"plain\") {{\n\
                     var i = 0\n\
                     while (i < 10000) {{ i += 1 }}\n\
                 }}\n\
                 println(label())\n\
                 while (label() == \"Hello, Ada!\") {{\n\
                     var i = 0\n\
                     while (i < 10000) {{ i += 1 }}\n\
                 }}\n\
                 if (label() == \"Hello, Grace!\") {{\n\
                     println(label())\n\
                     while (label() == \"Hello, Grace!\") {{\n\
                         var i = 0\n\
                         while (i < 10000) {{ i += 1 }}\n\
                     }}\n\
                 }}\n\
             }}\n"
        )
    };
    fs::write(&main_path, template("", "\"plain\"")).unwrap();

    let mut session = WatchedRustProgram::start(
        &root,
        &["run", "--watch", "--headless", "--timings", "ui/main.prism"],
        &cache,
    );
    session.wait_stderr(|line| line.starts_with("timing: total to main"));

    // 1. Add the program's first Rust import while running: loads in-process without restart.
    fs::write(&main_path, template("import /core", "greet(\"Ada\")")).unwrap();
    session.wait_stderr(|line| line.starts_with("reload: applied "));

    // 2. Edit only Prism beside the unchanged crate: hot-reloads in-process, no restart.
    // Applying the reload flushes the previous line (`Hello, Ada!`) to stdout.
    fs::write(&main_path, template("import /core", "greet(\"Grace\")")).unwrap();
    session.wait_stderr(|line| line == "reload: applied ui/main.prism");
    session.wait_stdout(|line| line == "Hello, Ada!");
    session.drain_stderr();
    assert!(
        !session
            .errors
            .iter()
            .any(|line| line == "watch: rebuilt the Rust library; restarting"),
        "Prism edits beside an unchanged crate must not restart:\n{:#?}",
        session.errors
    );

    // 3. Edit the Rust crate: rebuilds in background, flushes `Hello, Grace!`, and restarts in a
    // fresh process which prints `Hey, Grace!` and returns.
    let library = root.join("core/src/lib.rs");
    let source = fs::read_to_string(&library).unwrap();
    fs::write(&library, source.replace("Hello, {name}!", "Hey, {name}!")).unwrap();
    session.wait_stderr(|line| line == "watch: rebuilt the Rust library; restarting");
    session.wait_stdout(|line| line == "Hey, Grace!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");
    let (printed, _) = session.stop();
    assert!(
        printed.iter().any(|line| line == "Hello, Grace!"),
        "expected Hello, Grace! printed before Rust restart:\n{:#?}",
        printed
    );
}

/// hot-reload: "A Program That Does Not Compile at Start Waits" for a Rust crate that fails to
/// compile at startup: the session watches the crate's files even without a dep-info file, and
/// starts the program once the crate is fixed.
#[test]
fn a_broken_crate_at_watch_start_waits_and_starts_when_fixed_with_a_compiled_crate() {
    let root = greet_copy("watch-broken-start");
    let cache = temporary("watch-broken-start-cache");
    let library = root.join("core/src/lib.rs");
    let original = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        original.replace("format!(\"Hello, {name}!\")", "123"),
    )
    .unwrap();

    let mut session = WatchedRustProgram::start(
        &root,
        &["run", "--watch", "--headless", "ui/main.prism"],
        &cache,
    );
    session.wait_stderr(|line| line.contains("error[E1011]: the Rust module does not build"));
    session.wait_stderr(|line| line == "watch: waiting for changes");

    // Fix the crate: the session builds it and starts `main`.
    fs::write(&library, &original).unwrap();
    session.wait_stdout(|line| line == "Hello, Ada!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");
    session.stop();
}
