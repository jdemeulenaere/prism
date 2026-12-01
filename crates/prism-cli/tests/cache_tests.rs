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
/// The cache starts with the entries of the bundled library, which a check and a run of a
/// one-line program in another directory write: the library's entries are shared by every
/// workspace (the `build-cache` spec, "Library entries are shared between workspaces"), so
/// [`Workspace::entries`] leaves them out and the explanations leave out the library's lines.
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
        fs::write(warm_up.join("main.prism"), "fun main() {}\n").unwrap();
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

    /// Every file under the cache's entry directories, but the library's: the entries the
    /// warm-up wrote, and the program's library entries, which hold library files' entries.
    fn entries(&self) -> BTreeSet<PathBuf> {
        self.all_entries()
            .difference(&self.library_entries)
            .filter(|path| {
                let bytes = fs::read(path).unwrap_or_default();
                let header = String::from_utf8_lossy(&bytes[..bytes.len().min(64)]).into_owned();
                !header.contains("\nkind library\n")
            })
            .cloned()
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

/// Whether an explanation line is about a library module or an instance of a library generic.
fn is_library_line(line: &str) -> bool {
    line.split_once(' ')
        .is_some_and(|(_, rest)| rest.trim_start_matches("instance ").starts_with("prism/"))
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

/// The files of "The ABI of a data class" and "A body edit rechecks no importer"
/// (`compilation-and-abi`, D6 of `data-enum-sealed`): a library exporting a data class, and an
/// importer calling its `copy` with a named argument.
const POST: &str = "package lib\npublic data class Post(val id: Int, private val body: String) {\n    override fun toString(): String = \"post\"\n    fun size(): Int = 1\n}\n";
const POST_MAIN: &str = "package app\nimport /lib/post\nimport /prism/core\nfun main() {\n    val post = Post(1, \"b\")\n    println(post.copy(id = 2).component1())\n    println(post == post.copy())\n}\n";

/// compilation-and-abi: "The ABI of a data class".
#[test]
fn the_abi_of_a_data_class() {
    let workspace = Workspace::new(
        "data-abi",
        &[("lib/post.prism", POST), ("app/main.prism", POST_MAIN)],
    );
    let (_, symbols) = abi_of(&workspace, "lib/post.prism");
    let output = workspace.run(&["abi", "lib/post.prism"]);
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    for expected in [
        "public data class Post",
        "fun copy(id: Int = ..., body: String = ...): Post (generated)",
        "operator fun component1(): Int (generated)",
        "override fun equals(other: Any?): Boolean (generated)",
        "override fun hashCode(): Int (generated)",
        "override fun toString(): String",
    ] {
        assert!(text.contains(expected), "{}: {}", expected, text);
    }
    // The private property's component is private, and private members are not in the entry.
    assert!(!text.contains("component2"), "{}", text);
    assert!(
        !text.contains("override fun toString(): String (generated)"),
        "{}",
        text
    );
    assert!(symbols
        .iter()
        .any(|line| line.starts_with("public data class Post")));
}

/// compilation-and-abi: "A body edit rechecks no importer".
#[test]
fn a_body_edit_rechecks_no_importer() {
    let workspace = Workspace::new(
        "data-body-edit",
        &[("lib/post.prism", POST), ("app/main.prism", POST_MAIN)],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "2\ntrue\n");
    workspace.write("lib/post.prism", &POST.replace("= 1\n", "= 2\n"));
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "2\ntrue\n");
    assert!(
        explained.contains(&"checked lib/post.prism".to_string())
            && explained.contains(&"reused app/main.prism".to_string()),
        "{:?}",
        explained
    );
    workspace.write(
        "lib/post.prism",
        &POST.replace(
            "private val body: String)",
            "private val body: String, val pinned: Boolean = false)",
        ),
    );
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "2\ntrue\n");
    assert!(
        explained.contains(&"checked lib/post.prism".to_string())
            && explained.contains(&"checked app/main.prism".to_string()),
        "{:?}",
        explained
    );
}

/// The files of the enum half of "Enum, Object and Sealed Entries" (`compilation-and-abi`, D9
/// of `data-enum-sealed`): a library exporting an enum class whose entries pass arguments, and
/// an importer reading an entry's property and matching every entry.
const SIZE: &str = "package lib
import /prism/core
public enum class Size(val px: Int) {
    Small(10),
    Big(20);

    fun twice(): Int = px * 2
}
";
const SIZE_MAIN: &str = "package app
import /lib/size
import /prism/core
fun main() {
    println(Size.Big.px)
    println(when (Size.Small) {
        Size.Small -> \"s\"
        Size.Big -> \"b\"
    })
}
";

/// compilation-and-abi: "Enum, Object and Sealed Entries", the enum half: an edit of an
/// entry's arguments changes no importer's key, and an added entry does, so a `when` that no
/// longer names every entry is reported.
#[test]
fn an_enum_class_entry() {
    let workspace = Workspace::new(
        "enum-entries",
        &[("lib/size.prism", SIZE), ("app/main.prism", SIZE_MAIN)],
    );
    let output = workspace.run(&["abi", "lib/size.prism"]);
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        text.contains("public enum class Size { Small, Big }"),
        "{}",
        text
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "20\ns\n");
    workspace.write("lib/size.prism", &SIZE.replace("Big(20)", "Big(30)"));
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "30\ns\n");
    assert!(
        explained.contains(&"checked lib/size.prism".to_string())
            && explained.contains(&"reused app/main.prism".to_string()),
        "{:?}",
        explained
    );
    workspace.write(
        "lib/size.prism",
        &SIZE.replace("Big(20);", "Big(20),\n    Huge(40);"),
    );
    let output = workspace.run(&["check", "app/main.prism"]);
    let errors = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        errors.contains("E4009") && errors.contains("Size.Huge"),
        "{}",
        errors
    );
}

/// The files of the sealed half of "Enum, Object and Sealed Entries" (`compilation-and-abi`,
/// D11 of `data-enum-sealed`): a library exporting a sealed interface and an object, and an
/// importer matching every subtype without `else`.
const STATE: &str = "package model
public sealed interface State {
    public data object Idle : State
    public data class Busy(val percent: Int) : State
}
public object Registry {
    public var count: Int = 0
}
fun helper(): Int = 1
";
const STATE_MAIN: &str = "package app
import /model/state
import /prism/core
fun describe(s: State): String = when (s) {
    State.Idle -> \"idle\"
    is State.Busy -> \"busy\"
}
fun main() {
    Registry.count += 1
    println(describe(State.Busy(Registry.count)))
}
";

/// compilation-and-abi: "Adding a subtype rechecks the files that match the type": the sealed
/// type's entry lists its subtypes, so a body edit rechecks no importer, and a private subtype
/// added changes the entry, rechecks the importer and asks it for `else`.
#[test]
fn adding_a_subtype_rechecks_the_files_that_match_the_type() {
    let workspace = Workspace::new(
        "sealed-subtypes",
        &[("model/state.prism", STATE), ("app/main.prism", STATE_MAIN)],
    );
    let output = workspace.run(&["abi", "model/state.prism"]);
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        text.contains("public sealed interface State")
            && text.contains("subtype State.Busy")
            && text.contains("public object Registry"),
        "{}",
        text
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "busy\n");
    workspace.write("model/state.prism", &STATE.replace("= 1\n", "= 2\n"));
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "busy\n");
    assert!(
        explained.contains(&"checked model/state.prism".to_string())
            && explained.contains(&"reused app/main.prism".to_string()),
        "{:?}",
        explained
    );
    workspace.write(
        "model/state.prism",
        &format!("{}private class Hidden : State\n", STATE),
    );
    let output = workspace.run(&["check", "app/main.prism"]);
    let errors = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(errors.contains("E4009"), "{}", errors);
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
/// are generics of `/prism/core`, which files call without importing it, directly or through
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
                "package app\nimport /lib/check\nimport /prism/collections/list_of\nimport /prism/core\nfun main() {\n    val xs = listOf(\"a\")\n    println(xs.isNotEmpty() && !empty(xs) && count(xs) == 1)\n}\n",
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
        // `isEmpty`, `isNotEmpty` and `indices` are members of the collection interfaces since
        // the flag day of `kotlin-collections`, compiled once: only the program's own generic
        // has an instance.
        let line = format!("{} lib/check::count<String>", verb);
        assert!(explained.contains(&line), "{}: {:?}", line, explained);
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

/// compilation-and-abi: marking a function `inline` or its parameter `noinline` changes the ABI hash.
#[test]
fn marking_a_function_inline_changes_the_hashes() {
    let workspace = Workspace::new(
        "inline_abi",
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
        "package lib\npublic inline fun store(f: () -> Unit): Int = 1\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/store.prism", "checked app/main.prism"])
    );
    workspace.write(
        "lib/store.prism",
        "package lib\npublic inline fun store(noinline f: () -> Unit): Int = 1\n",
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
                "package app\nimport /prism/collections/list_of\nimport /lib/math\nfun f(): Int = sum(listOf(1))\n",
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

/// build-cache: "Corrupt entry is a miss".
#[test]
fn corrupt_entry_is_a_miss() {
    let workspace = text_workspace("corrupt");
    workspace.explain("app/main.prism");
    let entries = workspace.entries();
    assert_eq!(entries.len(), 2);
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
            ("lib/text.prism", TEXT),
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
    // The library modules come first, served by the precompiled library: no cache entry was
    // read or written for them.
    let output = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
    let all = all_explanation_lines(&output);
    // The member files of the built-in types' members, and `/prism/core` for the program's
    // `println`: the library files the program reaches and no other. The program names no
    // collection, so it reads none of the interfaces' files (D-021, `kotlin-collections`).
    assert_eq!(
        all[..5],
        lines(&[
            "precompiled prism/core/bits.prism",
            "precompiled prism/core/conversions.prism",
            "precompiled prism/core/primitives.prism",
            "precompiled prism/core.prism",
            "reused lib/box.prism"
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

/// standard-library: "Unreached modules are not parsed", and build-cache: "Explaining a warm
/// check", on a cache no workspace used before.
#[test]
fn unreached_modules_are_not_parsed() {
    let base = unique_temp_dir("unreached");
    fs::write(base.join("main.prism"), "fun main() {}\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(&base)
        .env("PRISM_CACHE", base.join("cache"))
        .args(["check", "--explain-cache", "main.prism"])
        .output()
        .unwrap();
    assert_eq!(
        all_explanation_lines(&output),
        lines(&[
            "precompiled prism/core/bits.prism",
            "precompiled prism/core/conversions.prism",
            "precompiled prism/core/primitives.prism",
            "checked main.prism"
        ])
    );
    fs::remove_dir_all(&base).ok();
}

/// standard-library: "An imported module is parsed" (`explicit-library`): an imported library
/// module is parsed beside the member modules, and no other.
#[test]
fn an_imported_module_is_parsed() {
    let base = unique_temp_dir("imported_module");
    fs::write(
        base.join("main.prism"),
        "import /prism/compose/runtime/remember\n\nfun main() {}\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(&base)
        .env("PRISM_CACHE", base.join("cache"))
        .args(["check", "--explain-cache", "main.prism"])
        .output()
        .unwrap();
    assert_eq!(
        all_explanation_lines(&output),
        lines(&[
            "precompiled prism/compose/runtime/remember.prism",
            "precompiled prism/core/bits.prism",
            "precompiled prism/core/conversions.prism",
            "precompiled prism/core/primitives.prism",
            "checked main.prism",
        ])
    );
    fs::remove_dir_all(&base).ok();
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
        "package lib\n\nimport /prism/collections/list_of\nimport /prism/core\n\npublic fun shout(n: Int): Int {\n    println(listOf(n).size)\n    return n\n}\n",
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
        "package lib\n\nimport /prism/core\nimport /prism/collections/list_of\n\npublic fun shout(n: Int): Int {\n    println(listOf(n).size)\n    return n\n}\n",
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

/// build-cache: "Grouping imports changes only the key" (D2 of `grouped-imports`): rewriting a
/// file's three import lines as one group checks that file again, reuses its importer and the
/// three files it imports, and keeps its diagnostics and ABI hash.
#[test]
fn grouping_imports_changes_only_the_key() {
    let base = unique_temp_dir("grouped_imports");
    fs::create_dir_all(base.join("lib")).unwrap();
    for (name, value) in [("a", 1), ("b", 2), ("c", 3)] {
        fs::write(
            base.join(format!("lib/{}.prism", name)),
            format!("package lib\n\npublic fun {}(): Int = {}\n", name, value),
        )
        .unwrap();
    }
    let user = |imports: &str| {
        format!(
            "package lib\n\n{}\n\npublic fun total(): Int = a() + b() + c()\n",
            imports
        )
    };
    fs::write(
        base.join("lib/user.prism"),
        user("import /lib/a\nimport /lib/b\nimport /lib/c"),
    )
    .unwrap();
    fs::write(
        base.join("main.prism"),
        "import /lib/user\n\nfun main() { val n = total() }\n",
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
            .find(|line| line.contains("lib/user.prism (package"))
            .unwrap_or_else(|| panic!("{:?}", output))
            .to_string()
    };
    let first = check();
    assert_success(&first);
    fs::write(base.join("lib/user.prism"), user("import /lib/{a, b, c}")).unwrap();
    let second = check();
    assert_success(&second);
    let lines_of = all_explanation_lines(&second);
    for expected in [
        "checked lib/user.prism",
        "reused main.prism",
        "reused lib/a.prism",
        "reused lib/b.prism",
        "reused lib/c.prism",
    ] {
        assert!(
            lines_of.contains(&expected.to_string()),
            "{}: {:?}",
            expected,
            lines_of
        );
    }
    assert_eq!(abi_of(&first), abi_of(&second));
    assert_eq!(String::from_utf8_lossy(&second.stderr), "");
    fs::remove_dir_all(&base).ok();
}

/// standard-library: "The composer module is not in the prelude" (`compose-runtime`): a file
/// without imports never reaches `/prism/composer`, and one importing it does.
#[test]
fn the_composer_module_is_not_in_the_prelude() {
    let base = unique_temp_dir("composer_module");
    let explain = |source: &str| {
        fs::write(base.join("main.prism"), source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_prism"))
            .current_dir(&base)
            .env("PRISM_CACHE", base.join("cache"))
            .args(["check", "--explain-cache", "main.prism"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
        all_explanation_lines(&output).join("\n")
    };
    let without = explain("fun main() {}\n");
    assert!(!without.contains("prism/composer.prism"), "{}", without);
    let with = explain("import /prism/composer\n\nfun main() { invalidate(0) }\n");
    assert!(with.contains("prism/composer.prism"), "{}", with);
    fs::remove_dir_all(&base).ok();
}

/// standard-library: "The UI modules are not in the prelude" (`ui-toolkit`,
/// `explicit-library`): a file without imports reaches no module of `prism/compose/`, and one
/// importing material3 reaches the four toolkit modules and the runtime module, which
/// `/prism/compose/ui` imports for `currentComposer` (`compose-library-in-prism` D3), and not the
/// composer protocol.
#[test]
fn the_ui_modules_are_not_in_the_prelude() {
    let base = unique_temp_dir("ui_modules");
    let explain = |source: &str| {
        fs::write(base.join("main.prism"), source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_prism"))
            .current_dir(&base)
            .env("PRISM_CACHE", base.join("cache"))
            .args(["check", "--explain-cache", "main.prism"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
        all_explanation_lines(&output)
    };
    let modules = |lines: &[String]| -> Vec<String> {
        lines
            .iter()
            .filter_map(|line| line.split_once(' ').map(|(_, path)| path.to_string()))
            .filter(|path| path.starts_with("prism/compose/"))
            .collect()
    };
    let without = explain("fun main() {}\n");
    assert!(modules(&without).is_empty(), "{:?}", without);
    // One component's file brings the files it imports, directly or not, and no other
    // component's.
    let with = explain("import /prism/compose/material3/text\n\nfun main() {}\n");
    let reached = modules(&with);
    for expected in [
        "prism/compose/material3/text.prism",
        "prism/compose/foundation/basic_text.prism",
        "prism/compose/ui/modifier.prism",
    ] {
        assert!(
            reached.iter().any(|path| path == expected),
            "{}: {:?}",
            expected,
            reached
        );
    }
    assert!(
        !with
            .iter()
            .any(|line| line.ends_with("prism/composer.prism")
                || line.ends_with("prism/compose/material3/button.prism")),
        "{:?}",
        with
    );
    fs::remove_dir_all(&base).ok();
}

/// build-cache: "Library entries are shared between workspaces": with the bundled library in
/// which `prism/core/primitives` has one more comment, which the precompiled library therefore
/// does not serve, the second workspace reuses the entry the first wrote; `remember`, which the
/// precompiled library serves, has no entry.
#[test]
fn library_entries_are_shared_between_workspaces() {
    let base = unique_temp_dir("shared_library");
    let primitives = prism_library::Library::bundled()
        .module("prism/core/primitives")
        .expect("a bundled module")
        .source
        .clone();
    let library = std::sync::Arc::new(prism_library::Library::with_modules(vec![(
        "prism/core/primitives".to_string(),
        format!("{}// One more comment.\n", primitives),
    )]));
    let options = prism_cli::CheckOptions {
        cache: Some(prism_cli::cache::BuildCache::open(
            base.join("cache"),
            prism_abi::ContentHash::of(b"a compiler"),
        )),
        explain_cache: true,
        library,
        ..prism_cli::CheckOptions::default()
    };
    let mut reports = Vec::new();
    for name in ["first", "second"] {
        let root = base.join(name);
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("main.prism"),
            "import /prism/compose/runtime/remember\n\nfun main() {}\n",
        )
        .unwrap();
        let report = prism_cli::check_path_with(&root.join("main.prism"), &options)
            .unwrap_or_else(|error| panic!("{}", error.render()));
        reports.push(report);
    }
    let outcome = |report: &prism_cli::CheckReport, module: &str| {
        report
            .library_files
            .iter()
            .find(|file| file.path == Path::new(module))
            .map(|file| file.cache)
    };
    use prism_cli::CacheOutcome::{Checked, Precompiled, Reused};
    for (report, primitives) in reports.iter().zip([Checked, Reused]) {
        assert_eq!(
            outcome(report, "prism/core/primitives.prism"),
            Some(primitives)
        );
        assert_eq!(
            outcome(report, "prism/compose/runtime/remember.prism"),
            Some(Precompiled)
        );
        assert!(report
            .library_files
            .iter()
            .filter(|file| file.path != Path::new("prism/core/primitives.prism"))
            .all(|file| file.cache == Precompiled));
    }
    // The cache holds the check entry of `primitives` alone of the library's, and no library
    // entry: a library entry of one file is never written.
    let cache = options.cache.as_ref().unwrap();
    assert_eq!(
        cache.reads(),
        2,
        "the second check's entry of primitives and of main"
    );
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
                "package app\nimport /prism/core\nimport /prism/collections/list_of\nimport /lib/text\n\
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
        stdout.contains("  struct lib/a::Secret { val k: Int } with a drop hook\n"),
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
                // A struct is no list element since the flag day of `kotlin-collections`: the
                // second instance is a box's.
                "package app\nimport /lib/own\nfun <T> hold(x: T) {}\n\
                 fun main() { hold(Owned(1)); val xs = Heap(Owned(\"a\")) }\n",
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
            "import /prism/collections/list_of\nimport /prism/core\nfun main() { println(listOf(1, 2).size); println(listOf(\"a\").size); println(listOf(3).size) }\n",
        )],
    );
    let instances = |output: &Output| -> Vec<String> {
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .map(str::trim)
            .filter(|line| line.contains("prism/collections/list_of::listOf"))
            .map(str::to_string)
            .collect()
    };
    let first = workspace.run(&["run", "--explain-cache", "main.prism"]);
    assert_success(&first);
    assert_eq!(
        instances(&first),
        lines(&[
            "instantiate prism/collections/list_of::listOf<Int>",
            "instantiate prism/collections/list_of::listOf<String>"
        ])
    );
    let second = workspace.run(&["run", "--explain-cache", "main.prism"]);
    assert_success(&second);
    assert_eq!(
        instances(&second),
        lines(&[
            "reused instance prism/collections/list_of::listOf<Int>",
            "reused instance prism/collections/list_of::listOf<String>"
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

// --- explicit-file-imports: a file's dependencies are its import lines

/// compilation-and-abi: "A file that nothing imports re-checks nothing". A file beside a
/// program's files that none of them imports is never read: creating it, changing it, breaking
/// it and deleting it leave every check reusing every file, list no line for it, report
/// nothing, and leave the program's output as it was.
#[test]
fn a_file_that_nothing_imports_re_checks_nothing() {
    let workspace = Workspace::new(
        "unimported_file",
        &[
            ("lib/text.prism", TEXT),
            (
                "app/main.prism",
                "package app\nimport /lib/text\nimport /prism/core\nfun main() { println(shout(\"a\")) }\n",
            ),
        ],
    );
    let (first, _) = workspace.run_explain("app/main.prism");
    assert_eq!(first, "a\n");
    let reused = lines(&["reused lib/text.prism", "reused app/main.prism"]);
    let unchanged = |step: &str| {
        let output = workspace.run(&["check", "--explain-cache", "app/main.prism"]);
        assert_success(&output);
        assert_eq!(explanation(&output), reused, "{}", step);
        // The check reports nothing but its summary, and no error of the draft.
        assert!(
            !report(&output).contains("error"),
            "{}: {}",
            step,
            report(&output)
        );
        assert!(output.stderr.is_empty(), "{}", step);
        let (stdout, explained) = workspace.run_explain("app/main.prism");
        assert_eq!(stdout, first, "{}", step);
        assert!(
            explained
                .iter()
                .all(|line| !line.contains("draft") && !line.contains("unused")),
            "{}: {:?}",
            step,
            explained
        );
    };
    unchanged("before any edit");
    // A draft that declares the very name `lib/text` exports.
    workspace.write(
        "app/draft.prism",
        "package app\npublic fun shout(s: &String): String = \"draft\"\n",
    );
    unchanged("a draft is created");
    workspace.write(
        "app/draft.prism",
        "package app\npublic fun shout(s: &String): String = \"draft\"\npublic fun extra(): Int = 1\n",
    );
    unchanged("a declaration is added");
    workspace.write(
        "app/draft.prism",
        "package app\npublic fun shout(s: &String): String = \"draft\"\npublic fun other(): Int = 1\n",
    );
    unchanged("a declaration is renamed");
    workspace.write("app/draft.prism", "package app\nfun broken(: {{{ !!!\n");
    unchanged("the draft no longer parses");
    workspace.write(
        "app/draft.prism",
        "package elsewhere\nfun f(): Int = nothing\n",
    );
    unchanged("the draft declares another package and has type errors");
    workspace.write(
        "lib/unused.prism",
        "package lib\npublic fun shout(s: &String): String = \"unused\"\n",
    );
    unchanged("a file is created beside the imported one");
    fs::remove_file(workspace.root.join("app/draft.prism")).unwrap();
    unchanged("the draft is deleted");
}

/// compilation-and-abi: "An import line is the dependency". A file depends on what its import
/// lines name, whether or not it uses a name of it: adding the line checks the file again, and
/// so does a change of the imported file's ABI; a body edit of the imported file does not.
#[test]
fn an_import_line_is_the_dependency() {
    let main = |imports: &str| {
        format!(
            "package app\nimport /lib/text\nimport /prism/core\n{}fun main() {{ println(shout(\"a\")) }}\n",
            imports
        )
    };
    let workspace = Workspace::new(
        "import_line",
        &[("lib/text.prism", TEXT), ("app/main.prism", &main(""))],
    );
    workspace.write(
        "app/draft.prism",
        "package app\npublic fun extra(): Int = 1\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/text.prism", "checked app/main.prism"])
    );
    // The import line makes the draft a file of the program.
    workspace.write("app/main.prism", &main("import draft\n"));
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked app/draft.prism",
            "reused lib/text.prism",
            "checked app/main.prism"
        ])
    );
    // A body edit of the imported file re-checks it alone.
    workspace.write(
        "app/draft.prism",
        "package app\npublic fun extra(): Int = 1 + 1\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked app/draft.prism",
            "reused lib/text.prism",
            "reused app/main.prism"
        ])
    );
    // A change of its signature re-checks its importer, which calls nothing of it.
    workspace.write(
        "app/draft.prism",
        "package app\npublic fun extra(n: Int): Int = n\n",
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked app/draft.prism",
            "reused lib/text.prism",
            "checked app/main.prism"
        ])
    );
    // Without the line, the draft is no file of the program again.
    workspace.write("app/main.prism", &main(""));
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["reused lib/text.prism", "reused app/main.prism"])
    );
}

/// The program of the tests of what a start reads: two directories, a generic of the library,
/// and a file that nothing imports.
fn unit_entries_workspace(name: &str) -> Workspace {
    Workspace::new(
        name,
        &[
            (
                "app/main.prism",
                "package app\n\nimport /lib/text\nimport /prism/collections/list_of\nimport /prism/core\n\nfun main() { println(listOf(label()).size) }\n",
            ),
            (
                "lib/text.prism",
                "package lib\n\npublic fun label(): Int = 1\n",
            ),
            (
                "lib/unused.prism",
                "package lib\n\npublic fun unused(): Int = 2\n",
            ),
        ],
    )
}

/// One start of `workspace`'s program in this process, with the cache `in-process` of the
/// workspace: the program, and what the start read and wrote.
fn start_in_process(workspace: &Workspace) -> (prism_cli::CompiledProgram, usize, usize) {
    start_in_process_with(workspace, prism_library::Library::shared())
}

/// The bundled library in which every file has one more comment, so that the precompiled
/// library serves none of them and they go through the cache: the test library of the
/// scenarios of a program's library entry (`build-cache`).
fn commented_library() -> std::sync::Arc<prism_library::Library> {
    static LIBRARY: std::sync::OnceLock<std::sync::Arc<prism_library::Library>> =
        std::sync::OnceLock::new();
    std::sync::Arc::clone(LIBRARY.get_or_init(|| {
        std::sync::Arc::new(prism_library::Library::with_modules(
            prism_library::Library::bundled()
                .modules()
                .iter()
                .map(|module| {
                    (
                        module.path.clone(),
                        format!("{}// One more comment.\n", module.source),
                    )
                })
                .collect(),
        ))
    }))
}

/// [`start_in_process`] with `library` as the bundled library.
fn start_in_process_with(
    workspace: &Workspace,
    library: std::sync::Arc<prism_library::Library>,
) -> (prism_cli::CompiledProgram, usize, usize) {
    let options = prism_cli::RunOptions {
        cache: Some(prism_cli::cache::BuildCache::open(
            workspace.cache.join("in-process"),
            prism_abi::ContentHash::of(b"a compiler"),
        )),
        library,
        ..prism_cli::RunOptions::default()
    };
    let program = prism_cli::compile_program_with(&workspace.root.join("app/main.prism"), &options)
        .unwrap_or_else(|error| panic!("{}", error.render()));
    let cache = options.cache.as_ref().expect("the cache");
    (program, cache.reads() as usize, cache.writes() as usize)
}

/// The number of the program's files that are the library's.
fn library_files(program: &prism_cli::CompiledProgram) -> usize {
    program
        .files
        .iter()
        .filter(|file| file.0.starts_with("prism/"))
        .count()
}

/// build-cache: "An unchanged program reads one entry per file": a file's unit entry holds its
/// summary with its code, and the precompiled library serves the program's library files, so
/// the second start of a program reads one entry for each workspace file and one for each
/// instance, none for its library files, and no check entry.
#[test]
fn an_unchanged_program_reads_one_entry_per_file() {
    let workspace = unit_entries_workspace("unit_summaries");
    let (first, _, written) = start_in_process(&workspace);
    assert!(first.compiled_functions > 0 && written > 0);
    assert_eq!(entries_of_kind(&workspace, "library").len(), 0);
    let (second, reads, written) = start_in_process(&workspace);
    assert_eq!(second.compiled_functions, 0);
    assert_eq!(written, 0, "a warm start writes nothing");
    assert!(second.files.len() >= 4 && !second.instances.is_empty());
    assert!(
        second
            .files
            .iter()
            .all(|file| !file.0.ends_with("unused.prism")),
        "{:?}",
        second.files
    );
    let library = library_files(&second);
    assert!(library >= 3, "{:?}", second.files);
    // One entry per workspace file and per instance, and none for the library's files.
    assert_eq!(
        reads,
        second.files.len() - library + second.instances.len(),
        "{:?} {:?}",
        second.files,
        second.instances
    );
}

/// Every file of `directory`, recursively.
fn files_under(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut directories = vec![directory.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                directories.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

/// The entries of `workspace`'s in-process cache whose header names the kind `kind`.
fn entries_of_kind(workspace: &Workspace, kind: &str) -> Vec<PathBuf> {
    let line = format!("\nkind {}\n", kind);
    files_under(&workspace.cache.join("in-process"))
        .into_iter()
        .filter(|path| {
            fs::read(path)
                .map(|bytes| {
                    let header = &bytes[..bytes.len().min(64)];
                    header.starts_with(b"prism-cache ")
                        && String::from_utf8_lossy(header).contains(&line)
                })
                .unwrap_or(false)
        })
        .collect()
}

/// build-cache: "A library entry stands for its unit entries": once the library entry is
/// written, a start needs none of the unit entries it holds.
#[test]
fn a_library_entry_stands_for_its_unit_entries() {
    let workspace = unit_entries_workspace("library_entry_alone");
    let (second, _, _) = start_in_process_with(&workspace, commented_library());
    assert_eq!(entries_of_kind(&workspace, "library").len(), 1);
    // Every unit entry is removed, the library files' and the two workspace files': the
    // start takes the library's code from the library entry and compiles the two files again.
    let units = entries_of_kind(&workspace, "unit");
    assert_eq!(units.len(), second.files.len());
    for unit in &units {
        fs::remove_file(unit).unwrap();
    }
    let (third, _, written) = start_in_process_with(&workspace, commented_library());
    assert_eq!(written, 2, "the two workspace files' unit entries");
    for (path, outcome) in &third.files {
        let expected = if path.starts_with("prism/") {
            prism_cli::CacheOutcome::Reused
        } else {
            prism_cli::CacheOutcome::Compiled
        };
        assert_eq!(*outcome, expected, "{}", path.display());
    }
    assert_eq!(
        third.files.iter().map(|file| &file.0).collect::<Vec<_>>(),
        second.files.iter().map(|file| &file.0).collect::<Vec<_>>()
    );
}

/// build-cache: "A damaged library entry is ignored": the start reads each unit entry instead
/// and writes the library entry again.
#[test]
fn a_damaged_library_entry_is_ignored() {
    let workspace = unit_entries_workspace("library_entry_damaged");
    let (second, _, _) = start_in_process_with(&workspace, commented_library());
    let entries = entries_of_kind(&workspace, "library");
    assert_eq!(entries.len(), 1);
    let mut bytes = fs::read(&entries[0]).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    fs::write(&entries[0], &bytes).unwrap();
    let (third, reads, written) = start_in_process_with(&workspace, commented_library());
    assert_eq!(third.compiled_functions, 0);
    assert_eq!(
        third.files.iter().map(|file| &file.0).collect::<Vec<_>>(),
        second.files.iter().map(|file| &file.0).collect::<Vec<_>>()
    );
    assert_eq!(reads, third.files.len() + third.instances.len());
    assert_eq!(written, 1, "the library entry is written again");
    let (fourth, reads, written) = start_in_process_with(&workspace, commented_library());
    assert_eq!(written, 0);
    assert_eq!(
        reads,
        fourth.files.len() - library_files(&fourth) + 1 + fourth.instances.len()
    );
}

/// build-cache: "A program keeps one library entry" (R2 of `explicit-file-imports`): a program
/// whose library files change rewrites its library entry instead of adding one, a truncated
/// entry is read as none, and another program gets one of its own.
#[test]
fn a_program_keeps_one_library_entry() {
    let workspace = unit_entries_workspace("library_entry_per_program");
    start_in_process_with(&workspace, commented_library());
    assert_eq!(entries_of_kind(&workspace, "library").len(), 1);
    let main = |imports: &str| {
        format!(
            "package app\n\nimport /lib/text\nimport /prism/collections/list_of\nimport /prism/core\n{}\nfun main() {{ println(listOf(label()).size) }}\n",
            imports
        )
    };
    // The program reaches one library file more, then two more, then one less: each start
    // compiles nothing of the library it already had and leaves one library entry.
    for imports in [
        "import /prism/collections/map\n",
        "import /prism/collections/map\nimport /prism/collections/fold\nimport /prism/system\n",
        "import /prism/collections/fold\nimport /prism/system\n",
    ] {
        workspace.write("app/main.prism", &main(imports));
        let (_, _, written) = start_in_process_with(&workspace, commented_library());
        assert!(written > 0);
        assert_eq!(
            entries_of_kind(&workspace, "library").len(),
            1,
            "{}",
            imports
        );
        let (program, reads, written) = start_in_process_with(&workspace, commented_library());
        assert_eq!((program.compiled_functions, written), (0, 0), "{}", imports);
        assert_eq!(
            reads,
            program.files.len() - library_files(&program) + 1 + program.instances.len(),
            "{}",
            imports
        );
    }
    // A truncated library entry is a miss, and the start writes it again.
    let entry = entries_of_kind(&workspace, "library").remove(0);
    let bytes = fs::read(&entry).unwrap();
    fs::write(&entry, &bytes[..bytes.len() / 3]).unwrap();
    let (program, reads, written) = start_in_process_with(&workspace, commented_library());
    assert_eq!(program.compiled_functions, 0);
    assert_eq!(reads, program.files.len() + program.instances.len());
    assert_eq!(written, 1, "the library entry is written again");
    // Another program of the workspace, with the same library files, has its own entry.
    workspace.write(
        "app/other.prism",
        &main("import /prism/collections/fold\nimport /prism/system\n"),
    );
    let options = prism_cli::RunOptions {
        cache: Some(prism_cli::cache::BuildCache::open(
            workspace.cache.join("in-process"),
            prism_abi::ContentHash::of(b"a compiler"),
        )),
        library: commented_library(),
        ..prism_cli::RunOptions::default()
    };
    let other = prism_cli::compile_program_with(&workspace.root.join("app/other.prism"), &options)
        .unwrap_or_else(|error| panic!("{}", error.render()));
    assert!(other.compiled_functions > 0, "app/other is a new unit");
    assert_eq!(entries_of_kind(&workspace, "library").len(), 2);
}

/// One `prism check` of `workspace`'s program in this process, with its in-process cache and
/// the test library of [`commented_library`]: the report, and what the check read and wrote.
fn check_in_process(workspace: &Workspace) -> (prism_cli::CheckReport, usize, usize) {
    let options = prism_cli::CheckOptions {
        cache: Some(prism_cli::cache::BuildCache::open(
            workspace.cache.join("in-process"),
            prism_abi::ContentHash::of(b"a compiler"),
        )),
        library: commented_library(),
        ..prism_cli::CheckOptions::default()
    };
    let report = prism_cli::check_path_with(&workspace.root.join("app/main.prism"), &options)
        .unwrap_or_else(|error| panic!("{}", error.render()));
    let cache = options.cache.as_ref().expect("the cache");
    (report, cache.reads() as usize, cache.writes() as usize)
}

/// build-cache: "A check reads its library files' check entries together" (R2 of
/// `explicit-file-imports`): a check that changes nothing reads one entry per workspace file
/// and one for the library's, and a damaged one is read as none.
#[test]
fn a_check_reads_its_library_files_check_entries_together() {
    let workspace = unit_entries_workspace("library_checks");
    let (first, _, written) = check_in_process(&workspace);
    assert!(first.library_files.len() >= 3, "{:?}", first.library_files);
    // A check entry per file, the records of the library's generics and the library entry.
    assert!(written > first.library_files.len() + first.checked_files.len());
    assert_eq!(entries_of_kind(&workspace, "library").len(), 1);
    let (second, reads, written) = check_in_process(&workspace);
    assert_eq!(written, 0, "a warm check writes nothing");
    assert!(second
        .library_files
        .iter()
        .chain(&second.checked_files)
        .all(|file| file.cache == prism_cli::CacheOutcome::Reused));
    assert_eq!(reads, second.checked_files.len() + 1);
    let entry = entries_of_kind(&workspace, "library").remove(0);
    let mut bytes = fs::read(&entry).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    fs::write(&entry, &bytes).unwrap();
    let (third, reads, written) = check_in_process(&workspace);
    assert_eq!(reads, third.checked_files.len() + third.library_files.len());
    assert_eq!(written, 1, "the library entry is written again");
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

/// code-generation: "A body that starts raising changes no hash" (D2 of `error-unwinding`): no
/// signature says whether a body raises, so a body that starts to raise rechecks only its file.
#[test]
fn a_body_that_starts_raising_changes_no_hash() {
    let workspace = Workspace::new(
        "starts-raising",
        &[
            ("lib/math.prism", "package lib\npublic fun half(n: Int): Int = n\n"),
            (
                "app/main.prism",
                "package app\nimport /lib/math\nimport /prism/core\nfun main() { println(half(4)) }\n",
            ),
        ],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "4\n");
    let (before, _) = abi_of(&workspace, "lib/math.prism");
    workspace.write(
        "lib/math.prism",
        "package lib\npublic fun half(n: Int): Int = n / (n - 4)\n",
    );
    let (after, _) = abi_of(&workspace, "lib/math.prism");
    assert_eq!(before, after);
    let output = workspace.run(&["run", "--explain-cache", "app/main.prism"]);
    assert_eq!(output.status.code(), Some(101), "{}", report(&output));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("ArithmeticException: / by zero\n"),
        "{}",
        stderr
    );
    let explained = run_explanation(&output);
    assert!(
        explained.contains(&"checked lib/math.prism".to_string()),
        "{:?}",
        explained
    );
    assert!(
        explained.contains(&"reused app/main.prism".to_string()),
        "{:?}",
        explained
    );
}

/// The files of "A changed base rechecks subclasses and their users"
/// (`compilation-and-abi`, D19 of `interfaces-and-inheritance`).
const BASE: &str = "package lib\npublic open class Base {\n    open fun step(n: Int): Int = n\n}\n";
const SUBCLASS_MODEL: &str = "package app\nimport /lib/base\npublic class Model : Base() {\n    override fun step(n: Int): Int = n + 1\n}\n";
const SUBCLASS_MAIN: &str =
    "package app\nimport /prism/core\nimport model\nfun main() { println(Model().step(1)) }\n";
const OTHER: &str = "package app\npublic fun other(): Int = 1\n";
const SIDE: &str = "package app\nimport other\nfun side(): Int = other()\n";

/// The explanation lines of a check of every file of the workspace, sorted.
fn explain_all(workspace: &Workspace) -> Vec<String> {
    let mut all = Vec::new();
    for entry in ["app/main.prism", "app/side.prism"] {
        for line in workspace.explain(entry) {
            if !all.contains(&line) {
                all.push(line);
            }
        }
    }
    all.sort();
    all
}

/// compilation-and-abi: "A changed base rechecks subclasses and their users".
#[test]
fn a_changed_base_rechecks_subclasses_and_their_users() {
    let files = [
        ("lib/base.prism", BASE),
        ("app/model.prism", SUBCLASS_MODEL),
        ("app/main.prism", SUBCLASS_MAIN),
        ("app/other.prism", OTHER),
        ("app/side.prism", SIDE),
    ];
    let workspace = Workspace::new("changed-base", &files);
    explain_all(&workspace);
    workspace.write(
        "lib/base.prism",
        &BASE.replace("n\n}", "n\n    open fun reset(): Int = 0\n}"),
    );
    assert_eq!(
        explain_all(&workspace),
        lines(&[
            "checked app/main.prism",
            "checked app/model.prism",
            "checked lib/base.prism",
            "reused app/other.prism",
            "reused app/side.prism",
        ])
    );
    let workspace = Workspace::new("changed-base-body", &files);
    explain_all(&workspace);
    workspace.write("lib/base.prism", &BASE.replace("= n\n", "= n * 2\n"));
    assert_eq!(
        explain_all(&workspace),
        lines(&[
            "checked lib/base.prism",
            "reused app/main.prism",
            "reused app/model.prism",
            "reused app/other.prism",
            "reused app/side.prism",
        ])
    );
}

/// The file of "Edits that keep and that change the hash" (`compilation-and-abi`, D19 of
/// `interfaces-and-inheritance`).
const SHAPE: &str = "package lib\npublic open class Shape(val sides: Int) {\n    open fun area(): Int = 0\n    private fun helper(): Int = 1\n}\npublic class Square : Shape(4) {\n    override fun area(): Int = 16\n}\n";

/// compilation-and-abi: "Edits that keep and that change the hash".
#[test]
fn edits_that_keep_and_that_change_the_hash_of_a_hierarchy() {
    let workspace = Workspace::new("hierarchy-hash", &[("lib/shape.prism", SHAPE)]);
    let (original, _) = abi_of(&workspace, "lib/shape.prism");
    let kept = [
        SHAPE.replace("= 16", "= 4 * 4"),
        SHAPE.replace("Shape(4)", "Shape(2 + 2)"),
        SHAPE.replace("    private fun helper(): Int = 1\n", ""),
        SHAPE.replace(
            "    open fun area(): Int = 0\n    private fun helper(): Int = 1\n",
            "    private fun helper(): Int = 1\n    open fun area(): Int = 0\n",
        ),
    ];
    for edit in &kept {
        workspace.write("lib/shape.prism", edit);
        assert_eq!(
            abi_of(&workspace, "lib/shape.prism").0,
            original,
            "{}",
            edit
        );
    }
    let changed = [
        SHAPE
            .replace("open fun area", "fun area")
            .replace("    override fun area(): Int = 16\n", ""),
        SHAPE.replace("    override fun area(): Int = 16\n", ""),
        SHAPE.replace("public class Square", "public open class Square"),
    ];
    for edit in &changed {
        workspace.write("lib/shape.prism", edit);
        assert_ne!(
            abi_of(&workspace, "lib/shape.prism").0,
            original,
            "{}",
            edit
        );
    }
}

/// The printed lines of `prism abi <file>`.
fn abi_lines(workspace: &Workspace, file: &str) -> Vec<String> {
    let output = workspace.run(&["abi", file]);
    assert_success(&output);
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().to_string())
        .collect()
}

/// compilation-and-abi: "The printed entry of an interface".
#[test]
fn the_printed_entry_of_an_interface() {
    let shapes = "package lib\npublic fun interface Mapper : Named {\n    fun apply(value: Int): Int\n    fun twice(value: Int): Int = apply(apply(value))\n    private fun helper(): Int = 1\n}\npublic interface Named {\n    val name: Int\n}\n";
    let workspace = Workspace::new("interface-entry", &[("lib/shapes.prism", shapes)]);
    let printed = abi_lines(&workspace, "lib/shapes.prism");
    for expected in [
        "public fun interface Mapper : Named",
        "fun apply(value: Int): Int (abstract)",
        "fun twice(value: Int): Int",
        "public interface Named",
        "val name: Int",
    ] {
        assert!(
            printed.iter().any(|line| line == expected),
            "{}: {:#?}",
            expected,
            printed
        );
    }
    assert!(
        !printed
            .iter()
            .any(|line| line.contains("helper") || line.contains("apply(apply")),
        "{:#?}",
        printed
    );
}

/// compilation-and-abi: "The printed entry of a subclass".
#[test]
fn the_printed_entry_of_a_subclass() {
    let lifecycle =
        "package lib\npublic open class ViewModel {\n    protected open fun onCleared() { }\n}\n";
    let vm = "package app\nimport /lib/lifecycle\npublic interface Named\npublic abstract class Screen(val id: Int) : ViewModel(), Named {\n    protected abstract fun title(): Int\n    final override fun toString(): String = \"s\"\n    open val depth: Int = 0\n    override fun onCleared() { }\n}\n";
    let workspace = Workspace::new(
        "subclass-entry",
        &[("lib/lifecycle.prism", lifecycle), ("app/vm.prism", vm)],
    );
    let printed = abi_lines(&workspace, "app/vm.prism");
    for expected in [
        "public abstract class Screen : ViewModel(), Named",
        "protected abstract fun title(): Int",
        "final override fun toString(): String",
        "open val depth: Int",
        "override fun onCleared(): Unit",
        "val id: Int",
    ] {
        assert!(
            printed.iter().any(|line| line == expected),
            "{}: {:#?}",
            expected,
            printed
        );
    }
}

/// compilation-and-abi: "A private member and a reordering under a dependent" (D10 of
/// `interfaces-and-inheritance`). Positions follow the keys of the overridable members, so a
/// reordered base with a new private member leaves the subclass's unit as it was.
#[test]
fn a_private_member_and_a_reordering_under_a_dependent() {
    const BASE: &str = "package lib\npublic open class Base {\n    open fun a(): Int = 1\n    open fun b(): Int = 2\n}\n";
    const MAIN: &str = "package app\nimport /lib/base\nimport /prism/core\nclass Sub : Base() {\n    override fun b(): Int = 20\n}\nfun main() {\n    val x: Base = Sub()\n    println(x.a() + x.b())\n}\n";
    let workspace = Workspace::new(
        "reordered-base",
        &[("lib/base.prism", BASE), ("app/main.prism", MAIN)],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "21\n");
    workspace.write(
        "lib/base.prism",
        "package lib\npublic open class Base {\n    open fun b(): Int = 2\n    private fun c(): Int = 3\n    open fun a(): Int = 1\n}\n",
    );
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "21\n");
    assert!(
        explained.contains(&"reused app/main.prism".to_string()),
        "{:?}",
        explained
    );
}

/// code-generation: "A private property added to another unit's superclass" (D13 of
/// `interfaces-and-inheritance`). The subclass's unit is reused, and its own property is read
/// past the new private ones: its base cell is filled when the program is linked.
#[test]
fn a_private_property_added_to_another_unit_s_superclass() {
    const BASE: &str = "package lib\npublic open class Base(val id: Int)\n";
    const MAIN: &str = "package app\nimport /lib/base\nimport /prism/core\nclass Sub(val extra: Int) : Base(1)\nfun main() {\n    val s = Sub(7)\n    println(s.id + s.extra)\n}\n";
    let workspace = Workspace::new(
        "padded-base",
        &[("lib/base.prism", BASE), ("app/main.prism", MAIN)],
    );
    let first = workspace.run(&[
        "run",
        "--explain-cache",
        "--check-allocations",
        "app/main.prism",
    ]);
    assert_success(&first);
    assert_eq!(String::from_utf8_lossy(&first.stdout), "8\n");
    workspace.write(
        "lib/base.prism",
        "package lib\npublic open class Base(val id: Int) {\n    private val pad: String = \"x\"\n    private var more: Long = 3L\n}\n",
    );
    let output = workspace.run(&[
        "run",
        "--explain-cache",
        "--check-allocations",
        "app/main.prism",
    ]);
    assert_success(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "8\n");
    assert!(
        run_explanation(&output).contains(&"reused app/main.prism".to_string()),
        "{:?}",
        run_explanation(&output)
    );
}

// --- Generic classes (task 10.2 of `generic-classes`)

/// compilation-and-abi: "A body edit under two users". A body edit of a generic class checks
/// its own file alone, and no run lists an instance of it.
#[test]
fn a_body_edit_under_two_users() {
    const BOX: &str = "package lib\npublic class Box<T>(public val value: T) {\n    public fun get(): T = value\n}\n";
    let workspace = Workspace::new(
        "generic-class-body",
        &[
            ("lib/box.prism", BOX),
            (
                "app/a.prism",
                "package app\nimport /lib/box\npublic fun a(): Int = Box(2).get() + 1\n",
            ),
            (
                "app/b.prism",
                "package app\nimport /lib/box\npublic fun b(): Long = Box(3000000000L).get() + 1L\n",
            ),
            (
                "app/main.prism",
                "package app\nimport /prism/core\nimport a\nimport b\nfun main() {\n    println(a())\n    println(b())\n}\n",
            ),
        ],
    );
    let (stdout, cold) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "3\n3000000001\n");
    assert!(
        !cold.iter().any(|line| line.contains("instance")),
        "{:?}",
        cold
    );
    workspace.write(
        "lib/box.prism",
        &BOX.replace("T = value", "T {\n        return value\n    }"),
    );
    let (stdout, warm) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "3\n3000000001\n");
    let checks: Vec<&String> = warm
        .iter()
        .filter(|line| line.starts_with("checked ") || line.starts_with("reused "))
        .collect();
    assert_eq!(
        checks,
        [
            "checked lib/box.prism",
            "reused app/a.prism",
            "reused app/b.prism",
            "reused app/main.prism",
        ],
        "{:?}",
        warm
    );
    assert!(
        !warm.iter().any(|line| line.contains("instance")),
        "{:?}",
        warm
    );
}

/// compilation-and-abi: "The type parameters of a class", through `prism abi`: the printed
/// entry, the same hash after a renaming, another after each other edit.
#[test]
fn the_printed_type_parameters_of_a_class() {
    const SOURCE: &str = "package lib\npublic interface Source<out T> {\n    public fun next(): T\n}\npublic class Cell<T : Any>(public val value: T) : Source<T> {\n    override fun next(): T = value\n}\n";
    let workspace = Workspace::new("class-type-parameters", &[("lib/source.prism", SOURCE)]);
    let printed = abi_lines(&workspace, "lib/source.prism").join("\n");
    assert!(printed.contains("Source<out T>"), "{}", printed);
    assert!(printed.contains("Cell<T : Any>"), "{}", printed);
    let original = abi_hash(&workspace, "lib/source.prism");
    workspace.write(
        "lib/source.prism",
        &SOURCE
            .replace(
                "Cell<T : Any>(public val value: T) : Source<T>",
                "Cell<E : Any>(public val value: E) : Source<E>",
            )
            .replace("override fun next(): T", "override fun next(): E"),
    );
    assert_eq!(
        abi_hash(&workspace, "lib/source.prism"),
        original,
        "renamed"
    );
    for (edit, what) in [
        (
            SOURCE.replace("Source<out T>", "Source<T>"),
            "'out' removed",
        ),
        (
            SOURCE.replace("T : Any>", "T : Any?>"),
            "the bound made nullable",
        ),
    ] {
        workspace.write("lib/source.prism", &edit);
        assert_ne!(
            abi_hash(&workspace, "lib/source.prism"),
            original,
            "{}",
            what
        );
    }
}

// --- The forms of overrides across files (task 10.2 of `generic-classes`)

/// The files of "An override's form follows its supertypes' edits" (`compilation-and-abi`):
/// `main` imports `model` alone, whose `C` overrides through `middle`'s `M` a member that
/// `base`'s `G` introduces. Whether `C.pick` takes words or raw numbers is decided by `G`
/// and `M`, files `main` does not import.
const FORM_BASE: &str = "package lib\nimport /prism/core\npublic open class G<T>(val seed: T) {\n    public open fun pick(x: T, flag: Boolean): T = if (flag) x else seed\n}\npublic interface Src<T> {\n    public fun produce(): T\n}\n";
const FORM_MIDDLE: &str = "package app\nimport /lib/base\npublic open class M : G<Double>(1.5)\n";
const FORM_MODEL: &str = "package app\nimport /lib/base\nimport middle\npublic class C : M() {\n    override fun pick(x: Double, flag: Boolean): Double = if (flag) super.pick(x, flag) + 1.0 else seed\n}\npublic class LongSrc(val n: Long) : Src<Long> {\n    override fun produce(): Long = n\n}\n";
const FORM_MAIN: &str = "package app\nimport /prism/core\nimport model\nfun main() {\n    val c = C()\n    println(c.pick(11.5, true))\n    println(c.pick(11.5, false))\n    println(LongSrc(5L).produce() + 1L)\n}\n";

const CHECKED_MAIN: &str = "checked app/main.prism";

/// A run of `app/main.prism` under `--check-allocations` with the cache, which must print
/// `expected`, explain `main` with the line `main_line` (`checked app/main.prism` for a new
/// key, `reused ...` for a state the cache has seen), and print what a run without the cache
/// prints.
fn run_checking_main(workspace: &Workspace, expected: &str, main_line: &str, step: &str) {
    let output = workspace.run(&[
        "run",
        "--explain-cache",
        "--check-allocations",
        "app/main.prism",
    ]);
    assert!(
        output.status.success(),
        "{}: {}\n{}",
        step,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        expected,
        "{}",
        step
    );
    assert!(
        run_explanation(&output).contains(&main_line.to_string()),
        "{}: {:?}",
        step,
        run_explanation(&output)
    );
    let fresh = workspace.run(&["run", "--no-cache", "--check-allocations", "app/main.prism"]);
    assert_success(&fresh);
    assert_eq!(String::from_utf8_lossy(&fresh.stdout), expected, "{}", step);
}

/// compilation-and-abi: "An override's form follows its supertypes' edits". Each edit of a
/// file `main` does not import, with `main` cached from the step before, checks `main` again
/// (the importer's ABI hash covers the entries of the supertypes its classes reach), and the
/// cached program prints what an uncached one does: a call never passes a raw number where
/// the override reads a word, or the reverse.
#[test]
fn an_override_s_form_follows_its_supertypes_edits() {
    let workspace = Workspace::new(
        "override-forms",
        &[
            ("lib/base.prism", FORM_BASE),
            ("app/middle.prism", FORM_MIDDLE),
            ("app/model.prism", FORM_MODEL),
            ("app/main.prism", FORM_MAIN),
        ],
    );
    run_checking_main(&workspace, "12.5\n1.5\n6\n", CHECKED_MAIN, "initial");
    // The introducer's parameter made concrete: `C.pick` takes raw numbers.
    let concrete = FORM_BASE.replace(
        "public open fun pick(x: T, flag: Boolean): T = if (flag) x else seed",
        "public open fun pick(x: Double, flag: Boolean): Double = if (flag) x else 0.0",
    );
    workspace.write("lib/base.prism", &concrete);
    run_checking_main(&workspace, "12.5\n1.5\n6\n", CHECKED_MAIN, "made concrete");
    // And back: words again, which the cache has seen (the key of every file is the one of
    // the first run).
    workspace.write("lib/base.prism", FORM_BASE);
    run_checking_main(
        &workspace,
        "12.5\n1.5\n6\n",
        "reused app/main.prism",
        "made generic again",
    );
    // A type parameter added.
    let two = FORM_BASE.replace("G<T>(val seed: T)", "G<T, U>(val seed: T)");
    workspace.write("lib/base.prism", &two);
    workspace.write(
        "app/middle.prism",
        &FORM_MIDDLE.replace("G<Double>", "G<Double, Int>"),
    );
    run_checking_main(
        &workspace,
        "12.5\n1.5\n6\n",
        CHECKED_MAIN,
        "a type parameter added",
    );
    // A bound changed.
    let bounded = two.replace("G<T, U>", "G<T : Any, U>");
    workspace.write("lib/base.prism", &bounded);
    run_checking_main(
        &workspace,
        "12.5\n1.5\n6\n",
        CHECKED_MAIN,
        "a bound changed",
    );
    // Variance changed.
    let variant = bounded.replace("Src<T>", "Src<out T>");
    workspace.write("lib/base.prism", &variant);
    run_checking_main(
        &workspace,
        "12.5\n1.5\n6\n",
        CHECKED_MAIN,
        "variance changed",
    );
    // An override added in the middle file.
    workspace.write(
        "app/middle.prism",
        "package app\nimport /lib/base\npublic open class M : G<Double, Int>(1.5) {\n    override fun pick(x: Double, flag: Boolean): Double = if (flag) x * 2.0 else seed\n}\n",
    );
    run_checking_main(
        &workspace,
        "24.0\n1.5\n6\n",
        CHECKED_MAIN,
        "an override added in the middle",
    );
    // The middle file introduces the member instead: raw numbers again, the base's member
    // gone.
    workspace.write(
        "lib/base.prism",
        &variant.replace(
            "    public open fun pick(x: T, flag: Boolean): T = if (flag) x else seed\n",
            "",
        ),
    );
    workspace.write(
        "app/middle.prism",
        "package app\nimport /lib/base\npublic open class M : G<Double, Int>(1.5) {\n    public open fun pick(x: Double, flag: Boolean): Double = if (flag) x * 3.0 else seed\n}\n",
    );
    run_checking_main(
        &workspace,
        "35.5\n1.5\n6\n",
        CHECKED_MAIN,
        "introduced in the middle",
    );
}

/// compilation-and-abi: "An interface that gains an overload rechecks its implementers"
/// (review of `class-constructors-and-overloads`). The interface's member takes the key of its
/// parameter types when a second member of its name is added, so the class of another file
/// that implements it, and the subclass of a third file, are checked again with the new keys,
/// and every call still reaches its body.
#[test]
fn an_interface_that_gains_an_overload_rechecks_its_implementers() {
    const I: &str = "package lib\npublic interface I {\n    fun f(x: Int): Int\n}\n";
    const MID: &str = "package lib\nimport /lib/i\npublic open class Mid : I {\n    override fun f(x: Int): Int = 1\n    public open fun g(): Int = 7\n}\n";
    const LEAF: &str = "package app\nimport /lib/i\nimport /lib/mid\npublic class Leaf : Mid() {\n    override fun f(x: Int): Int = 2\n    override fun g(): Int = 8\n}\n";
    const MAIN: &str = "package app\nimport /lib/i\nimport /lib/mid\nimport leaf\nimport /prism/core\nfun main() {\n    val i: I = Leaf()\n    println(i.f(1))\n    val m: Mid = Leaf()\n    println(m.g() + m.f(3))\n    println(Mid().f(4))\n}\n";
    let workspace = Workspace::new(
        "interface_overload",
        &[
            ("lib/i.prism", I),
            ("lib/mid.prism", MID),
            ("app/leaf.prism", LEAF),
            ("app/main.prism", MAIN),
        ],
    );
    let (stdout, _) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "2\n10\n1\n");
    // `f` becomes overloaded where it is introduced: its key carries `(Int)` now.
    workspace.write(
        "lib/i.prism",
        "package lib\npublic interface I {\n    fun f(s: String): Int = 5\n    fun f(x: Int): Int\n}\n",
    );
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "2\n10\n1\n");
    for file in [
        "lib/i.prism",
        "lib/mid.prism",
        "app/leaf.prism",
        "app/main.prism",
    ] {
        assert!(
            explained.contains(&format!("checked {}", file)),
            "{} is checked again: {:?}",
            file,
            explained
        );
    }
    // A caller of the new overload, through the interface and the subclass.
    workspace.write(
        "app/main.prism",
        &MAIN.replace(
            "    println(Mid().f(4))\n",
            "    println(Mid().f(4))\n    println(i.f(\"ab\") + Leaf().f(\"c\"))\n",
        ),
    );
    let (stdout, explained) = workspace.run_explain("app/main.prism");
    assert_eq!(stdout, "2\n10\n1\n10\n");
    assert!(
        explained.contains(&"reused app/leaf.prism".to_string()),
        "{:?}",
        explained
    );
}

/// execution: "A mode does not reuse another mode's code" (`count-optimizer`). A program run
/// in the default counting mode, then naive on the same cache, compiles its unit anew under
/// another key; a third run in the default mode reads its first entries and writes nothing.
#[test]
fn a_mode_does_not_reuse_another_mode_s_code() {
    let workspace = Workspace::new(
        "counting_modes",
        &[(
            "main.prism",
            "import /prism/core\nclass Child(val id: Int)\nclass Holder(var child: Child)\nfun main() { val h = Holder(Child(3)); println(h.child.id) }\n",
        )],
    );
    let run = |counts: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_prism"))
            .current_dir(&workspace.root)
            .env("PRISM_CACHE", &workspace.cache)
            .env("PRISM_COUNTS", counts)
            .args(["run", "--explain-cache", "main.prism"])
            .output()
            .expect("failed to execute prism CLI");
        assert_success(&output);
        assert_eq!(String::from_utf8_lossy(&output.stdout), "3\n");
        String::from_utf8_lossy(&output.stderr).to_string()
    };
    run("all");
    let optimized = workspace.entries();
    let naive = run("naive");
    let both = workspace.entries();
    assert!(
        both.len() > optimized.len() && optimized.is_subset(&both),
        "the naive run wrote no entry of its own:\n{}",
        naive
    );
    run("all");
    assert_eq!(workspace.entries(), both, "the default mode compiled again");
}

/// The files of "A class a private field holds is named, not recorded" (`compilation-and-abi`):
/// a class with an `equals` override, a struct exporting it as a private field, and an
/// importer of the struct alone that compares two of its values.
const HELD_ITEMS: &str = "package lib
public open class Items(public val n: Int) {
    override fun equals(other: Any?): Boolean = other is Items && other.n == n
    override fun hashCode(): Int = n
}
";
const HELD_HOLDER: &str = "package lib
import items
public struct Holder {
    private val items: Items
    public val size: Int
}
public fun holderOf(n: Int): Holder = Holder(Items(n), n)
";
const HELD_MAIN: &str = "package app
import /lib/holder
import /prism/core
fun main() {
    val a = holderOf(2)
    println(a.size)
    println(a == holderOf(2))
}
";

/// compilation-and-abi: "A class a private field holds is named, not recorded". An importer
/// of a struct whose private field holds a class lays the field out as a word and compares it
/// through the object's descriptor, so the class's members are not in the struct file's ABI
/// hash: an edit of them, the `equals` override removed included, checks the class's file and
/// the struct's again and reuses the importer, which prints what an uncached run prints. Once
/// the field is public, the importer can read it and the class's entry is in the hash again:
/// the same kind of edit checks the importer.
#[test]
fn a_class_a_private_field_holds_is_named_not_recorded() {
    let workspace = Workspace::new(
        "private-class-field",
        &[
            ("lib/items.prism", HELD_ITEMS),
            ("lib/holder.prism", HELD_HOLDER),
            ("app/main.prism", HELD_MAIN),
        ],
    );
    run_checking_main(&workspace, "2\ntrue\n", CHECKED_MAIN, "first run");
    // A member added to the class: nothing the importer can observe.
    let grown = HELD_ITEMS.replace(
        "    override fun hashCode(): Int = n\n",
        "    override fun hashCode(): Int = n\n    public fun twice(): Int = n * 2\n",
    );
    workspace.write("lib/items.prism", &grown);
    run_checking_main(
        &workspace,
        "2\ntrue\n",
        "reused app/main.prism",
        "a member added",
    );
    // The override removed: the descriptor answers, and the importer's code is unchanged.
    let identity = "package lib\npublic open class Items(public val n: Int) {\n    public fun twice(): Int = n * 2\n}\n";
    workspace.write("lib/items.prism", identity);
    run_checking_main(
        &workspace,
        "2\nfalse\n",
        "reused app/main.prism",
        "the override removed",
    );
    // The field made public: the importer may read it, and the class's entry is reached.
    let public = HELD_HOLDER.replace("private val items", "public val items");
    workspace.write("lib/holder.prism", &public);
    run_checking_main(
        &workspace,
        "2\nfalse\n",
        CHECKED_MAIN,
        "the field made public",
    );
    // A member added now changes the importer's key.
    workspace.write(
        "lib/items.prism",
        &identity.replace("n * 2\n", "n * 2\n    public fun thrice(): Int = n * 3\n"),
    );
    run_checking_main(
        &workspace,
        "2\nfalse\n",
        CHECKED_MAIN,
        "a member added to a public field's class",
    );
}

/// The types of "Every kind a private field holds is named, not recorded": an interface, a
/// sealed interface, an open class with an `equals` override and a generic data class.
const NAMED_TYPES: &str = "package lib
import /prism/core
public interface Shape {
    fun area(): Int
}
public class Square(public val side: Int) : Shape {
    override fun area(): Int = side * side
    override fun equals(other: Any?): Boolean = other is Square && other.side == side
    override fun hashCode(): Int = side
}
public sealed interface Token
public data class Word(val n: Int) : Token
public open class Items(public val n: Int) {
    override fun equals(other: Any?): Boolean = other is Items && other.n == n
    override fun hashCode(): Int = n
}
public data class Box<T>(public val value: T)
";

/// The importer of every case: it compares holders, holds one in a nullable and in a struct of
/// its own, which a `var` replaces, with the allocation check on, so that drop and trace run
/// beside equality. (It held one in a `MutableState` before a state held an object only:
/// `state-objects` D8.)
const NAMED_MAIN: &str = "package app
import /lib/holder
import /prism/core
struct Mine(val holder: Holder, val k: Int)
fun main() {
    val a = holderOf(2)
    println(a == holderOf(2))
    println(a == holderOf(3))
    println(a.size)
    val b: Holder? = holderOf(2)
    println(b == holderOf(2))
    println(Mine(holderOf(2), 1) == Mine(holderOf(2), 1))
    println(Mine(holderOf(2), 1) == Mine(holderOf(3), 1))
    var m = Mine(holderOf(2), 1)
    m = Mine(holderOf(2), 2)
    m = Mine(holderOf(3), 3)
    println(m.holder.size)
}
";

/// compilation-and-abi: "A class a private field holds is named, not recorded", for every kind
/// of type a private field can name without its entry: an interface, its nullable, a list of
/// it, a sealed interface, a class's nullable and list, a function type returning an
/// interface, a generic class over an interface, and an interface held by a struct and by an
/// enum that the importer knows for layout alone. For each, the importer compares the holder,
/// keeps it in a nullable and in a struct of its own, which a `var` replaces, under
/// `--check-allocations`, and prints what an uncached run prints; members added to every type
/// then change nothing the importer can observe, which is reused.
#[test]
fn every_kind_a_private_field_holds_is_named_not_recorded() {
    let cases: [(&str, &str, &str, &str); 10] = [
        ("interface", "private val f: Shape", "Square(n)", ""),
        (
            "nullable-interface",
            "private val f: Shape?",
            "if (n > 0) Square(n) else null",
            "",
        ),
        (
            "list-of-interface",
            "private val f: List<Shape>",
            "listOf(Square(n))",
            "import /prism/collections/{list, list_of}\n",
        ),
        ("sealed-interface", "private val f: Token", "Word(n)", ""),
        ("nullable-class", "private val f: Items?", "Items(n)", ""),
        (
            "list-of-class",
            "private val f: List<Items>",
            "listOf(Items(n))",
            "import /prism/collections/{list, list_of}\n",
        ),
        (
            "function-of-interface",
            "private val f: () -> Shape",
            "{ Square(n) }",
            "",
        ),
        (
            "generic-class-of-interface",
            "private val f: Box<Shape>",
            "Box(Square(n))",
            "",
        ),
        (
            "interface-in-a-laid-out-struct",
            "private val f: Inner",
            "Inner(Square(n))",
            "struct Inner(val shape: Shape)\n",
        ),
        (
            "interface-in-a-laid-out-enum",
            "private val f: Slot",
            "Slot.Full(Square(n))",
            "enum Slot { Empty, Full(Shape) }\n",
        ),
    ];
    let expected = "true\nfalse\n2\ntrue\ntrue\nfalse\n3\n";
    for (name, field, make, extra) in cases {
        let holder = format!(
            "package lib\nimport types\n{}public struct Holder {{\n    {}\n    public val size: Int\n}}\npublic fun holderOf(n: Int): Holder = Holder({}, n)\n",
            extra, field, make
        );
        let workspace = Workspace::new(
            &format!("named-only-{}", name),
            &[
                ("lib/types.prism", NAMED_TYPES),
                ("lib/holder.prism", &holder),
                ("app/main.prism", NAMED_MAIN),
            ],
        );
        run_checking_main(&workspace, expected, CHECKED_MAIN, name);
        // A member added to every type: nothing the importer can observe.
        let grown = NAMED_TYPES
            .replace(
                "    fun area(): Int\n",
                "    fun area(): Int\n    fun perimeter(): Int = 0\n",
            )
            .replace(
                "    override fun hashCode(): Int = n\n",
                "    override fun hashCode(): Int = n\n    public fun twice(): Int = n * 2\n",
            )
            .replace(
                "public data class Box<T>(public val value: T)\n",
                "public data class Box<T>(public val value: T) {\n    public fun get(): T = value\n}\n",
            );
        workspace.write("lib/types.prism", &grown);
        run_checking_main(
            &workspace,
            expected,
            "reused app/main.prism",
            &format!("{}: members added", name),
        );
    }
}

/// A private subclass reached through an exported signature keeps its superclass out of the
/// declaring file's ABI hash, so editing that superclass (or switching the private class's
/// superclass) lets downstream importers reuse their cached check.
#[test]
fn private_subclass_superclass_edit_reuses_downstream_cache() {
    let base_v1 =
        "package lib\npublic open class PubBase {\n    public fun greet(): String = \"hi\"\n}\n";
    let base_v2 = "package lib\npublic open class PubBase {\n    public fun greet(): String = \"hi\"\n    public fun extra(): Int = 1\n}\n";
    let a_pub_base =
        "package lib\nimport base\nclass PrivSub : PubBase()\npublic fun make(): PrivSub = PrivSub()\n";
    let a_secret_base =
        "package lib\nopen class SecretBase\nclass PrivSub : SecretBase()\npublic fun make(): PrivSub = PrivSub()\n";
    let main_src =
        "package app\nimport /lib/a\nimport /prism/core\nfun main() {\n    val x = make()\n    println(x === x)\n}\n";

    let workspace = Workspace::new(
        "private-subclass-abi",
        &[
            ("lib/base.prism", base_v1),
            ("lib/a.prism", a_pub_base),
            ("app/main.prism", main_src),
        ],
    );
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked lib/base.prism",
            "checked lib/a.prism",
            "checked app/main.prism",
        ])
    );

    // Adding a public method to PubBase rechecks base and a, but a's ABI hash is unchanged so
    // downstream app/main.prism reuses its cache.
    workspace.write("lib/base.prism", base_v2);
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&[
            "checked lib/base.prism",
            "checked lib/a.prism",
            "reused app/main.prism",
        ])
    );

    // Changing PrivSub's superclass inside lib/a.prism leaves a's ABI hash unchanged too.
    workspace.write("lib/a.prism", a_secret_base);
    assert_eq!(
        workspace.explain("app/main.prism"),
        lines(&["checked lib/a.prism", "reused app/main.prism"])
    );
}
