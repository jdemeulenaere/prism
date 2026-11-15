//! Scenarios of the build cache and of compilation avoidance (the `build-cache` spec, and
//! "Compilation Avoidance via ABI Hashes", "Instances Are Planned per Program", "Instances Are
//! Keyed by Their Record and Type Arguments" and "Code Generation Avoidance" of
//! `compilation-and-abi`), run against the `prism` binary.
//!
//! Each test builds a workspace and a cache in temporary directories, runs `prism check
//! --explain-cache` or `prism run --explain-cache` with `PRISM_CACHE` set, edits files between
//! runs and compares the explanation lines (D11 of `abi-cache`, D10 of `instance-cache`). Tests
//! are named after the scenarios they protect.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

fn unique_temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "prism_cache_e2e_{}_{}_{}",
        name,
        nanos,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

/// A workspace and a cache, both in temporary directories removed on drop.
///
/// The cache starts with the entries of the library files that took over `/prism/core`, which
/// a check and a run of a program importing it in another directory write: the library's
/// entries are shared by every workspace (the `build-cache` spec, "Library entries are shared
/// between workspaces"), so [`Workspace::entries`] leaves them out and the explanations leave
/// out the library's lines.
struct Workspace {
    root: PathBuf,
    cache: PathBuf,
    /// The entries the library wrote before the test.
    library_entries: BTreeSet<PathBuf>,
}

impl Workspace {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let base = unique_temp_dir(name);
        let mut workspace = Self {
            root: base.join("workspace"),
            cache: base.join("cache"),
            library_entries: BTreeSet::new(),
        };
        let warm_up = base.join("warm-up");
        fs::create_dir_all(&warm_up).unwrap();
        fs::write(
            warm_up.join("main.prism"),
            "import /prism/core\nfun main() {}\n",
        )
        .unwrap();
        for command in ["check", "run"] {
            let output = Command::new(env!("CARGO_BIN_EXE_prism"))
                .current_dir(&warm_up)
                .env("PRISM_CACHE", &workspace.cache)
                .args([command, "main.prism"])
                .output()
                .expect("failed to execute prism CLI");
            assert_success(&output);
        }
        workspace.library_entries = workspace.all_entries();
        for (path, source) in files {
            workspace.write(path, source);
        }
        workspace
    }

    fn write(&self, path: &str, source: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    /// Runs `prism <args...>` in the workspace root with `PRISM_CACHE` set to `cache`.
    fn run_with_cache(&self, cache: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_prism"))
            .current_dir(&self.root)
            .env("PRISM_CACHE", cache)
            .args(args)
            .output()
            .expect("failed to execute prism CLI")
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_with_cache(self.cache.to_str().unwrap(), args)
    }

    /// The explanation lines of a successful `prism check --explain-cache <entry>`.
    fn explain(&self, entry: &str) -> Vec<String> {
        let output = self.run(&["check", "--explain-cache", entry]);
        assert_success(&output);
        explanation(&output)
    }

    /// A successful `prism run --explain-cache <entry>`: its standard output and the
    /// explanation lines it printed to stderr.
    fn run_explain(&self, entry: &str) -> (String, Vec<String>) {
        let output = self.run(&["run", "--explain-cache", entry]);
        assert_success(&output);
        (
            String::from_utf8_lossy(&output.stdout).to_string(),
            run_explanation(&output),
        )
    }

    /// Every file and directory under the workspace root.
    fn tree(&self) -> BTreeSet<PathBuf> {
        let mut paths = BTreeSet::new();
        collect(&self.root, &mut paths);
        paths
    }

    /// Every file under the cache's entry directories, but the library's.
    fn entries(&self) -> BTreeSet<PathBuf> {
        self.all_entries()
            .difference(&self.library_entries)
            .cloned()
            .collect()
    }

    /// The entries of [`Self::entries`] whose header names the kind `kind` (`index`).
    fn entries_of_kind(&self, kind: &str) -> Vec<PathBuf> {
        let header = format!(
            "prism-cache {}\nkind {}\n",
            prism_cli::cache::FORMAT_VERSION,
            kind
        );
        self.entries()
            .into_iter()
            .filter(|entry| fs::read(entry).is_ok_and(|bytes| bytes.starts_with(header.as_bytes())))
            .collect()
    }

    /// Every file under the cache's entry directories.
    fn all_entries(&self) -> BTreeSet<PathBuf> {
        let mut paths = BTreeSet::new();
        if self.cache.is_dir() {
            collect(
                &self
                    .cache
                    .join(format!("v{}", prism_cli::cache::FORMAT_VERSION)),
                &mut paths,
            );
        }
        paths.into_iter().filter(|p| p.is_file()).collect()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Some(base) = self.root.parent() {
            fs::remove_dir_all(base).ok();
        }
    }
}

fn collect(dir: &Path, paths: &mut BTreeSet<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        paths.insert(path.clone());
        if path.is_dir() {
            collect(&path, paths);
        }
    }
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The lines after `Cache: ...`, without their indentation and without the library's.
fn explanation(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .skip_while(|line| !line.starts_with("Cache: "))
        .skip(1)
        .map(|line| line.trim().to_string())
        .filter(|line| !is_library_line(line))
        .collect()
}

/// The explanation lines a `prism run --explain-cache` printed to stderr, after `Cache: ...`,
/// without the library's.
fn run_explanation(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .skip_while(|line| !line.starts_with("Cache: "))
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .map(|line| line.trim().to_string())
        .filter(|line| !is_library_line(line))
        .collect()
}

/// Whether an explanation line is about a library file or an instance of a library generic:
/// its path is under one of the reserved roots (D13 of `packages-and-imports`).
fn is_library_line(line: &str) -> bool {
    line.split_once(' ').is_some_and(|(_, rest)| {
        rest.trim_start_matches("instance ")
            .split_once('/')
            .is_some_and(|(root, _)| prism_library::is_reserved_root(root))
    })
}

/// The report without the explanation.
fn report(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .take_while(|line| !line.starts_with("Cache: "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn lines(expected: &[&str]) -> Vec<String> {
    expected.iter().map(|line| line.to_string()).collect()
}

const TEXT: &str = "package lib\npublic fun shout(s: &String): String = s.clone()\n";
const MAIN: &str = "package app\nimport /lib/text\nfun f(s: String): String = shout(s)\n";

fn text_workspace(name: &str) -> Workspace {
    Workspace::new(name, &[("lib/text.prism", TEXT), ("app/main.prism", MAIN)])
}

// --- Compilation avoidance

/// compilation-and-abi: "Modifying non-generic function body".
#[test]
fn modifying_non_generic_function_body() {
    let workspace = text_workspace("body");
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/text.prism", "checked app/main.prism"])
    );
    workspace.write(
        "lib/text.prism",
        "package lib\npublic fun shout(s: &String): String {\n    val t = s.clone()\n    return t\n}\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/text.prism", "reused app/main.prism"])
    );
}

/// The files of "Editing a getter recompiles nothing downstream" and "A property's type is part
/// of the ABI" (`compilation-and-abi`): a library exporting an extension property with a getter,
/// and an importer reading it.
const GEO: &str = "package lib\npublic struct Box : Copy { val w: Int }\npublic val Box.twice: Int get() = w * 2\n";
const BOX_MAIN: &str =
    "package app\nimport /lib/geo\nimport /prism/core\nfun main() { println(Box(3).twice) }\n";

/// compilation-and-abi: "Editing a getter recompiles nothing downstream".
#[test]
fn editing_a_getter_recompiles_nothing_downstream() {
    let workspace = Workspace::new(
        "getter",
        &[("lib/geo.prism", GEO), ("app/main.prism", BOX_MAIN)],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "6\n");
    workspace.write("lib/geo.prism", &GEO.replace("w * 2", "w + w + 1"));
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "7\n");
    assert!(
        explained.contains(&"checked lib/geo.prism".to_string()),
        "{:?}",
        explained
    );
    assert!(
        explained.contains(&"reused app/main.prism".to_string()),
        "{:?}",
        explained
    );
}

/// compilation-and-abi: "A property's type is part of the ABI".
#[test]
fn a_property_s_type_is_part_of_the_abi() {
    let workspace = Workspace::new(
        "property-type",
        &[("lib/geo.prism", GEO), ("app/main.prism", BOX_MAIN)],
    );
    workspace.explain("app/main.prism");
    workspace.write(
        "lib/geo.prism",
        &GEO.replace("twice: Int get() = w * 2", "twice: Double get() = 2.0"),
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/geo.prism", "checked app/main.prism"])
    );
}

/// The files of "A setter body is not part of the ABI" and "Adding a setter changes the ABI"
/// (`compilation-and-abi`, D5 of `writable-extension-properties`): a library exporting a
/// writable extension property, and an importer assigning it.
const COUNT: &str = "package lib\npublic struct Counter { public var n: Int }\npublic var Counter.count: Int get() = n set(value) { n = value }\n";
const COUNT_MAIN: &str = "package app\nimport /lib/count\nimport /prism/core\nfun main() { val c = Counter(0); c.count = 2; println(c.n) }\n";

/// The ABI hash `prism abi <file>` prints, and its exported symbol lines.
fn abi_of(workspace: &Workspace, file: &str) -> (String, Vec<String>) {
    let output = workspace.run(&["abi", file]);
    assert_success(&output);
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    let hash = text
        .lines()
        .find_map(|line| line.strip_prefix("ABI Hash: "))
        .expect("an ABI hash")
        .to_string();
    let symbols = text
        .lines()
        .filter(|line| line.starts_with("  public "))
        .map(|line| line.trim().to_string())
        .collect();
    (hash, symbols)
}

/// compilation-and-abi: "A setter body is not part of the ABI".
#[test]
fn a_setter_body_is_not_part_of_the_abi() {
    let workspace = Workspace::new(
        "setter-body",
        &[("lib/count.prism", COUNT), ("app/main.prism", COUNT_MAIN)],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "2\n");
    let (hash, symbols) = abi_of(&workspace, "lib/count.prism");
    assert!(
        symbols.contains(&"public var Counter.count: Int".to_string()),
        "{:?}",
        symbols
    );
    workspace.write(
        "lib/count.prism",
        &COUNT.replace("{ n = value }", "{ n = value + 1 }"),
    );
    assert_eq!(abi_of(&workspace, "lib/count.prism").0, hash);
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "3\n");
    assert!(
        explained.contains(&"checked lib/count.prism".to_string())
            && explained.contains(&"reused app/main.prism".to_string()),
        "{:?}",
        explained
    );
}

/// compilation-and-abi: "Adding a setter changes the ABI".
#[test]
fn adding_a_setter_changes_the_abi() {
    let read_only = "package lib\npublic struct Counter { public var n: Int }\npublic val Counter.count: Int get() = n\n";
    let main = "package app\nimport /lib/count\nimport /prism/core\nfun main() { println(Counter(4).count) }\n";
    let workspace = Workspace::new(
        "setter-added",
        &[("lib/count.prism", read_only), ("app/main.prism", main)],
    );
    workspace.explain("app/main.prism");
    let (hash, _) = abi_of(&workspace, "lib/count.prism");
    workspace.write("lib/count.prism", COUNT);
    assert_ne!(abi_of(&workspace, "lib/count.prism").0, hash);
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/count.prism", "checked app/main.prism"])
    );
}

/// The files of "Changing a field default" and "A body edit beside a field default"
/// (`compilation-and-abi`): a library exporting a struct whose field has a default, and an
/// importer constructing it without that field.
const MODEL: &str =
    "package lib\npublic struct Model { public val count: Int = 0 }\nfun helper(): Int = 1\n";
const MODEL_MAIN: &str =
    "package app\nimport /lib/model\nimport /prism/core\nfun main() { println(Model().count) }\n";

/// compilation-and-abi: "Changing a field default" (D4 of `struct-field-defaults`).
#[test]
fn changing_a_field_default() {
    let workspace = Workspace::new(
        "field-default",
        &[("lib/model.prism", MODEL), ("app/main.prism", MODEL_MAIN)],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "0\n");
    workspace.write(
        "lib/model.prism",
        &MODEL.replace("count: Int = 0", "count: Int = 1"),
    );
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "1\n");
    assert!(
        explained.contains(&"checked lib/model.prism".to_string())
            && explained.contains(&"checked app/main.prism".to_string()),
        "{:?}",
        explained
    );
}

/// compilation-and-abi: "A body edit beside a field default" (D4 of `struct-field-defaults`).
#[test]
fn a_body_edit_beside_a_field_default() {
    let workspace = Workspace::new(
        "field-default-body",
        &[("lib/model.prism", MODEL), ("app/main.prism", MODEL_MAIN)],
    );
    workspace.run_explain("app/main.prism");
    workspace.write(
        "lib/model.prism",
        &MODEL.replace("helper(): Int = 1", "helper(): Int = 2"),
    );
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "0\n");
    assert!(
        explained.contains(&"checked lib/model.prism".to_string())
            && explained.contains(&"reused app/main.prism".to_string()),
        "{:?}",
        explained
    );
}

/// compilation-and-abi: "Instances of generic members": `isEmpty`, `isNotEmpty` and `indices`
/// are generics of the member file `kotlin/collections/List`, which files call without
/// importing it, directly or through
/// another generic, and whose instances are planned for the program and cached like an import's
/// (D4 of `core-library-in-prism`).
#[test]
fn instances_of_generic_members() {
    let workspace = Workspace::new(
        "generic_members",
        &[
            (
                "lib/check.prism",
                "package lib\npublic fun empty(xs: &List<String>): Bool = xs.isEmpty()\npublic fun <T> count(xs: &List<T>): Int {\n    var n = 0\n    for (i in xs.indices) n += 1\n    return n\n}\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /lib/check\nimport /prism/collections\nimport /prism/core\nfun main() {\n    val xs = listOf(\"a\")\n    println(xs.isNotEmpty() && !empty(xs) && count(xs) == 1)\n}\n",
            ),
        ],
    );
    let all_lines = |output: &Output| -> Vec<String> {
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .skip_while(|line| !line.starts_with("Cache: "))
            .skip(1)
            .take_while(|line| line.starts_with("  "))
            .map(|line| line.trim().to_string())
            .collect()
    };
    for verb in ["instantiate", "reused instance"] {
        let output = workspace.run(&["run", "--explain-cache", "app/main.prism"]);
        assert_success(&output);
        assert_eq!(String::from_utf8_lossy(&output.stdout), "true\n");
        let explained = all_lines(&output);
        for instance in [
            "kotlin/collections/List::List.isEmpty<String>",
            "kotlin/collections/List::List.isNotEmpty<String>",
            "kotlin/collections/List::List.indices<String>",
            "lib/check::count<String>",
        ] {
            let line = format!("{} {}", verb, instance);
            assert!(explained.contains(&line), "{}: {:?}", line, explained);
        }
    }
}

/// compilation-and-abi: "Modifying public function signature".
#[test]
fn modifying_public_function_signature() {
    let workspace = Workspace::new(
        "signature",
        &[
            ("lib/text.prism", TEXT),
            (
                "app/main.prism",
                "package app\nimport /lib/text\npublic fun greet(s: String): String = shout(s)\n",
            ),
            (
                "app/cli.prism",
                "package app\nimport main\nfun run(): String = greet(\"a\")\n",
            ),
        ],
    );
    assert_eq!(
        workspace.explain("app/cli.prism"),
        lines(&[
            "checked lib/text.prism",
            "checked app/main.prism",
            "checked app/cli.prism"
        ])
    );
    workspace.write(
        "lib/text.prism",
        "package lib\npublic fun shout(s: &String, n: Int = 1): String = s.clone()\n",
    );
    assert_eq!(
        workspace.explain("app/cli.prism"),
        lines(&[
            "checked lib/text.prism",
            "checked app/main.prism",
            "reused app/cli.prism"
        ])
    );
}

/// compilation-and-abi: "An incompatible signature change is reported in the importer".
#[test]
fn an_incompatible_signature_change_is_reported_in_the_importer() {
    let workspace = text_workspace("incompatible");
    workspace.explain("app/main.prism");
    workspace.write(
        "lib/text.prism",
        "package lib\npublic fun shout(s: Int): String = \"\"\n",
    );
    let output = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E4004]"), "{}", stderr);
    assert!(stderr.contains("main.prism"), "{}", stderr);
}

/// compilation-and-abi: "Marking a parameter escaping changes the hashes".
#[test]
fn marking_a_parameter_escaping_changes_the_hashes() {
    let workspace = Workspace::new(
        "escaping",
        &[
            (
                "lib/store.prism",
                "package lib\npublic fun store(f: () -> Unit): Int = 1\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /lib/store\nfun f(): Int = store { }\n",
            ),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/store.prism", "checked app/main.prism"])
    );
    workspace.write(
        "lib/store.prism",
        "package lib\npublic fun store(f: escaping () -> Unit): Int = 1\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/store.prism", "checked app/main.prism"])
    );
}

/// compilation-and-abi: "Making a parameter vararg changes the hash".
#[test]
fn making_a_parameter_vararg_changes_the_hash() {
    let workspace = Workspace::new(
        "vararg",
        &[
            (
                "lib/math.prism",
                "package lib\npublic fun sum(xs: List<Int>): Int = xs.size\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/collections\nimport /lib/math\nfun f(): Int = sum(listOf(1))\n",
            ),
        ],
    );
    assert!(workspace
        .explain("app/main.prism")
        .contains(&"checked app/main.prism".to_string()));
    workspace.write(
        "lib/math.prism",
        "package lib\npublic fun sum(vararg xs: Int): Int = xs.size\n",
    );
    let output = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E4004]"), "{}", stderr);
    // A reused verdict would have passed: the importer was checked again.
    assert!(stderr.contains("main.prism"), "{}", stderr);
}

/// compilation-and-abi: "Modifying private helper function".
#[test]
fn modifying_private_helper_function() {
    let with_helper = |helper: &str| {
        format!(
            "package lib\n{}public fun shout(s: &String): String = s.clone()\n",
            helper
        )
    };
    let workspace = Workspace::new(
        "private",
        &[
            ("lib/text.prism", &with_helper("fun a(): Int = 1\n")),
            ("app/main.prism", MAIN),
        ],
    );
    workspace.explain("app/main.prism");
    // Added, modified, then removed (`a`); returning to an earlier content would be a hit.
    for helper in [
        "fun a(): Int = 1\nfun b(): Int = 2\n",
        "fun a(): Int = 1\nfun b(n: Int): Int = n\n",
        "fun b(n: Int): Int = n\n",
    ] {
        workspace.write("lib/text.prism", &with_helper(helper));
        assert_eq!(
            workspace.explain("app/main.prism"),
            lines(&["checked lib/text.prism", "reused app/main.prism"]),
            "after changing the helper to {:?}",
            helper
        );
    }
}

/// compilation-and-abi: "A failing file is checked again".
#[test]
fn a_failing_file_is_checked_again() {
    let workspace = Workspace::new(
        "failing",
        &[
            ("lib/text.prism", TEXT),
            (
                "app/main.prism",
                "package app\nimport /lib/text\nfun f(s: String): Int = shout(s)\n",
            ),
        ],
    );
    let first = workspace.run(&["check", "app/main.prism"]);
    let entries = workspace.entries();
    let second = workspace.run(&["check", "app/main.prism"]);
    assert!(!first.status.success() && !second.status.success());
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(stderr.contains("error[E4005]") || stderr.contains("error[E4002]"));
    assert_eq!(first.stderr, second.stderr);
    assert_eq!(
        workspace.entries(),
        entries,
        "a failing file records nothing"
    );
    assert_eq!(entries.len(), 1, "only lib/text passed: {:?}", entries);
}

/// compilation-and-abi: "Cached and uncached checks agree".
#[test]
fn cached_and_uncached_checks_agree() {
    let workspace = text_workspace("agree");
    let uncached = workspace.run(&["check", "--no-cache", "."]);
    workspace.run(&["check", "."]);
    let warm = workspace.run(&["check", "."]);
    assert_success(&warm);
    assert_eq!(uncached.stdout, warm.stdout);
    assert_eq!(uncached.status.code(), warm.status.code());

    workspace.write("app/main.prism", "package app\nfun f(): Int = \"s\"\n");
    let uncached = workspace.run(&["check", "--no-cache", "."]);
    let cached = workspace.run(&["check", "."]);
    assert!(!cached.status.success());
    assert_eq!(uncached.stdout, cached.stdout);
    assert_eq!(uncached.stderr, cached.stderr);
    assert_eq!(uncached.status.code(), cached.status.code());
}

// --- Instances planned per program (D7 and D10 of `instance-cache`)

const BOX: &str =
    "package lib\npublic fun <T> drop(x: T): Int = 1\npublic fun <T> keep(x: T): T = x\n";

/// compilation-and-abi: "Polymorphic calls are instantiated with their caller".
#[test]
fn polymorphic_calls_are_instantiated_with_their_caller() {
    let workspace = Workspace::new(
        "polymorphic",
        &[
            ("lib/box.prism", BOX),
            (
                "app/a.prism",
                "package app\nimport /lib/box\npublic fun <T> wrap(x: T): T = keep(x)\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nimport a\nfun main() { println(wrap(1)) }\n",
            ),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked lib/box.prism",
            "checked app/a.prism",
            "checked app/main.prism",
            "instantiate app/a::wrap<Int>",
            "instantiate lib/box::keep<Int>",
        ])
    );
}

/// compilation-and-abi: "Transitive instances through a module the caller does not import".
#[test]
fn transitive_instances_through_a_module_the_caller_does_not_import() {
    let workspace = Workspace::new(
        "transitive",
        &[
            (
                "lib/util.prism",
                "package lib\npublic struct Pair<A, B>(val a: A, val b: B)\n\
                 public fun <T : Copy> twin(x: T): Pair<T, T> = Pair(x, x)\n",
            ),
            (
                "lib/box.prism",
                "package lib\nimport /lib/util\n\
                 public fun <T : Copy> first(x: T): T = twin(x).a\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nimport /lib/box\nfun main() { println(first(7)) }\n",
            ),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked lib/util.prism",
            "checked lib/box.prism",
            "checked app/main.prism",
            "instantiate lib/box::first<Int>",
            "instantiate lib/util::twin<Int>",
        ])
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "reused lib/util.prism",
            "reused lib/box.prism",
            "reused app/main.prism",
            "instantiate lib/box::first<Int>",
            "instantiate lib/util::twin<Int>",
        ])
    );
}

/// build-cache: "Two callers of one instance".
#[test]
fn two_callers_of_one_instance() {
    let workspace = Workspace::new(
        "two_callers",
        &[
            ("lib/box.prism", BOX),
            (
                "app/a.prism",
                "package app\nimport /lib/box\npublic fun a(): Int = keep(1)\n",
            ),
            (
                "app/b.prism",
                "package app\nimport /lib/box\npublic fun b(): Int = keep(1)\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nimport a\nimport b\nfun main() { println(a() + b()) }\n",
            ),
        ],
    );
    let explanation = workspace.explain("app/main.prism");
    assert_eq!(explanation.len(), 5, "{:?}", explanation);
    assert_eq!(explanation[4], "instantiate lib/box::keep<Int>");
    assert!(explanation[..4]
        .iter()
        .all(|line| line.starts_with("checked ")));
}

/// build-cache: "Explaining an instance of a generic extension".
#[test]
fn explaining_an_instance_of_a_generic_extension() {
    let library = "package lib\npublic struct Box<T>(val value: T)\n\
                   public fun <T> Box<T>.size(): Int = 1\n";
    let workspace = Workspace::new(
        "extension_instance",
        &[
            ("lib/box.prism", library),
            (
                "app/main.prism",
                "package app\nimport /lib/box\nfun f(): Int = Box(1).size()\n",
            ),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked lib/box.prism",
            "checked app/main.prism",
            "instantiate lib/box::Box.size<Int>",
        ])
    );
    workspace.write(
        "lib/box.prism",
        &library.replace("<T> Box<T>", "<U> Box<U>"),
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked lib/box.prism",
            "reused app/main.prism",
            "instantiate lib/box::Box.size<Int>",
        ])
    );
}

const PING: &str = "package a\nimport /a/y\n\
     public struct Box<T>(val v: T)\n\
     public fun <T> ping(x: T, n: Int): Int = if (n == 0) 0 else pong(Box(x), n - 1)\n";
const PONG: &str = "package a\nimport /a/x\npublic fun <T> pong(x: T, n: Int): Int = ping(x, n)\n";

/// generics: "Polymorphic recursion found from reused verdicts".
#[test]
fn polymorphic_recursion_found_from_reused_verdicts() {
    let workspace = Workspace::new("recursion", &[("a/x.prism", PING), ("a/y.prism", PONG)]);
    let first = workspace.run(&["check", "a/x.prism"]);
    let entries = workspace.entries();
    let second = workspace.run(&["check", "a/x.prism"]);
    for output in [&first, &second] {
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("error[E6004]"), "{}", stderr);
        assert!(stderr.contains("'a/x::ping'") && stderr.contains("'a/y::pong'"));
    }
    assert_eq!(first.stderr, second.stderr);
    assert!(!entries.is_empty(), "each file alone passes Phase 2");
    assert_eq!(
        workspace.entries(),
        entries,
        "the second check writes no entry"
    );
}

// --- The cache itself

/// build-cache: "Cache directory override".
#[test]
fn cache_directory_override() {
    let workspace = text_workspace("override");
    let output = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(&format!("Cache: {}", workspace.cache.display())),
        "{}",
        stdout
    );
    assert_eq!(workspace.entries().len(), 2);
    assert!(workspace.cache.join("CACHEDIR.TAG").is_file());
}

/// build-cache: "Checking writes nothing in the workspace".
#[test]
fn checking_writes_nothing_in_the_workspace() {
    let workspace = text_workspace("nothing_written");
    let before = workspace.tree();
    workspace.explain("app/main.prism");
    workspace.explain(".");
    assert_eq!(workspace.tree(), before);
}

/// build-cache: "Cache shared across checkouts".
#[test]
fn cache_shared_across_checkouts() {
    let first = program_workspace("checkout_one");
    first.explain("app/main.prism");
    first.run_explain("app/main.prism");
    let second = program_workspace("checkout_two");
    let output = second.run_with_cache(
        first.cache.to_str().unwrap(),
        &["check", "--explain-cache", "app/main.prism"],
    );
    assert_success(&output);
    assert_eq!(
        explanation(&output),
        lines(&[
            "reused lib/box.prism",
            "reused app/main.prism",
            "reused instance lib/box::keep<Int>"
        ])
    );
    let output = second.run_with_cache(
        first.cache.to_str().unwrap(),
        &["run", "--explain-cache", "app/main.prism"],
    );
    assert_success(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1\n");
    assert_eq!(run_explanation(&output), lines(&WARM));
}

/// build-cache: "Unchanged workspace reuses every file", which is also the system-invariants
/// scenario "Identical inputs produce cache hit" for Phase 2.
#[test]
fn unchanged_workspace_reuses_every_file() {
    let workspace = text_workspace("unchanged");
    workspace.explain(".");
    assert_eq!(
        workspace.explain("."),
        lines(&["reused lib/text.prism", "reused app/main.prism"])
    );
}

/// build-cache: "Comment-only edit re-checks the file alone".
#[test]
fn comment_only_edit_re_checks_the_file_alone() {
    let workspace = text_workspace("comment");
    workspace.explain("app/main.prism");
    workspace.write("lib/text.prism", &format!("{}// a note\n", TEXT));
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/text.prism", "reused app/main.prism"])
    );
}

/// build-cache: "Corrupt entry is a miss", for the check entries of the two files and for the
/// index entry of the entry's package, whose other file the program only outlines.
#[test]
fn corrupt_entry_is_a_miss() {
    let workspace = text_workspace("corrupt");
    // A file large enough for its package's outlines to be worth an index entry.
    workspace.write(
        "app/draft.prism",
        &format!(
            "package app\nfun draft(): Int = 1\n// {}\n",
            "x".repeat(8 * 1024)
        ),
    );
    workspace.explain("app/main.prism");
    let entries = workspace.entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(workspace.entries_of_kind("index").len(), 1);
    for (index, entry) in entries.iter().enumerate() {
        if index == 0 {
            let text = fs::read(entry).unwrap();
            fs::write(entry, &text[..text.len() / 2]).unwrap();
        } else {
            fs::write(entry, "garbage\n").unwrap();
        }
    }
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/text.prism", "checked app/main.prism"])
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["reused lib/text.prism", "reused app/main.prism"])
    );
}

/// build-cache: "Unwritable cache directory".
#[test]
fn unwritable_cache_directory() {
    let workspace = text_workspace("unwritable");
    let file = workspace.root.parent().unwrap().join("not-a-directory");
    fs::write(&file, "a regular file").unwrap();
    let without = workspace.run(&["check", "--no-cache", "app/main.prism"]);
    for _ in 0..2 {
        let output = workspace.run_with_cache(
            file.to_str().unwrap(),
            &["check", "--explain-cache", "app/main.prism"],
        );
        assert_success(&output);
        assert!(output.stderr.is_empty());
        assert_eq!(report(&output), report(&without));
        assert_eq!(
            explanation(&output),
            lines(&["checked lib/text.prism", "checked app/main.prism"])
        );
    }
}

/// build-cache: "Concurrent checks share a cache".
#[test]
fn concurrent_checks_share_a_cache() {
    let workspace = Workspace::new(
        "concurrent",
        &[
            ("lib/box.prism", BOX),
            // Large enough for the outlines of `lib` to be worth an index entry.
            (
                "lib/text.prism",
                &format!("{}// {}\n", TEXT, "x".repeat(8 * 1024)),
            ),
            (
                "app/main.prism",
                "package app\nimport /lib/text\nimport /lib/box\nfun f(s: String): String = keep(shout(s))\n",
            ),
        ],
    );
    let children: Vec<_> = (0..8)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_prism"))
                .current_dir(&workspace.root)
                .env("PRISM_CACHE", &workspace.cache)
                .args(["check", "."])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let outputs: Vec<Output> = children
        .into_iter()
        .map(|child| child.wait_with_output().unwrap())
        .collect();
    for output in &outputs {
        assert_success(output);
        assert_eq!(output.stdout, outputs[0].stdout);
    }
    // The eight processes also wrote and read the index entry of `lib`, whose second file is
    // outlined before it is parsed.
    assert_eq!(workspace.entries_of_kind("index").len(), 1);
    assert_eq!(
        workspace.explain("."),
        lines(&[
            "reused lib/box.prism",
            "reused lib/text.prism",
            "reused app/main.prism",
            "instantiate lib/box::keep<String>",
        ])
    );
}

/// build-cache: "Checking without the cache".
#[test]
fn checking_without_the_cache() {
    let workspace = text_workspace("without");
    let before = workspace.all_entries();
    let output = workspace.run(&["check", "--no-cache", "--explain-cache", "app/main.prism"]);
    assert_success(&output);
    assert_eq!(workspace.all_entries(), before, "--no-cache writes nothing");

    workspace.explain("app/main.prism");
    let entries = workspace.entries();
    for output in [
        workspace.run(&["check", "--explain-cache", "--no-cache", "app/main.prism"]),
        workspace.run_with_cache("off", &["check", "--explain-cache", "app/main.prism"]),
    ] {
        assert_success(&output);
        assert!(String::from_utf8_lossy(&output.stdout).contains("Cache: off"));
        assert_eq!(
            explanation(&output),
            lines(&["checked lib/text.prism", "checked app/main.prism"])
        );
    }
    assert_eq!(workspace.entries(), entries);
}

// --- Reachable type definitions (D2 of `codegen-aggregates`)

const GEO_CORE: &str = "package geo\n\
     public struct Vec : Copy { val x: Int }\n\
     public fun origin(): Vec = Vec(0)\n";
const GEO_SHAPES: &str = "package geo\nimport /geo/core\n\
     public struct Circle : Copy { val center: Vec, val r: Int }\n\
     public fun unit(): Circle = Circle(origin(), 1)\n";
const GEO_MAIN: &str =
    "package app\nimport /prism/core\nimport /geo/shapes\nfun main() { println(unit().r) }\n";

fn geo_workspace(name: &str) -> Workspace {
    let workspace = Workspace::new(
        name,
        &[
            ("geo/core.prism", GEO_CORE),
            ("geo/shapes.prism", GEO_SHAPES),
            ("app/main.prism", GEO_MAIN),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked geo/core.prism",
            "checked geo/shapes.prism",
            "checked app/main.prism"
        ])
    );
    workspace
}

/// The standard output of `prism run app/main.prism`, which must succeed.
fn run_main(workspace: &Workspace) -> String {
    let output = workspace.run(&["run", "app/main.prism"]);
    assert_success(&output);
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// compilation-and-abi: "A field added to a transitively reached type". `app/main` imports only
/// `geo/shapes`, whose ABI records the definition of `geo/core`'s `Vec`, so a field added to
/// `Vec` changes that ABI too and re-checks `app/main`.
#[test]
fn a_field_added_to_a_transitively_reached_type() {
    let workspace = geo_workspace("reachable_field");
    assert_eq!(run_main(&workspace), "1\n");
    workspace.write(
        "geo/core.prism",
        "package geo\n\
         public struct Vec : Copy { val x: Int, val y: Int }\n\
         public fun origin(): Vec = Vec(0, 0)\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked geo/core.prism",
            "checked geo/shapes.prism",
            "checked app/main.prism"
        ])
    );
    assert_eq!(run_main(&workspace), "1\n");
}

/// compilation-and-abi: "A body change in the defining file".
#[test]
fn a_body_change_in_the_defining_file() {
    let workspace = geo_workspace("reachable_body");
    workspace.write("geo/core.prism", &GEO_CORE.replace("Vec(0)\n", "Vec(5)\n"));
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked geo/core.prism",
            "reused geo/shapes.prism",
            "reused app/main.prism"
        ])
    );
    assert_eq!(run_main(&workspace), "1\n");
}

// --- prism run with the cache (D9 of `instance-cache`)

const KEEP: &str = "package lib\npublic fun <T> keep(x: T): T = x\n";
const KEEP_MAIN: &str =
    "package app\nimport /prism/core\nimport /lib/box\nfun main() { println(keep(1)) }\n";
const COLD: [&str; 3] = [
    "checked lib/box.prism",
    "checked app/main.prism",
    "instantiate lib/box::keep<Int>",
];
const WARM: [&str; 3] = [
    "reused lib/box.prism",
    "reused app/main.prism",
    "reused instance lib/box::keep<Int>",
];

/// The program of "Explaining a warm check": `app/main` prints `keep(1)` of `lib/box`.
fn program_workspace(name: &str) -> Workspace {
    Workspace::new(
        name,
        &[("lib/box.prism", KEEP), ("app/main.prism", KEEP_MAIN)],
    )
}

/// build-cache: "Explaining a warm check".
#[test]
fn explaining_a_warm_check() {
    let workspace = program_workspace("warm_check");
    assert_eq!(workspace.explain("app/main.prism"), lines(&COLD));
    let output = workspace.run(&["run", "app/main.prism"]);
    assert_success(&output);
    assert_eq!(workspace.explain("app/main.prism"), lines(&WARM));
    // The library files come first, reused here: the workspace's cache already holds the
    // entries another workspace wrote for the files of the former `/prism/core`, which the
    // program imports.
    let output = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    let all = all_explanation_lines(&output);
    assert_eq!(
        all[..5],
        lines(&[
            "reused kotlin/Primitives.prism",
            "reused kotlin/collections/List.prism",
            "reused kotlin/io/Console.prism",
            "reused prism/Equality.prism",
            "reused lib/box.prism"
        ])
    );
    // A program that mentions no library name lists no library file: no file of the library
    // is an input of every program (D13 of `packages-and-imports`).
    workspace.write(
        "app/main.prism",
        "package app\nimport /lib/box\nfun main() { keep(1) }\n",
    );
    let output = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    assert_eq!(
        all_explanation_lines(&output),
        lines(&[
            "reused lib/box.prism",
            "checked app/main.prism",
            "reused instance lib/box::keep<Int>"
        ])
    );
}

/// The lines after `Cache: ...` of a `prism check --explain-cache`, the library's included.
fn all_explanation_lines(output: &Output) -> Vec<String> {
    assert_success(output);
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .skip_while(|line| !line.starts_with("Cache: "))
        .skip(1)
        .map(|line| line.trim().to_string())
        .collect()
}

/// The explanation lines of `prism check --explain-cache main.prism` on a file holding
/// `source`, alone in a new workspace with a cache no workspace used before.
fn explain_alone(name: &str, source: &str) -> Vec<String> {
    let base = unique_temp_dir(name);
    fs::write(base.join("main.prism"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(&base)
        .env("PRISM_CACHE", base.join("cache"))
        .args(["check", "--explain-cache", "main.prism"])
        .output()
        .unwrap();
    let explained = all_explanation_lines(&output);
    fs::remove_dir_all(&base).ok();
    explained
}

/// standard-library: "Unreached modules are not parsed", compilation-and-abi: "A file that
/// mentions no member depends on no member file", and build-cache: "Explaining a warm
/// check", on a cache no workspace used before: a program reaches the library files that
/// declare a name it mentions, and no other.
#[test]
fn unreached_modules_are_not_parsed() {
    assert_eq!(
        explain_alone("unreached", "fun main() {}\n"),
        lines(&["checked main.prism"])
    );
    let printing = explain_alone("unreached_println", "fun main() { println(1) }\n");
    assert!(
        printing.contains(&"checked kotlin/io/Console.prism".to_string()),
        "{:?}",
        printing
    );
    assert_eq!(printing.last().unwrap(), "checked main.prism");
    assert!(
        !printing.iter().any(|line| line.contains(" androidx/")),
        "{:?}",
        printing
    );
}

/// standard-library: "An imported module is parsed" (`explicit-library`, D13 of
/// `packages-and-imports`): an import of a former module reaches the files that took it
/// over, the files their mentions reach, and no other.
#[test]
fn an_imported_module_is_parsed() {
    let explained = explain_alone(
        "imported_module",
        "import /prism/compose/runtime\n\nfun main() {}\n",
    );
    for file in [
        "androidx/compose/runtime/Runtime.prism",
        "androidx/compose/runtime/snapshots/SnapshotStateList.prism",
        "main.prism",
    ] {
        assert!(
            explained.contains(&format!("checked {}", file)),
            "{} in {:?}",
            file,
            explained
        );
    }
    assert!(
        !explained
            .iter()
            .any(|line| line.contains("androidx/compose/ui")
                || line.contains("androidx/compose/material3")),
        "{:?}",
        explained
    );
}

/// build-cache: "Reordering imports changes only the key" (`explicit-library`, D9 and D14):
/// swapping a file's two imports checks that file again, reuses its importer, and keeps its
/// diagnostics and ABI hash.
#[test]
fn reordering_imports_changes_only_the_key() {
    let base = unique_temp_dir("reordered_imports");
    fs::create_dir_all(base.join("lib")).unwrap();
    fs::write(
        base.join("lib/text.prism"),
        "package lib\n\nimport /prism/collections\nimport /prism/core\n\npublic fun shout(n: Int): Int {\n    println(listOf(n).size)\n    return n\n}\n",
    )
    .unwrap();
    fs::write(
        base.join("main.prism"),
        "import /lib/text\n\nfun main() { val n = shout(1) }\n",
    )
    .unwrap();
    let check = || {
        Command::new(env!("CARGO_BIN_EXE_prism"))
            .current_dir(&base)
            .env("PRISM_CACHE", base.join("cache"))
            .args(["check", "--explain-cache", "main.prism"])
            .output()
            .unwrap()
    };
    let abi_of = |output: &Output| -> String {
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .find(|line| line.contains("lib/text.prism (package"))
            .unwrap_or_else(|| panic!("{:?}", output))
            .to_string()
    };
    let first = check();
    assert_success(&first);
    fs::write(
        base.join("lib/text.prism"),
        "package lib\n\nimport /prism/core\nimport /prism/collections\n\npublic fun shout(n: Int): Int {\n    println(listOf(n).size)\n    return n\n}\n",
    )
    .unwrap();
    let second = check();
    let lines_of = all_explanation_lines(&second);
    assert!(
        lines_of.contains(&"checked lib/text.prism".to_string()),
        "{:?}",
        lines_of
    );
    assert!(
        lines_of.contains(&"reused main.prism".to_string()),
        "{:?}",
        lines_of
    );
    assert_eq!(abi_of(&first), abi_of(&second));
    assert_eq!(String::from_utf8_lossy(&second.stderr), "");
    fs::remove_dir_all(&base).ok();
}

/// standard-library: "The composer module is not in the prelude" (`compose-runtime`): a file
/// without imports never reaches the composer protocol, and one importing its former module
/// reaches the file that took it over.
#[test]
fn the_composer_module_is_not_in_the_prelude() {
    let without = explain_alone("composer_module", "fun main() {}\n").join("\n");
    assert!(
        !without.contains("prism/compose/Composer.prism"),
        "{}",
        without
    );
    let with = explain_alone(
        "composer_module_imported",
        "import /prism/composer\n\nfun main() { invalidate(0) }\n",
    )
    .join("\n");
    assert!(with.contains("prism/compose/Composer.prism"), "{}", with);
}

/// standard-library: "The UI modules are not in the prelude" (`ui-toolkit`,
/// `explicit-library`): a file without imports reaches no file under `androidx/`, and one
/// importing the former material3 module reaches the file that took it over and the toolkit
/// and runtime files it reaches, and not the composer protocol.
#[test]
fn the_ui_modules_are_not_in_the_prelude() {
    let without = explain_alone("ui_modules", "fun main() {}\n");
    assert!(
        !without.iter().any(|line| line.contains(" androidx/")),
        "{:?}",
        without
    );
    let with = explain_alone(
        "ui_modules_imported",
        "import /prism/compose/material3\n\nfun main() {}\n",
    );
    for file in [
        "androidx/compose/material3/Material3.prism",
        "androidx/compose/ui/node/Nodes.prism",
        "androidx/compose/ui/Modifier.prism",
        "androidx/compose/foundation/layout/Layout.prism",
        "androidx/compose/runtime/Runtime.prism",
    ] {
        assert!(
            with.contains(&format!("checked {}", file)),
            "{} in {:?}",
            file,
            with
        );
    }
    assert!(
        !with
            .iter()
            .any(|line| line.ends_with("prism/compose/Composer.prism")),
        "{:?}",
        with
    );
}

/// build-cache: "Library entries are shared between workspaces".
#[test]
fn library_entries_are_shared_between_workspaces() {
    let base = unique_temp_dir("shared_library");
    let cache = base.join("cache");
    let mut outputs = Vec::new();
    for name in ["first", "second"] {
        let root = base.join(name);
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("main.prism"),
            format!(
                "import /prism/collections\nimport /prism/compose/runtime\nimport /prism/core\n\nfun main() {{ println(listOf(\"{}\").size) }}\n",
                name
            ),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_prism"))
            .current_dir(&root)
            .env("PRISM_CACHE", &cache)
            .args(["check", "--explain-cache", "main.prism"])
            .output()
            .unwrap();
        outputs.push(all_explanation_lines(&output));
    }
    // The files that took over the three former modules, in check order.
    let library = [
        "kotlin/Primitives.prism",
        "kotlin/collections/List.prism",
        "kotlin/collections/Collections.prism",
        "prism/Equality.prism",
        "androidx/compose/runtime/Runtime.prism",
        "androidx/compose/runtime/snapshots/SnapshotStateList.prism",
        "kotlin/io/Console.prism",
    ];
    let expected = |verb: &str| -> Vec<String> {
        let mut expected: Vec<String> = library
            .iter()
            .map(|file| format!("{} {}", verb, file))
            .collect();
        expected.push("checked main.prism".to_string());
        // `listOf` is a library generic (D10 of `vararg`), instantiated for the program; a
        // check plans instances without caching their code.
        expected.push("instantiate kotlin/collections/Collections::listOf<String>".to_string());
        expected
    };
    assert_eq!(outputs[0], expected("checked"));
    assert_eq!(outputs[1], expected("reused"));
    fs::remove_dir_all(&base).ok();
}

/// build-cache: "Explaining a warm run".
#[test]
fn explaining_a_warm_run() {
    let workspace = program_workspace("warm_run");
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        ("1\n".to_string(), lines(&COLD))
    );
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        ("1\n".to_string(), lines(&WARM))
    );
}

/// build-cache: "A checked program compiles its units".
#[test]
fn a_checked_program_compiles_its_units() {
    let workspace = program_workspace("compiles_its_units");
    assert_success(&workspace.run(&["check", "app/main.prism"]));
    assert_eq!(
        workspace.run_explain("app/main.prism").1,
        lines(&[
            "compiled lib/box.prism",
            "compiled app/main.prism",
            "instantiate lib/box::keep<Int>",
        ])
    );
}

/// build-cache: "An unchanged program compiles nothing".
#[test]
fn an_unchanged_program_compiles_nothing() {
    let workspace = program_workspace("compiles_nothing");
    workspace.run_explain("app/main.prism");
    let entries = workspace.entries();
    assert_eq!(workspace.run_explain("app/main.prism").1, lines(&WARM));
    assert_eq!(workspace.entries(), entries, "a warm run writes no entry");
}

/// build-cache: "Running without the cache".
#[test]
fn running_without_the_cache() {
    let workspace = program_workspace("run_without");
    workspace.run_explain("app/main.prism");
    let entries = workspace.entries();
    for output in [
        workspace.run(&["run", "--no-cache", "--explain-cache", "app/main.prism"]),
        workspace.run_with_cache("off", &["run", "--explain-cache", "app/main.prism"]),
    ] {
        assert_success(&output);
        assert_eq!(String::from_utf8_lossy(&output.stdout), "1\n");
        assert!(String::from_utf8_lossy(&output.stderr).contains("Cache: off"));
        assert_eq!(run_explanation(&output), lines(&COLD));
    }
    assert_eq!(workspace.entries(), entries, "no entry is written");
}

/// build-cache: "Running writes nothing in the workspace".
#[test]
fn running_writes_nothing_in_the_workspace() {
    let workspace = program_workspace("run_nothing_written");
    let before = workspace.tree();
    workspace.run_explain("app/main.prism");
    assert_eq!(workspace.run_explain("app/main.prism").1, lines(&WARM));
    assert_eq!(workspace.tree(), before);
}

/// build-cache: "Corrupt code entry is a miss".
#[test]
fn corrupt_code_entry_is_a_miss() {
    let workspace = program_workspace("corrupt_code");
    let cold = workspace.run_explain("app/main.prism");
    let entries = workspace.entries();
    assert!(entries.len() >= 5, "{:?}", entries);
    for (index, entry) in entries.iter().enumerate() {
        let bytes = fs::read(entry).unwrap();
        if index % 2 == 0 {
            fs::write(entry, &bytes[..bytes.len() / 2]).unwrap();
        } else {
            fs::write(entry, "garbage\n").unwrap();
        }
    }
    assert_eq!(workspace.run_explain("app/main.prism"), cold);
    assert_eq!(workspace.run_explain("app/main.prism").1, lines(&WARM));
}

/// A flipped byte in the middle of a code entry's body is a miss too: the checksum catches it.
#[test]
fn a_flipped_code_byte_is_a_miss() {
    let workspace = program_workspace("flipped_code");
    workspace.run_explain("app/main.prism");
    for entry in workspace.entries() {
        let mut bytes = fs::read(&entry).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0x01;
        fs::write(&entry, bytes).unwrap();
    }
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        ("1\n".to_string(), lines(&COLD))
    );
}

/// build-cache: "Unwritable cache directory for a run".
#[test]
fn unwritable_cache_directory_for_a_run() {
    let workspace = program_workspace("unwritable_run");
    let file = workspace.root.parent().unwrap().join("not-a-directory");
    fs::write(&file, "a regular file").unwrap();
    let without = workspace.run(&["run", "--no-cache", "app/main.prism"]);
    for _ in 0..2 {
        let output = workspace.run_with_cache(file.to_str().unwrap(), &["run", "app/main.prism"]);
        assert_eq!(output.status.code(), without.status.code());
        assert_eq!(output.stdout, without.stdout);
        assert!(
            output.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// build-cache: "Concurrent runs share a cache".
#[test]
fn concurrent_runs_share_a_cache() {
    let workspace = program_workspace("concurrent_runs");
    let children: Vec<_> = (0..8)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_prism"))
                .current_dir(&workspace.root)
                .env("PRISM_CACHE", &workspace.cache)
                .args(["run", "app/main.prism"])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert_success(&output);
        assert_eq!(String::from_utf8_lossy(&output.stdout), "1\n");
    }
    assert_eq!(workspace.run_explain("app/main.prism").1, lines(&WARM));
}

/// build-cache: "A missing record is rebuilt from its file".
#[test]
fn a_missing_record_is_rebuilt_from_its_file() {
    let workspace = program_workspace("missing_record");
    workspace.run_explain("app/main.prism");
    let mut removed = 0;
    for entry in workspace.entries() {
        let header = format!(
            "prism-cache {}\nkind record\n",
            prism_cli::cache::FORMAT_VERSION
        );
        if fs::read(&entry).unwrap().starts_with(header.as_bytes()) {
            fs::remove_file(entry).unwrap();
            removed += 1;
        }
    }
    assert_eq!(removed, 1);
    workspace.write(
        "app/main.prism",
        "package app\nimport /prism/core\nimport /lib/box\nfun main() { println(keep(1)); println(keep(\"a\")) }\n",
    );
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        (
            "1\na\n".to_string(),
            lines(&[
                "checked lib/box.prism",
                "checked app/main.prism",
                "reused instance lib/box::keep<Int>",
                "instantiate lib/box::keep<String>",
            ])
        )
    );
}

// --- Compilation and code generation avoidance (`compilation-and-abi`)

/// compilation-and-abi: "Modifying a generic function body re-checks no importer".
#[test]
fn modifying_a_generic_function_body_re_checks_no_importer() {
    let workspace = program_workspace("generic_body_importer");
    assert_eq!(workspace.explain("app/main.prism"), lines(&COLD));
    workspace.write(
        "lib/box.prism",
        "package lib\npublic fun <T> keep(x: T): T { val y = x; return y }\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked lib/box.prism",
            "reused app/main.prism",
            "instantiate lib/box::keep<Int>",
        ])
    );
}

/// The workspace of "Changing generic function body": `app/a` calls `keep(1)`, `app/b` calls
/// `drop("s")`, and `app/main` imports both.
fn two_generics_workspace(name: &str, a: &str) -> Workspace {
    Workspace::new(
        name,
        &[
            ("lib/box.prism", BOX),
            (
                "app/a.prism",
                &format!(
                    "package app\nimport /lib/box\npublic fun a(): Int = {}\n",
                    a
                ),
            ),
            (
                "app/b.prism",
                "package app\nimport /lib/box\npublic fun b(): Int = drop(\"s\")\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nimport a\nimport b\nfun main() { println(a()); println(b()) }\n",
            ),
        ],
    )
}

/// compilation-and-abi: "Changing generic function body".
#[test]
fn changing_generic_function_body() {
    let workspace = two_generics_workspace("generic_body", "keep(1)");
    workspace.run_explain("app/main.prism");
    workspace.write(
        "lib/box.prism",
        &BOX.replace("): T = x", "): T { val y = x; return y }"),
    );
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        (
            "1\n1\n".to_string(),
            lines(&[
                "checked lib/box.prism",
                "reused app/a.prism",
                "reused app/b.prism",
                "reused app/main.prism",
                "reused instance lib/box::drop<String>",
                "instantiate lib/box::keep<Int>",
            ])
        )
    );
}

/// compilation-and-abi: "Changing a generic signature instantiates again".
#[test]
fn changing_a_generic_signature_instantiates_again() {
    let workspace = two_generics_workspace("generic_signature_run", "drop(1)");
    workspace.run_explain("app/main.prism");
    workspace.write("lib/box.prism", &BOX.replace("drop(x: T)", "drop(x: &T)"));
    workspace.write(
        "app/a.prism",
        "package app\nimport /lib/box\npublic fun a(): Int = drop(&1)\n",
    );
    workspace.write(
        "app/b.prism",
        "package app\nimport /lib/box\npublic fun b(): Int = drop(&\"s\")\n",
    );
    let (stdout, explanation) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "1\n1\n");
    assert!(explanation.contains(&"checked lib/box.prism".to_string()));
    assert!(explanation.contains(&"checked app/a.prism".to_string()));
    assert!(explanation.contains(&"instantiate lib/box::drop<Int>".to_string()));
}

/// compilation-and-abi: "A type argument gains a field".
#[test]
fn a_type_argument_gains_a_field() {
    let workspace = Workspace::new(
        "type_argument_field",
        &[
            ("lib/box.prism", KEEP),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nimport /lib/box\nstruct Thing(val a: Int)\n\
                 fun main() { println(keep(Thing(1)).a); println(keep(2)) }\n",
            ),
        ],
    );
    workspace.run_explain("app/main.prism");
    workspace.write(
        "app/main.prism",
        "package app\nimport /prism/core\nimport /lib/box\nstruct Thing(val b: Int, val a: Int)\n\
         fun main() { println(keep(Thing(0, 1)).a); println(keep(2)) }\n",
    );
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        (
            "1\n2\n".to_string(),
            lines(&[
                "reused lib/box.prism",
                "checked app/main.prism",
                "reused instance lib/box::keep<Int>",
                "instantiate lib/box::keep<app/main::Thing>",
            ])
        )
    );
}

/// The program of "A private helper's signature change regenerates the instances".
fn helper_workspace(name: &str, helper: &str) -> Workspace {
    Workspace::new(
        name,
        &[
            (
                "lib/box.prism",
                &format!(
                    "package lib\npublic fun <T> outer(x: T, n: Int): Int = helper(n)\n{}\n",
                    helper
                ),
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nimport /lib/box\nfun main() { println(outer(\"a\", 1)) }\n",
            ),
        ],
    )
}

/// compilation-and-abi: "A private helper's signature change regenerates the instances".
#[test]
fn a_private_helpers_signature_change_regenerates_the_instances() {
    let workspace = helper_workspace("helper_signature", "fun helper(n: Int): Int = n + 1");
    assert_eq!(workspace.run_explain("app/main.prism").0, "2\n");
    workspace.write(
        "lib/box.prism",
        "package lib\npublic fun <T> outer(x: T, n: Int): Int = helper(n)\nfun helper(n: &Int): Int = n\n",
    );
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        (
            "1\n".to_string(),
            lines(&[
                "checked lib/box.prism",
                "reused app/main.prism",
                "instantiate lib/box::outer<String>",
            ])
        )
    );
}

/// compilation-and-abi: "A private helper's body change keeps the instances".
#[test]
fn a_private_helpers_body_change_keeps_the_instances() {
    let workspace = helper_workspace("helper_body", "fun helper(n: Int): Int = n + 1");
    assert_eq!(workspace.run_explain("app/main.prism").0, "2\n");
    workspace.write(
        "lib/box.prism",
        "package lib\npublic fun <T> outer(x: T, n: Int): Int = helper(n)\nfun helper(n: Int): Int = n + 2\n",
    );
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        (
            "3\n".to_string(),
            lines(&[
                "checked lib/box.prism",
                "reused app/main.prism",
                "reused instance lib/box::outer<String>",
            ])
        )
    );
}

/// compilation-and-abi: "A body edit regenerates one file's code".
#[test]
fn a_body_edit_regenerates_one_files_code() {
    let workspace = Workspace::new(
        "body_edit_code",
        &[
            ("lib/text.prism", TEXT),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nimport /lib/text\nfun main() { println(shout(\"a\")) }\n",
            ),
        ],
    );
    assert_eq!(workspace.run_explain("app/main.prism").0, "a\n");
    workspace.write(
        "lib/text.prism",
        "package lib\npublic fun shout(s: &String): String = s + \"!\"\n",
    );
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        (
            "a!\n".to_string(),
            lines(&["checked lib/text.prism", "reused app/main.prism"])
        )
    );
}

// --- code-generation: "Compiled Units Are Relocatable Artifacts"

/// code-generation: "Cached units run as fresh ones".
#[test]
fn cached_units_run_as_fresh_ones() {
    let workspace = Workspace::new(
        "cached_units",
        &[
            (
                "lib/text.prism",
                "package lib\npublic val greeting: String = \"hello\"\n\
                 public struct Named(val name: String, val n: Int)\n\
                 public fun <T> label(x: T, name: String): Named = Named(name + \"!\", 1)\n\
                 public fun shout(s: &String): String = s + \"?\"\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nimport /prism/collections\nimport /lib/text\n\
                 fun apply(f: (String) -> String, s: String): String = f(s)\n\
                 fun main() {\n\
                     val n = label(1, shout(greeting))\n\
                     println(n.name)\n\
                     val xs = listOf(n.name.clone(), \"x\")\n\
                     println(xs.size)\n\
                     println(apply({ s -> s + greeting }, \"a\"))\n\
                 }\n",
            ),
        ],
    );
    let run = || {
        let output = workspace.run(&[
            "run",
            "--check-allocations",
            "--explain-cache",
            "app/main.prism",
        ]);
        assert_success(&output);
        (
            String::from_utf8_lossy(&output.stdout).to_string(),
            run_explanation(&output),
        )
    };
    let (cold, _) = run();
    assert_eq!(cold, "hello?!\n2\nahello\n");
    let (warm, explanation) = run();
    assert_eq!(warm, cold);
    assert!(
        explanation.iter().all(|line| line.starts_with("reused ")),
        "{:?}",
        explanation
    );
}

/// code-generation: "Dumps never read the cache".
#[test]
fn dumps_never_read_the_cache() {
    let workspace = program_workspace("dumps");
    let before = workspace.run(&["dump-clif", "app/main.prism"]);
    assert_success(&before);
    workspace.run_explain("app/main.prism");
    let after = workspace.run(&["dump-clif", "app/main.prism"]);
    assert_eq!(before.stdout, after.stdout);
    let instances = workspace.run(&["dump-clif", "--instances", "app/main.prism"]);
    assert_success(&instances);
}

// --- Operator functions and equality operators (operator-conventions)

const VECTOR_PLUS: &str =
    "package geometry\npublic struct Vector2 : Copy { val x: Int, val y: Int }\n\
     public fun Vector2.plus(other: Vector2): Vector2 = Vector2(x + other.x, y + other.y)\n";
const VECTOR_MAIN: &str = "package app\nimport /geometry/vector\n\
     fun f(a: Vector2, b: Vector2): Vector2 = a.plus(b)\n";

/// compilation-and-abi: "Marking a function operator changes the hash".
#[test]
fn marking_a_function_operator_changes_the_hash() {
    let workspace = Workspace::new(
        "operator_flag",
        &[
            ("geometry/vector.prism", VECTOR_PLUS),
            ("app/main.prism", VECTOR_MAIN),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked geometry/vector.prism", "checked app/main.prism"])
    );
    workspace.write(
        "geometry/vector.prism",
        &VECTOR_PLUS.replace(
            "public fun Vector2.plus",
            "public operator fun Vector2.plus",
        ),
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked geometry/vector.prism", "checked app/main.prism"])
    );
}

const USER_MODEL: &str = "package models\npublic struct User { val id: Int, val name: String }\n";
const USER_EQUALS: &str = "public operator fun User.equals(other: &User): Bool = id == other.id\n";
const USER_MAIN: &str = "package app\nimport /prism/core\nimport /lib/box\nimport /models/user\n\
     fun main() { println(keep(User(1, \"a\")).id) }\n";

/// compilation-and-abi: "Adding an equality operator changes the type's definition".
#[test]
fn adding_an_equality_operator_changes_the_type_s_definition() {
    let workspace = Workspace::new(
        "equality_flag",
        &[
            ("lib/box.prism", KEEP),
            ("models/user.prism", USER_MODEL),
            ("app/main.prism", USER_MAIN),
        ],
    );
    workspace.run_explain("app/main.prism");
    workspace.write(
        "models/user.prism",
        &format!("{}{}", USER_MODEL, USER_EQUALS),
    );
    assert_eq!(
        workspace.run_explain("app/main.prism"),
        (
            "1\n".to_string(),
            lines(&[
                "reused lib/box.prism",
                "checked models/user.prism",
                "checked app/main.prism",
                "instantiate lib/box::keep<models/user::User>",
            ])
        )
    );
}

/// compilation-and-abi: "Editing an operator body recompiles nothing downstream".
#[test]
fn editing_an_operator_body_recompiles_nothing_downstream() {
    let plus = "public operator fun User.plus(other: &User): Int = id + other.id\n";
    let workspace = Workspace::new(
        "operator_body",
        &[
            ("lib/box.prism", KEEP),
            (
                "models/user.prism",
                &format!("{}{}{}", USER_MODEL, USER_EQUALS, plus),
            ),
            ("app/main.prism", USER_MAIN),
        ],
    );
    workspace.run_explain("app/main.prism");
    workspace.write(
        "models/user.prism",
        &format!(
            "{}{}{}",
            USER_MODEL,
            USER_EQUALS.replace("id == other.id", "name == other.name"),
            plus.replace("id + other.id", "id - other.id")
        ),
    );
    let (output, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(output, "1\n");
    assert!(
        explained.contains(&"checked models/user.prism".to_string())
            && explained.contains(&"reused app/main.prism".to_string())
            && explained.contains(&"reused instance lib/box::keep<models/user::User>".to_string()),
        "{:?}",
        explained
    );
}

// --- Drop and clone hooks (drop-and-clone-hooks)

const SESSION_LIB: &str = "package lib\npublic struct Session(val id: Int)\n";
const SESSION_IMPORTER: &str = "package app\nimport /lib/net\nfun f(s: Session) {}\n";

/// The ABI hash `prism abi <file>` prints.
fn abi_hash(workspace: &Workspace, file: &str) -> String {
    let output = workspace.run(&["abi", file]);
    assert_success(&output);
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.split("ABI Hash: ").nth(1).map(str::to_string))
        .expect("an ABI hash")
}

/// compilation-and-abi: "Adding a drop hook changes the hashes".
#[test]
fn adding_a_drop_hook_changes_the_hashes() {
    let workspace = Workspace::new(
        "drop_hook_flag",
        &[
            ("lib/net.prism", SESSION_LIB),
            ("app/main.prism", SESSION_IMPORTER),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/net.prism", "checked app/main.prism"])
    );
    let before = abi_hash(&workspace, "lib/net.prism");
    workspace.write(
        "lib/net.prism",
        &format!("{}operator mut fun Session.drop() {{}}\n", SESSION_LIB),
    );
    assert_ne!(abi_hash(&workspace, "lib/net.prism"), before);
    let abi = workspace.run(&["abi", "lib/net.prism"]);
    assert!(
        String::from_utf8_lossy(&abi.stdout)
            .contains("  public struct Session { val id: Int } with a drop hook\n"),
        "{}",
        String::from_utf8_lossy(&abi.stdout)
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/net.prism", "checked app/main.prism"])
    );
}

/// compilation-and-abi: "A reachable type's hook is recorded".
#[test]
fn a_reachable_type_s_hook_is_recorded() {
    let workspace = Workspace::new(
        "reachable_hook",
        &[(
            "lib/a.prism",
            "package lib\nstruct Secret { val k: Int }\noperator mut fun Secret.drop() {}\npublic struct Outer { val s: Secret }\n",
        )],
    );
    let output = workspace.run(&["abi", "lib/a.prism"]);
    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("  private struct lib/a::Secret { val k: Int } with a drop hook\n"),
        "{}",
        stdout
    );
    assert!(
        stdout.contains("  public struct Outer { val s: Secret }\n"),
        "{}",
        stdout
    );
}

/// compilation-and-abi: "Editing a hook's body recompiles nothing downstream".
#[test]
fn editing_a_hook_s_body_recompiles_nothing_downstream() {
    let library = "package lib\nimport /prism/core\npublic struct Session(val id: Int)\n\
                   operator mut fun Session.drop() { println(\"closed\") }\n";
    let workspace = Workspace::new(
        "hook_body",
        &[
            ("lib/net.prism", library),
            (
                "app/main.prism",
                "package app\nimport /lib/net\nfun main() { val s = Session(1) }\n",
            ),
        ],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "closed\n");
    let before = abi_hash(&workspace, "lib/net.prism");
    workspace.write("lib/net.prism", &library.replace("closed", "bye"));
    assert_eq!(abi_hash(&workspace, "lib/net.prism"), before);
    let (stdout, explanation) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "bye\n");
    assert_eq!(
        explanation,
        lines(&["checked lib/net.prism", "reused app/main.prism"])
    );
}

/// compilation-and-abi: "Hook instances of a generic type".
#[test]
fn hook_instances_of_a_generic_type() {
    let workspace = Workspace::new(
        "hook_instances",
        &[
            (
                "lib/own.prism",
                "package lib\nimport /prism/core\npublic struct Owned<T>(val v: T)\n\
                 operator mut fun <T> Owned<T>.drop() { println(\"drop owned\") }\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/collections\nimport /lib/own\nfun <T> hold(x: T) {}\n\
                 fun main() { hold(Owned(1)); val xs = listOf(Owned(\"a\")) }\n",
            ),
        ],
    );
    let explanation = workspace.explain("app/main.prism");
    for line in [
        "instantiate lib/own::Owned.drop<Int>",
        "instantiate lib/own::Owned.drop<String>",
    ] {
        assert!(
            explanation.contains(&line.to_string()),
            "{} in {:?}",
            line,
            explanation
        );
    }
    let output = workspace.run(&["run", "--check-allocations", "app/main.prism"]);
    assert_success(&output);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "drop owned\ndrop owned\n"
    );
}

/// compilation-and-abi: "A hook instance requested inside a generic".
#[test]
fn a_hook_instance_requested_inside_a_generic() {
    let workspace = Workspace::new(
        "hook_instance_in_generic",
        &[(
            "app/main.prism",
            "package app\nimport /prism/core\nstruct Owned<T>(val v: T)\n\
             operator mut fun <T> Owned<T>.drop() { println(\"drop owned\") }\n\
             fun <T> wrap(x: T) { val o = Owned(x) }\nfun main() { wrap(true) }\n",
        )],
    );
    let explanation = workspace.explain("app/main.prism");
    for line in [
        "instantiate app/main::wrap<Boolean>",
        "instantiate app/main::Owned.drop<Boolean>",
    ] {
        assert!(
            explanation.contains(&line.to_string()),
            "{} in {:?}",
            line,
            explanation
        );
    }
}

/// standard-library: "listOf is written in Prism": each element type a program builds lists of
/// instantiates `listOf` once, and a later run reuses the cached instances (D10 of `vararg`).
#[test]
fn list_of_instances_are_cached() {
    let workspace = Workspace::new(
        "list-of",
        &[(
            "main.prism",
            "import /prism/collections\nimport /prism/core\nfun main() { println(listOf(1, 2).size); println(listOf(\"a\").size); println(listOf(3).size) }\n",
        )],
    );
    let instances = |output: &Output| -> Vec<String> {
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .map(str::trim)
            .filter(|line| line.contains("kotlin/collections/Collections::listOf"))
            .map(str::to_string)
            .collect()
    };
    let first = workspace.run(&["run", "--explain-cache", "main.prism"]);
    assert_success(&first);
    assert_eq!(
        instances(&first),
        lines(&[
            "instantiate kotlin/collections/Collections::listOf<Int>",
            "instantiate kotlin/collections/Collections::listOf<String>"
        ])
    );
    let second = workspace.run(&["run", "--explain-cache", "main.prism"]);
    assert_success(&second);
    assert_eq!(
        instances(&second),
        lines(&[
            "reused instance kotlin/collections/Collections::listOf<Int>",
            "reused instance kotlin/collections/Collections::listOf<String>"
        ])
    );
}

// --- Field visibility (field-visibility)

const ID_LIB: &str =
    "package lib\npublic struct Id : Copy { val n: Int }\npublic fun id(n: Int): Id = Id(n)\n";
const ID_IMPORTER: &str = "package app\nimport /lib/id\nfun f(x: Id): Int = x.n\n";

/// compilation-and-abi: "Hiding a field re-checks importers".
#[test]
fn hiding_a_field_re_checks_importers() {
    let workspace = Workspace::new(
        "hiding_a_field",
        &[("lib/id.prism", ID_LIB), ("app/main.prism", ID_IMPORTER)],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/id.prism", "checked app/main.prism"])
    );
    let before = abi_hash(&workspace, "lib/id.prism");
    workspace.write(
        "lib/id.prism",
        &ID_LIB.replace("{ val n: Int }", "{ private val n: Int }"),
    );
    assert_ne!(abi_hash(&workspace, "lib/id.prism"), before);
    let output = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("error[E4007]") && stderr.contains("the field 'n' of 'Id' is private"),
        "{}",
        stderr
    );
    assert!(stderr.contains("app/main.prism"), "{}", stderr);
}

/// compilation-and-abi: "The ABI shows field modifiers".
#[test]
fn the_abi_shows_field_modifiers() {
    let workspace = Workspace::new(
        "abi_field_modifiers",
        &[(
            "bank/account.prism",
            "package bank\npublic struct Account { private var balance: Int, package val bank: String, public val owner: String }\n",
        )],
    );
    let output = workspace.run(&["abi", "bank/account.prism"]);
    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "  public struct Account { private var balance: Int, package val bank: String, val owner: String }\n"
        ),
        "{}",
        stdout
    );
}

// --- Packages: dependencies by mentioned name (`packages-and-imports`)

/// The workspace of "A declaration added to a package re-checks the files that mention its
/// name" (`compilation-and-abi`): two files of `app` star-import `lib`, and one mentions
/// `shout`.
fn package_workspace(name: &str) -> Workspace {
    Workspace::new(
        name,
        &[
            (
                "lib/text.prism",
                "package lib\npublic fun shout(): Int = 1\n",
            ),
            (
                "app/a.prism",
                "package app\nimport lib.*\npackage fun f(): Int = shout()\n",
            ),
            (
                "app/b.prism",
                "package app\nimport lib.*\npackage fun g(): Int = 2\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nfun main() { println(f() + g()) }\n",
            ),
        ],
    )
}

fn sorted(mut lines: Vec<String>) -> Vec<String> {
    lines.sort();
    lines
}

/// compilation-and-abi: "A declaration added to a package re-checks the files that mention its
/// name": a file added to the package that declares `shout` re-checks the one file that
/// mentions the name, where it now resolves in the package, and nothing else.
#[test]
fn a_declaration_added_to_a_package_re_checks_the_files_that_mention_its_name() {
    let workspace = package_workspace("added-declaration");
    assert_eq!(
        sorted(workspace.explain("app/main.prism")),
        lines(&[
            "checked app/a.prism",
            "checked app/b.prism",
            "checked app/main.prism",
            "checked lib/text.prism",
        ])
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "3\n");
    workspace.write("app/c.prism", "package app\npackage fun shout(): Int = 3\n");
    assert_eq!(
        sorted(workspace.explain("app/main.prism")),
        lines(&[
            "checked app/a.prism",
            "checked app/c.prism",
            "reused app/b.prism",
            "reused app/main.prism",
            "reused lib/text.prism",
        ])
    );
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(
        stdout, "5\n",
        "the package's 'shout' wins over the star import's"
    );
    // The run compiles the two files it checked again and nothing else.
    assert!(
        explained.contains(&"reused app/b.prism".to_string())
            && explained.contains(&"reused app/main.prism".to_string()),
        "{:?}",
        explained
    );
}

/// compilation-and-abi: "A new file that declares nothing mentioned re-checks nothing": the
/// file is outlined for its package's index, is not listed, and changes no key.
#[test]
fn a_new_file_that_declares_nothing_mentioned_re_checks_nothing() {
    let workspace = package_workspace("unmentioned-file");
    workspace.explain("app/main.prism");
    workspace.write(
        "app/d.prism",
        "package app\npackage fun unused(): Int = 0\n",
    );
    assert_eq!(
        sorted(workspace.explain("app/main.prism")),
        lines(&[
            "reused app/a.prism",
            "reused app/b.prism",
            "reused app/main.prism",
            "reused lib/text.prism",
        ])
    );
}

/// compilation-and-abi: "Modifying non-generic function body", for a file reached through a
/// name: editing the body of a declaration of another file of the package re-checks that file
/// alone.
#[test]
fn a_body_edit_in_a_package_re_checks_its_file_alone() {
    let workspace = package_workspace("package-body");
    workspace.explain("app/main.prism");
    workspace.write(
        "app/a.prism",
        "package app\nimport lib.*\npackage fun f(): Int {\n    val n = shout()\n    return n\n}\n",
    );
    workspace.write(
        "lib/text.prism",
        "package lib\npublic fun shout(): Int = 1 + 0\n",
    );
    assert_eq!(
        sorted(workspace.explain("app/main.prism")),
        lines(&[
            "checked app/a.prism",
            "checked lib/text.prism",
            "reused app/b.prism",
            "reused app/main.prism",
        ])
    );
    // A signature change re-checks the files that mention a name of the file, and no other.
    workspace.write(
        "app/a.prism",
        "package app\nimport lib.*\npackage fun f(extra: Int = 0): Int = shout() + extra\n",
    );
    assert_eq!(
        sorted(workspace.explain("app/main.prism")),
        lines(&[
            "checked app/a.prism",
            "checked app/main.prism",
            "reused app/b.prism",
            "reused lib/text.prism",
        ])
    );
}

/// build-cache: "A name that starts to resolve changes the key": a local shadows the new
/// declaration, so the program means the same, but the file mentions the name and is checked
/// again against what it now resolves to.
#[test]
fn a_name_that_starts_to_resolve_changes_the_key() {
    let workspace = Workspace::new(
        "starts-to-resolve",
        &[(
            "app/main.prism",
            "package app\nimport /prism/core\nfun main() { val helper = 1; println(helper) }\n",
        )],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked app/main.prism"])
    );
    workspace.write(
        "app/util.prism",
        "package app\npackage fun helper(): Int = 2\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked app/util.prism", "checked app/main.prism"])
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "1\n");
    // Removing the declaration changes the key back: the first entry is reused.
    fs::remove_file(workspace.root.join("app/util.prism")).unwrap();
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["reused app/main.prism"])
    );
}

/// build-cache: "An edit to an outlined file changes no key", and package-resolution: "An
/// outlined file's bodies are not read": a file of the package none of whose names the program
/// mentions is never listed, whatever its bodies hold.
#[test]
fn an_edit_to_an_outlined_file_changes_no_key() {
    let workspace = Workspace::new(
        "outlined-edit",
        &[
            ("app/main.prism", "package app\nfun main(): Int = 1\n"),
            (
                "app/draft.prism",
                "package app\npackage fun draft(): Int = \"not an int\"\n",
            ),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked app/main.prism"])
    );
    workspace.write(
        "app/draft.prism",
        "package app\npackage fun draft(): Int = \"still not an int\" + 1\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["reused app/main.prism"])
    );
    // A change of its declarations that the program does not mention changes none either.
    workspace.write(
        "app/draft.prism",
        "package app\npackage fun draft(): Int = 0\npackage fun more(): Int = 1\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["reused app/main.prism"])
    );
}

/// package-resolution: "A file is reached through a name": the file that declares a mentioned
/// name is listed, and the package's other file is not.
#[test]
fn a_file_is_reached_through_a_name() {
    let workspace = Workspace::new(
        "reached",
        &[
            (
                "app/main.prism",
                "package app\nfun main(): Int = button()\n",
            ),
            (
                "app/widgets.prism",
                "package app\npackage fun button(): Int = 1\n",
            ),
            (
                "app/extra.prism",
                "package app\npackage fun unused(): Int = 2\n",
            ),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked app/widgets.prism", "checked app/main.prism"])
    );
}

/// compilation-and-abi: "Hiding a reached type re-checks its users": a file that reads a field
/// of a type it reaches through another file's function depends on that type's visibility,
/// which the ABI hash of the file giving the value covers.
#[test]
fn hiding_a_reached_type_re_checks_its_users() {
    let models = "package shop\npublic struct Order { val price: Int }\n";
    let workspace = Workspace::new(
        "hidden-type",
        &[
            ("shop/models.prism", models),
            (
                "shop/api.prism",
                "package shop\npublic fun first(): Order = Order(1)\n",
            ),
            (
                "app/main.prism",
                "package app\nimport shop.first\nfun f(): Int = first().price\n",
            ),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked shop/models.prism",
            "checked shop/api.prism",
            "checked app/main.prism"
        ])
    );
    let hash = |file: &str| {
        let output = workspace.run(&["abi", file]);
        assert_success(&output);
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .find(|line| line.starts_with("ABI Hash: "))
            .expect("the hash line")
            .to_string()
    };
    let before = hash("shop/api.prism");
    // Hiding a field re-checks the users too, and changes no other file's source.
    workspace.write(
        "shop/models.prism",
        "package shop\npublic struct Order { private val price: Int }\n",
    );
    assert_ne!(before, hash("shop/api.prism"));
    workspace.write(
        "shop/models.prism",
        &models.replace("public struct", "package struct"),
    );
    assert_ne!(before, hash("shop/api.prism"));
    let output = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[E4006]"), "{}", stderr);
    assert!(stderr.contains("app/main.prism"), "{}", stderr);
    assert!(stderr.contains("price"), "{}", stderr);
    // Made public again, the first entries are reused: the keys are those of the first check.
    workspace.write("shop/models.prism", models);
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "reused shop/models.prism",
            "reused shop/api.prism",
            "reused app/main.prism"
        ])
    );
}

/// build-cache: "An unchanged program reads one entry per file": a file's unit entry holds its
/// summary with its code, so the second start of a program reads one entry for each file, one
/// for each instance and the library's index entry, and no check entry.
#[test]
fn an_unchanged_program_reads_one_entry_per_file() {
    let workspace = Workspace::new(
        "unit_summaries",
        &[
            (
                "app/main.prism",
                "package app\n\nimport lib.*\n\nfun main() { println(listOf(label()).size) }\n",
            ),
            (
                "lib/text.prism",
                "package lib\n\npublic fun label(): Int = 1\n",
            ),
            // Outlined only, and large enough for its package to have an index entry.
            (
                "lib/unused.prism",
                &format!(
                    "package lib\n\npublic fun unused(): Int = 2\n// {}\n",
                    "x".repeat(8 * 1024)
                ),
            ),
        ],
    );
    let entry = workspace.root.join("app/main.prism");
    let start = || {
        let options = prism_cli::RunOptions {
            cache: Some(prism_cli::cache::BuildCache::open(
                workspace.cache.join("in-process"),
                prism_abi::ContentHash::of(b"a compiler"),
            )),
            ..prism_cli::RunOptions::default()
        };
        let program = prism_cli::compile_program_with(&entry, &options)
            .unwrap_or_else(|error| panic!("{}", error.render()));
        let cache = options.cache.as_ref().expect("the cache");
        (program, cache.reads(), cache.writes())
    };
    let (first, _, written) = start();
    assert!(first.compiled_functions > 0 && written > 0);
    let (second, reads, written) = start();
    assert_eq!(second.compiled_functions, 0);
    assert_eq!(written, 0, "a warm start writes nothing");
    assert!(second.files.len() >= 4 && !second.instances.is_empty());
    // One entry per file and per instance, the index of the package `lib`, whose second file
    // is only outlined, and the library's index.
    assert_eq!(
        reads as usize,
        second.files.len() + second.instances.len() + 2,
        "{:?} {:?}",
        second.files,
        second.instances
    );
}

/// compilation-and-abi: "Edits to the files of a package re-check the files whose names
/// moved": a sequence of edits to the files of a package, each followed by a check that says
/// what it re-checked and a run that says which declaration the program reached. A stale key
/// would show as a file reused that should have been checked, and as the output of old code.
#[test]
fn edits_to_the_files_of_a_package_re_check_the_files_whose_names_moved() {
    let workspace = Workspace::new(
        "package_edits",
        &[
            (
                "shop/models.prism",
                "package shop\n\npublic struct Order { val price: Int }\n\
                 public fun first(): Order = Order(5)\n\
                 public fun Order.describe(): String = \"order\"\n",
            ),
            ("app/a.prism", "package app\n\npackage fun label(): Int = 1\n"),
            ("app/b.prism", "package app\n\npackage fun other(): Int = 0\n"),
            (
                "app/user.prism",
                "package app\n\nimport shop.*\n\npackage fun show(): String = first().describe()\n",
            ),
            (
                "app/main.prism",
                "package app\n\nfun main() {\n    println(label())\n    println(show().length)\n}\n",
            ),
        ],
    );
    // What the next check re-checks, sorted, and what the program then prints.
    let step = |what: &str| {
        let mut checked: Vec<String> = workspace
            .explain("app/main.prism")
            .into_iter()
            .filter_map(|line| line.strip_prefix("checked ").map(str::to_string))
            .collect();
        checked.sort();
        let output = workspace.run(&["run", "app/main.prism"]);
        assert_success(&output);
        let printed = String::from_utf8_lossy(&output.stdout).to_string();
        (checked, printed, what.to_string())
    };
    let expect =
        |(checked, printed, what): (Vec<String>, String, String), files: &[&str], output: &str| {
            assert_eq!(checked, lines(files), "{}", what);
            assert_eq!(printed, output, "{}", what);
        };
    expect(
        step("the first check"),
        &[
            "app/a.prism",
            "app/main.prism",
            "app/user.prism",
            "shop/models.prism",
        ],
        "1\n5\n",
    );

    // A declaration moves between two files of the package.
    workspace.write(
        "app/a.prism",
        "package app\n\npackage fun unused(): Int = 1\n",
    );
    workspace.write(
        "app/b.prism",
        "package app\n\npackage fun other(): Int = 0\npackage fun label(): Int = 11\n",
    );
    expect(
        step("label moved from a to b"),
        &["app/b.prism", "app/main.prism"],
        "11\n5\n",
    );

    // A file the program only outlines gains, renames and loses a declaration nothing mentions.
    for (what, extra) in [
        ("added", "package fun extra(): Int = 2\n"),
        ("renamed", "package fun renamed(): Int = 2\n"),
        ("removed", ""),
    ] {
        workspace.write(
            "app/a.prism",
            &format!("package app\n\npackage fun unused(): Int = 1\n{}", extra),
        );
        expect(step(what), &[], "11\n5\n");
    }

    // It declares an extension that another file calls on a value whose type it never names:
    // the package's comes before the star import's.
    workspace.write(
        "app/a.prism",
        "package app\n\nimport shop.Order\n\npackage fun unused(): Int = 1\n\
         package fun Order.describe(): String = \"mine\"\n",
    );
    expect(
        step("an extension in the package"),
        &["app/a.prism", "app/user.prism"],
        "11\n4\n",
    );
    // Private, it is the file's alone: the verdicts of before are found again.
    workspace.write(
        "app/a.prism",
        "package app\n\nimport shop.Order\n\npackage fun unused(): Int = 1\n\
         fun Order.describe(): String = \"mine\"\n",
    );
    expect(step("the extension made private"), &[], "11\n5\n");

    // A file is created declaring a name the default imports gave, then deleted.
    workspace.write(
        "app/c.prism",
        "package app\n\npackage fun println(n: Int) {\n    print(n + 100)\n    print(\"\\n\")\n}\n",
    );
    expect(
        step("println declared in the package"),
        &["app/c.prism", "app/main.prism"],
        "111\n105\n",
    );
    fs::remove_file(workspace.root.join("app/c.prism")).unwrap();
    expect(step("the file deleted"), &[], "11\n5\n");
}

// --- Package indexes (packages-and-imports, D5)

/// A workspace whose entry file's package has 50 other files, none of whose names it mentions.
fn wide_package(name: &str) -> Workspace {
    let mut files: Vec<(String, String)> = (0..50)
        .map(|i| {
            (
                format!("app/other{:02}.prism", i),
                format!("package app\npackage fun other{}(): Int = {}\n", i, i),
            )
        })
        .collect();
    files.push((
        "app/main.prism".to_string(),
        "package app\nfun main() {}\n".to_string(),
    ));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, source)| (path.as_str(), source.as_str()))
        .collect();
    Workspace::new(name, &files)
}

/// Builds the dependency graph of `app/main.prism` of `workspace` as a new process does, with
/// `cache` for its outlines: the number of files it outlined from their tokens, and the number
/// of packages whose outlines it took from an index entry.
fn outlined(workspace: &Workspace, cache: &prism_cli::cache::BuildCache) -> (usize, usize) {
    let entry = workspace.root.join("app/main.prism");
    let mut store = prism_resolver::SourceStore::new();
    prism_resolver::DependencyGraph::from_entries_cached(
        &[&entry],
        &mut store,
        prism_library::Library::bundled(),
        Some(cache),
    )
    .unwrap_or_else(|error| panic!("{:?}", error));
    (store.outlines(), store.index_reads())
}

/// build-cache: "A warm package index" and "An edited file misses its package's index entry":
/// the outlines of a package's files are kept in one entry, found by the files' names and
/// contents, so the second build lexes no file for its outline, and an edit of one file makes
/// the next build outline the package again and write a new entry. `--explain-cache` lists
/// neither the outlined files nor the entry. "The library's index is recorded once per
/// compiler": the first build with a cache also records the outlines of the bundled library's
/// files, in one entry that no later build writes again.
#[test]
fn a_warm_package_index() {
    let workspace = wide_package("warm_index");
    // Builds in this process, with a cache of their own.
    let cache = prism_cli::cache::BuildCache::open(
        workspace.cache.join("in-process"),
        prism_abi::ContentHash::of(b"a compiler"),
    );
    assert_eq!(outlined(&workspace, &cache), (50, 0));
    assert_eq!(
        cache.writes(),
        2,
        "one index entry for the package, one for the bundled library"
    );
    assert_eq!(outlined(&workspace, &cache), (0, 1));
    assert_eq!(cache.writes(), 2, "a warm build writes nothing");

    // The same through the command line.
    let first = workspace.run(&["check", "app/main.prism"]);
    assert_success(&first);
    // The library's own entry was written when the workspace warmed its cache up.
    assert_eq!(workspace.entries_of_kind("index").len(), 1);
    let entries = workspace.entries();
    let second = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    assert_success(&second);
    assert_eq!(report(&second), report(&first));
    assert_eq!(explanation(&second), lines(&["reused app/main.prism"]));
    assert_eq!(
        workspace.entries(),
        entries,
        "the warm check writes no entry"
    );

    // An edit of a body of one of the fifty.
    workspace.write(
        "app/other07.prism",
        "package app\npackage fun other7(): Int = 7 + 0\n",
    );
    assert_eq!(outlined(&workspace, &cache), (50, 0));
    assert_eq!(cache.writes(), 3, "a new index entry for the package");
    assert_eq!(outlined(&workspace, &cache), (0, 1));
    let third = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    assert_success(&third);
    assert_eq!(report(&third), report(&first));
    // No file's key changed: the edited file is outlined, never checked.
    assert_eq!(explanation(&third), lines(&["reused app/main.prism"]));
    assert_eq!(workspace.entries_of_kind("index").len(), 2);
}

/// The files of the class scenarios of `compilation-and-abi`: a library exporting a class, and
/// an importer that reads one of its properties and writes another.
const TODO: &str = "package lib\npublic class Todo(val id: Int) {\n    var done: Boolean = false\n    fun label(): Int = id * 2\n}\n";
const TODO_MAIN: &str = "package app\nimport /lib/todo\nimport /prism/core\nfun main() {\n    val t = Todo(7)\n    t.done = true\n    println(t.id)\n    println(t.done)\n    println(t.label())\n}\n";

/// A run of `app/main.prism` after `lib/todo.prism` became `source`: its output, and whether
/// the importer was reused.
#[track_caller]
fn rerun_with_todo(workspace: &Workspace, source: &str) -> (String, bool) {
    workspace.write("lib/todo.prism", source);
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert!(
        explained.contains(&"checked lib/todo.prism".to_string()),
        "{:?}",
        explained
    );
    let reused = explained.contains(&"reused app/main.prism".to_string());
    (stdout, reused)
}

/// compilation-and-abi: "A private property added to an imported class". The importer is
/// neither checked nor generated again, and reads the properties where the new layout puts
/// them: its offset cells are filled when the program is linked (D18 of `classes`).
#[test]
fn a_private_property_added_to_an_imported_class() {
    let workspace = Workspace::new(
        "class_private",
        &[("lib/todo.prism", TODO), ("app/main.prism", TODO_MAIN)],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "7\ntrue\n14\n");
    let padded = TODO.replace(
        "    var done: Boolean = false\n",
        "    private val pad: String = \"x\"\n    private var more: Int = 3\n    var done: Boolean = false\n",
    );
    let (stdout, reused) = rerun_with_todo(&workspace, &padded);
    assert_eq!(stdout, "7\ntrue\n14\n");
    assert!(
        reused,
        "the importer of a class with a new private property"
    );
}

/// compilation-and-abi: "Edits that keep the hash". A member's body, an initializer, a
/// private member function and the order of the members are not in the class's ABI entry.
#[test]
fn edits_of_a_class_that_keep_the_hash() {
    let workspace = Workspace::new(
        "class_keep",
        &[("lib/todo.prism", TODO), ("app/main.prism", TODO_MAIN)],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "7\ntrue\n14\n");
    // A member's body.
    let (stdout, reused) = rerun_with_todo(&workspace, &TODO.replace("id * 2", "id * 3"));
    assert_eq!(stdout, "7\ntrue\n21\n");
    assert!(reused, "a member's body");
    // An initializer, a private member function and an `init` block.
    let edited = TODO.replace(
        "    fun label(): Int = id * 2\n",
        "    fun label(): Int = helper()\n    private fun helper(): Int = id\n    init {\n        done = false\n    }\n",
    );
    let (stdout, reused) = rerun_with_todo(&workspace, &edited);
    assert_eq!(stdout, "7\ntrue\n7\n");
    assert!(reused, "a private member function and an init block");
    // The order of the members.
    let reordered = "package lib\npublic class Todo(val id: Int) {\n    fun label(): Int = id * 2\n    var done: Boolean = false\n}\n";
    let (stdout, reused) = rerun_with_todo(&workspace, reordered);
    assert_eq!(stdout, "7\ntrue\n14\n");
    assert!(reused, "the order of the members");
}

/// compilation-and-abi: "Edits that change the hash". A member's signature, a property's
/// type, mutability or visibility and a constructor parameter are in the class's ABI entry.
#[test]
fn edits_of_a_class_that_change_the_hash() {
    for (what, old, new) in [
        (
            "a member with a new parameter",
            "fun label(): Int = id * 2",
            "fun label(by: Int = 2): Int = id * by",
        ),
        (
            "a new member",
            "fun label(): Int = id * 2",
            "fun label(): Int = id * 2\n    fun other(): Int = 1",
        ),
        (
            "a property made val",
            "var done: Boolean = false",
            "var done: Boolean = false\n    val extra: Int = 1",
        ),
        (
            "a new default",
            "Todo(val id: Int)",
            "Todo(val id: Int, val rank: Int = 0)",
        ),
    ] {
        let workspace = Workspace::new(
            "class_change",
            &[("lib/todo.prism", TODO), ("app/main.prism", TODO_MAIN)],
        );
        let (stdout, _) = workspace.run_explain("app/main.prism");
        assert_eq!(stdout, "7\ntrue\n14\n");
        let (stdout, reused) = rerun_with_todo(&workspace, &TODO.replace(old, new));
        assert_eq!(stdout, "7\ntrue\n14\n", "{}", what);
        assert!(!reused, "{}: the importer is checked again", what);
    }
}
