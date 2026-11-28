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

/// Writes a minimal Rust crate at `directory` with package name `package_name` and `src/lib.rs`
/// content `source`, depending on the workspace `prism` crate by absolute path.
fn write_crate(directory: &Path, package_name: &str, source: &str) {
    fs::create_dir_all(directory.join("src")).unwrap();
    let prism_path = repository().join("crates/prism-rust");
    fs::write(
        directory.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n\n\
             [dependencies]\nprism = {{ path = \"{}\" }}\n",
            package_name,
            prism_path.display()
        ),
    )
    .unwrap();
    fs::write(directory.join("src/lib.rs"), source).unwrap();
}

/// rust-interop: "Two crates with the same Cargo name": two imported crates declaring the same
/// Cargo package name or normalized library crate name fail with `E1011` naming both crates
/// rather than silently misattributing exports.
#[test]
fn duplicate_cargo_names_are_rejected_with_e1011() {
    let root = temporary("dup-cargo-names");
    let cache = temporary("dup-cargo-names-cache");
    write_crate(
        &root.join("a"),
        "shared-crate",
        "#[prism::export]\npub fn from_a() -> i32 { 1 }\n",
    );
    write_crate(
        &root.join("b"),
        "shared-crate",
        "#[prism::export]\npub fn from_b() -> i32 { 2 }\n",
    );
    fs::create_dir_all(root.join("ui")).unwrap();
    fs::write(
        root.join("ui/main.prism"),
        "package ui\n\nimport /a\nimport /b\nimport /prism/core\n\n\
         fun main() {\n    println(fromA() + fromB())\n}\n",
    )
    .unwrap();

    let output = prism(&root, &["check", "ui/main.prism"], &cache);
    assert_ne!(output.status.code(), Some(0));
    let errors = stderr(&output);
    assert!(errors.contains("error[E1011]:"), "{}", errors);
    assert!(
        errors.contains("Cargo package name 'shared-crate'"),
        "{}",
        errors
    );
    assert!(
        errors.contains(&root.join("a").display().to_string()),
        "{}",
        errors
    );
    assert!(
        errors.contains(&root.join("b").display().to_string()),
        "{}",
        errors
    );
    assert!(!errors.contains("E4001"), "{}", errors);

    // Distinct package names that normalize to the same Rust crate name (`foo-bar` vs `foo_bar`).
    let manifest_a = fs::read_to_string(root.join("a/Cargo.toml"))
        .unwrap()
        .replace("shared-crate", "foo-bar");
    let manifest_b = fs::read_to_string(root.join("b/Cargo.toml"))
        .unwrap()
        .replace("shared-crate", "foo_bar");
    fs::write(root.join("a/Cargo.toml"), manifest_a).unwrap();
    fs::write(root.join("b/Cargo.toml"), manifest_b).unwrap();

    let output = prism(&root, &["check", "ui/main.prism"], &cache);
    assert_ne!(output.status.code(), Some(0));
    let errors = stderr(&output);
    assert!(errors.contains("error[E1011]:"), "{}", errors);
    assert!(errors.contains("Rust crate name 'foo_bar'"), "{}", errors);
    assert!(
        errors.contains(&root.join("a").display().to_string()),
        "{}",
        errors
    );
    assert!(
        errors.contains(&root.join("b").display().to_string()),
        "{}",
        errors
    );
    assert!(!errors.contains("E4001"), "{}", errors);
}

/// An edit saved after `rustc` compiles a crate and before `ld` finishes linking the umbrella
/// library must not poison `umbrella/state`: the next `prism run` must rebuild and print the
/// updated value.
#[test]
fn mid_build_edit_does_not_poison_rust_cache_with_a_compiled_crate() {
    let root = temporary("mid-build-edit");
    let cache = temporary("mid-build-edit-cache");
    let a_lib = root.join("a/src/lib.rs");
    let trigger = root.join("trigger");

    write_crate(
        &root.join("a"),
        "mid-edit-a",
        "#[prism::export]\npub fn value_a() -> i32 { 1 }\n",
    );
    write_crate(
        &root.join("b"),
        "mid-edit-b",
        "#[prism::export]\npub fn value_b() -> i32 { 10 }\n",
    );
    // `b/build.rs` runs concurrently with `a`'s compilation and before `ld` links the umbrella.
    // When `trigger` exists, it waits until `mid-edit-a`'s `.rlib` has been rewritten by `rustc`
    // (mtime > previous max mtime stored in `trigger`), then overwrites `a/src/lib.rs` with `3`
    // before exiting so `ld` links `a = 2` while disk already holds `a = 3`.
    let build_script = format!(
        "use std::fs;\n\
         use std::path::Path;\n\
         use std::time::{{Duration, Instant, UNIX_EPOCH}};\n\
         fn max_rlib_mtime(deps: &Path) -> u128 {{\n\
             let mut max = 0;\n\
             if let Ok(entries) = fs::read_dir(deps) {{\n\
                 for entry in entries.flatten() {{\n\
                     let name = entry.file_name().to_string_lossy().into_owned();\n\
                     if name.starts_with(\"libmid_edit_a\") && name.ends_with(\".rlib\") {{\n\
                         if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {{\n\
                             if let Ok(since) = modified.duration_since(UNIX_EPOCH) {{\n\
                                 max = max.max(since.as_nanos());\n\
                             }}\n\
                         }}\n\
                     }}\n\
                 }}\n\
             }}\n\
             max\n\
         }}\n\
         fn main() {{\n\
             let trigger = Path::new({trigger:?});\n\
             println!(\"cargo:rerun-if-changed={{}}\", trigger.display());\n\
             let Ok(text) = fs::read_to_string(trigger) else {{ return; }};\n\
             let Ok(previous) = text.trim().parse::<u128>() else {{ return; }};\n\
             let out_dir = std::env::var(\"OUT_DIR\").unwrap();\n\
             let deps = Path::new(&out_dir).join(\"../../../deps\");\n\
             let deadline = Instant::now() + Duration::from_secs(10);\n\
             while Instant::now() < deadline {{\n\
                 if max_rlib_mtime(&deps) > previous {{\n\
                     break;\n\
                 }}\n\
                 std::thread::sleep(Duration::from_millis(5));\n\
             }}\n\
             fs::write(trigger, \"done\").unwrap();\n\
             fs::write({a_lib:?}, \"#[prism::export]\\npub fn value_a() -> i32 {{ 3 }}\\n\").unwrap();\n\
         }}\n",
        trigger = trigger.display().to_string(),
        a_lib = a_lib.display().to_string(),
    );
    fs::write(&trigger, "idle").unwrap();
    fs::write(root.join("b/build.rs"), build_script).unwrap();
    fs::create_dir_all(root.join("ui")).unwrap();
    fs::write(
        root.join("ui/main.prism"),
        "package ui\n\nimport /a\nimport /b\nimport /prism/core\n\n\
         fun main() {\n    println(valueA())\n    println(valueB())\n}\n",
    )
    .unwrap();

    // Run 1: warm build (`value_a() == 1`).
    let run1 = prism(&root, &["run", "ui/main.prism"], &cache);
    assert_eq!(run1.status.code(), Some(0), "{}", stderr(&run1));
    assert_eq!(stdout(&run1), "1\n10\n", "{}", stderr(&run1));

    // Record the max mtime of `libmid_edit_a*.rlib` produced by Run 1.
    let deps_dir = rust_build().join("target/debug/deps");
    let mut prev_max_mtime: u128 = 0;
    if let Ok(entries) = fs::read_dir(&deps_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("libmid_edit_a") && name.ends_with(".rlib") {
                if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
                    if let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH) {
                        prev_max_mtime = prev_max_mtime.max(since.as_nanos());
                    }
                }
            }
        }
    }

    // Run 2: edit `a` to `2` and arm `trigger`; `b/build.rs` overwrites `a` with `3` after `a`
    // finishes compiling and before `ld` links the umbrella.
    fs::write(&a_lib, "#[prism::export]\npub fn value_a() -> i32 { 2 }\n").unwrap();
    fs::write(&trigger, prev_max_mtime.to_string()).unwrap();

    let run2 = prism(&root, &["run", "ui/main.prism"], &cache);
    assert_eq!(run2.status.code(), Some(0), "{}", stderr(&run2));
    assert_eq!(stdout(&run2), "2\n10\n", "{}", stderr(&run2));
    assert!(
        fs::read_to_string(&a_lib).unwrap().contains("{ 3 }"),
        "build.rs must have overwritten a/src/lib.rs mid-build"
    );

    // Run 3: without any further edit, the cache must NOT be poisoned with `2` — cargo must
    // rebuild `3` and run it.
    let run3 = prism(&root, &["run", "ui/main.prism"], &cache);
    assert_eq!(run3.status.code(), Some(0), "{}", stderr(&run3));
    assert_eq!(stdout(&run3), "3\n10\n", "{}", stderr(&run3));
    assert!(
        cargo_ran(&run3),
        "expected Run 3 to rebuild:\n{}",
        stderr(&run3)
    );

    // Run 4: now that the clean state is recorded, cargo does not run again.
    let run4 = prism(&root, &["run", "ui/main.prism"], &cache);
    assert_eq!(run4.status.code(), Some(0), "{}", stderr(&run4));
    assert_eq!(stdout(&run4), "3\n10\n", "{}", stderr(&run4));
    assert!(
        !cargo_ran(&run4),
        "expected Run 4 to hit clean cache:\n{}",
        stderr(&run4)
    );
}

/// Rapid overlapping Rust edits (`1 -> 2 -> 3 -> 4`) under `--watch` must converge to `4` and
/// leave the build cache unpoisoned for subsequent `prism run` invocations.
#[test]
fn rapid_overlapping_rust_edits_under_watch_converge_to_latest_with_a_compiled_crate() {
    let root = temporary("watch-rapid");
    let cache = temporary("watch-rapid-cache");
    let lib = root.join("core/src/lib.rs");
    let rust_source = |n: i32| format!("#[prism::export]\npub fn version() -> i32 {{ {} }}\n", n);
    write_crate(&root.join("core"), "watch-rapid-core", &rust_source(1));
    fs::create_dir_all(root.join("ui")).unwrap();
    fs::write(
        root.join("ui/main.prism"),
        "package ui\n\nimport /core\nimport /prism/core\n\n\
         fun main() {\n    println(version())\n}\n",
    )
    .unwrap();

    let mut session = WatchedRustProgram::start(
        &root,
        &["run", "--watch", "--headless", "ui/main.prism"],
        &cache,
    );
    session.wait_stdout(|line| line == "1");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");

    // Overlapping rapid edits while cargo rebuilds `2` and `3`.
    fs::write(&lib, rust_source(2)).unwrap();
    std::thread::sleep(Duration::from_millis(25));
    fs::write(&lib, rust_source(3)).unwrap();
    std::thread::sleep(Duration::from_millis(25));
    fs::write(&lib, rust_source(4)).unwrap();

    session.wait_stdout(|line| line == "4");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");
    session.stop();

    // A fresh `prism run` must also print `4` (proving `umbrella/state` was not poisoned).
    let fresh = prism(&root, &["run", "ui/main.prism"], &cache);
    assert_eq!(fresh.status.code(), Some(0), "{}", stderr(&fresh));
    assert_eq!(stdout(&fresh), "4\n", "{}", stderr(&fresh));
}

/// Adding `mod extra;` to a crate before creating `src/extra.rs` fails to build under `--watch`,
/// and creating `src/extra.rs` afterwards triggers a rebuild and process restart.
#[test]
fn watch_recovers_when_missing_mod_file_is_created_with_a_compiled_crate() {
    let root = greet_copy("watch-missing-mod");
    let cache = temporary("watch-missing-mod-cache");
    let library = root.join("core/src/lib.rs");

    let mut session = WatchedRustProgram::start(
        &root,
        &["run", "--watch", "--headless", "ui/main.prism"],
        &cache,
    );
    session.wait_stdout(|line| line == "Hello, Ada!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");

    // Reference `mod extra;` before `core/src/extra.rs` exists.
    let original = fs::read_to_string(&library).unwrap();
    let with_mod = format!(
        "{}\nmod extra;\n",
        original.replace("format!(\"Hello, {name}!\")", "extra::greeting(name)")
    );
    fs::write(&library, with_mod).unwrap();
    session.wait_stderr(|line| line.contains("error[E1011]: the Rust module does not build"));
    session.wait_stderr(|line| line == "watch: waiting for changes");

    // Create `core/src/extra.rs`: the watcher sees the new file under the failing crate's `src/`
    // directory, rebuilds, and restarts into the new output.
    fs::write(
        root.join("core/src/extra.rs"),
        "pub fn greeting(name: &str) -> String {\n    format!(\"Welcome, {name}!\")\n}\n",
    )
    .unwrap();
    session.wait_stderr(|line| line == "watch: rebuilt the Rust library; restarting");
    session.wait_stdout(|line| line == "Welcome, Ada!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");
    session.stop();
}

/// Under `--watch --edits`, an edit that switches or adds a Rust crate after a Rust library is
/// already loaded cannot replace the process in place and must exit non-zero with a clear error.
#[test]
fn watch_edits_rejects_changing_loaded_rust_library_with_a_compiled_crate() {
    let root = temporary("watch-edits-rust");
    let cache = temporary("watch-edits-rust-cache");
    write_crate(
        &root.join("a"),
        "watch-edits-a",
        "#[prism::export]\npub fn value_a() -> i32 { 1 }\n",
    );
    write_crate(
        &root.join("b"),
        "watch-edits-b",
        "#[prism::export]\npub fn value_b() -> i32 { 2 }\n",
    );
    fs::create_dir_all(root.join("ui")).unwrap();
    fs::write(
        root.join("ui/main.prism"),
        "package ui\n\nimport /a\nimport /prism/core\n\n\
         fun main() {\n    println(valueA())\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("ui/main.prism.v2"),
        "package ui\n\nimport /b\nimport /prism/core\n\n\
         fun main() {\n    println(valueB())\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("edits.txt"),
        "after exit: edit ui/main.prism ui/main.prism.v2\n",
    )
    .unwrap();

    let output = prism(
        &root,
        &[
            "run",
            "--watch",
            "--edits",
            "edits.txt",
            "--headless",
            "ui/main.prism",
        ],
        &cache,
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(stdout(&output), "1\n", "{}", stderr(&output));
    assert!(
        stderr(&output).contains(
            "watch: restarting the process for a changed Rust library is not supported with --edits"
        ),
        "{}",
        stderr(&output)
    );
}

/// A Rust input file whose modification time lies in the future (for example clock skew) must
/// never poison `umbrella/state`, yet must not trigger an infinite `cargo build` + `execv`
/// restart loop under `--watch`: the session runs once, reloads Prism edits normally, and on a
/// real Rust edit (even one whose mtime also lies in the future) restarts exactly once.
#[test]
fn future_mtime_rust_file_under_watch_does_not_restart_loop_with_a_compiled_crate() {
    let root = greet_copy("watch-future-mtime");
    let cache = temporary("watch-future-mtime-cache");
    let library = root.join("core/src/lib.rs");
    let main_path = root.join("ui/main.prism");

    let set_future_mtime = |path: &Path| {
        let future = std::time::SystemTime::now() + Duration::from_secs(60);
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(future)
            .unwrap();
    };
    set_future_mtime(&library);

    let mut session = WatchedRustProgram::start(
        &root,
        &["run", "--watch", "--headless", "ui/main.prism"],
        &cache,
    );
    session.wait_stdout(|line| line == "Hello, Ada!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");

    // Edit a Prism file while `core/src/lib.rs` still has a future mtime: the watch session must
    // stay responsive and must not have looped restarts.
    let prism_source = fs::read_to_string(&main_path).unwrap();
    fs::write(&main_path, prism_source.replace("Ada", "Grace")).unwrap();
    session.wait_stdout(|line| line == "Hello, Grace!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");

    // Now make a real Rust edit whose mtime is ALSO in the future: must restart exactly once.
    let rust_source = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        rust_source.replace("Hello, {name}!", "Hi, {name}!"),
    )
    .unwrap();
    set_future_mtime(&library);
    session.wait_stderr(|line| line == "watch: rebuilt the Rust library; restarting");
    session.wait_stdout(|line| line == "Hi, Grace!");
    session.wait_stderr(|line| line == "watch: main returned with status 0; waiting for changes");

    // Brief settle window to confirm the fresh process does not immediately kick off a second
    // restart loop.
    std::thread::sleep(Duration::from_millis(300));
    let (printed, errors) = session.stop();
    let restarts = errors
        .iter()
        .filter(|line| line.as_str() == "watch: rebuilt the Rust library; restarting")
        .count();
    assert_eq!(
        restarts, 1,
        "expected exactly one restart (no future-mtime loop):\n{:#?}",
        errors
    );
    let ada_runs = printed
        .iter()
        .filter(|line| line.as_str() == "Hello, Ada!")
        .count();
    let hi_runs = printed
        .iter()
        .filter(|line| line.as_str() == "Hi, Grace!")
        .count();
    assert_eq!(
        ada_runs, 1,
        "expected exactly one initial run:\n{:#?}",
        printed
    );
    assert_eq!(
        hi_runs, 1,
        "expected exactly one restarted run:\n{:#?}",
        printed
    );
}
