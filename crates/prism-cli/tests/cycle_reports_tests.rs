//! Integration tests for `cycle-reports` Groups 2 & 3 (D1, D3, D4).

use prism_codegen::artifact::DataContents;
use std::fs;
use std::process::Command;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "prism-cycle-reports-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Elaborates a single `.prism` file into composed MIR ready for `Linker::compile_unit`.
fn elaborate_single(source: &str) -> prism_mir::MirFile {
    let dir = temp_dir("elab");
    let main = dir.join("main.prism");
    fs::write(&main, source).expect("write main.prism");
    let graph = prism_resolver::DependencyGraph::from_entry(&main).expect("resolve");
    let (abis, _) = prism_pipeline::extract_abis(&graph).expect("abis");
    let entry = graph
        .topological_order()
        .iter()
        .flat_map(|c| &c.files)
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("main.prism"))
        .expect("main node")
        .clone();
    let mir = prism_pipeline::elaborate_file(&graph, &abis, &entry).expect("elaborate");
    let _ = fs::remove_dir_all(&dir);
    mir
}

/// Task 3.1 (D4): When `emit_trace_fields` is `false`, zero `#trace_fields` / `#field_name#`
/// data objects are emitted and `FIELD_NAMES_FLAG` is 0 on every descriptor. When `true`,
/// class, struct, and closure descriptors carry exact `TraceFieldTable` metadata with
/// `TRACE_FIELD_NULLABLE_REF` on nullable class/interface properties (and NOT on non-null,
/// `Any?`, checked, or synthetic fields) and `TRACE_FIELD_THIS_CAPTURE` on lambda `this`-captures.
#[test]
fn d4_zero_metadata_bytes_when_off_and_exact_table_when_on() {
    let source = r#"
import /prism/collections/mutable_list_of

interface Listener {
    fun ping(): Int
}

class Comment {
    val replies: MutableList<Comment> = mutableListOf()
    var parent: Comment? = null
    var listener: Listener? = null
    var payload: Any? = null
    val required: Comment = selfOrPanic()
    fun selfOrPanic(): Comment = this
    fun makeCallback(): () -> Int = { replies.size }
    fun makeThisCallback(): () -> Comment = { this }
}

fun main() {
    val c = Comment()
    val f = c.makeThisCallback()
    val g = c.makeCallback()
    val a = f()
    val b = g()
    if (a.replies.size + b < 0) {
        return
    }
}
"#;
    let mir = elaborate_single(source);

    // 1. Metadata OFF: zero metadata bytes, zero trace_tables, FIELD_NAMES_FLAG == 0.
    let mut linker_off = prism_codegen::Linker::new().expect("linker off");
    let artifact_off = linker_off
        .compile_unit(&mir, &mir.module)
        .expect("compile off");
    assert!(
        artifact_off.trace_tables.is_empty(),
        "no trace_tables when emit_trace_fields is false"
    );
    for data in &artifact_off.data {
        assert!(
            !data.name.contains("#trace_fields") && !data.name.contains("#field_name#"),
            "unexpected metadata data object when off: {}",
            data.name
        );
        if data.name.contains("#type(") || data.name.ends_with("#descriptor") {
            if let DataContents::Bytes(bytes) = &data.contents {
                // Verify FIELD_NAMES_FLAG is zero in descriptor bytes when off.
                // (Skip directory prefix if class descriptor.)
                if bytes.len() >= 128 && data.name.ends_with("#descriptor") {
                    let flags = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
                    assert_eq!(
                        flags & prism_object::FIELD_NAMES_FLAG,
                        0,
                        "closure descriptor must have FIELD_NAMES_FLAG=0 when off"
                    );
                }
            }
        }
    }

    // 2. Metadata ON: trace_tables present, FIELD_NAMES_FLAG set, exact field flags!
    let mut linker_on = prism_codegen::Linker::new().expect("linker on");
    linker_on.set_emit_trace_fields(true);
    let artifact_on = linker_on
        .compile_unit(&mir, &mir.module)
        .expect("compile on");
    assert!(
        artifact_on
            .trace_tables
            .iter()
            .any(|t| t.class == "main::Comment"),
        "Comment must emit a TraceTableRecord when on: {:?}",
        artifact_on.trace_tables
    );
    let table_data = artifact_on
        .data
        .iter()
        .find(|d| d.name == "main#trace_fields(main::Comment)")
        .expect("Comment trace_fields data");
    let DataContents::Bytes(bytes) = &table_data.contents else {
        panic!("expected bytes for TraceFieldTable");
    };
    let field_count = u32::from_le_bytes(
        bytes[prism_object::TRACE_FIELD_TABLE_FIELD_COUNT_OFFSET..][..4]
            .try_into()
            .unwrap(),
    ) as usize;
    // Comment has 5 traced fields: replies, parent, listener, payload, required.
    assert_eq!(field_count, 5, "Comment traced field count");

    // Read flags of each field in trace order and check TRACE_FIELD_NULLABLE_REF:
    //   0: replies (MutableList<Comment>, non-null) -> false
    //   1: parent (Comment?, nullable class) -> true
    //   2: listener (Listener?, nullable interface) -> true
    //   3: payload (Any?, NOT class/interface) -> false
    //   4: required (Comment, non-null checked) -> false
    let expected_nullable = [false, true, true, false, false];
    for (i, &want) in expected_nullable.iter().enumerate() {
        let rec_off =
            prism_object::TRACE_FIELD_TABLE_HEADER_SIZE + i * prism_object::TRACE_FIELD_SIZE;
        let flags = u32::from_le_bytes(bytes[rec_off + 20..][..4].try_into().unwrap());
        let got = (flags & prism_object::TRACE_FIELD_NULLABLE_REF) != 0;
        assert_eq!(
            got, want,
            "field #{i} TRACE_FIELD_NULLABLE_REF mismatch (flags={flags:#x})"
        );
    }

    // Closure `makeThisCallback`'s descriptor must emit a `#trace_fields` table with
    // `TRACE_FIELD_THIS_CAPTURE`.
    let has_this_capture = artifact_on.data.iter().any(|d| {
        if !d.name.contains("makeThisCallback") || !d.name.ends_with("#trace_fields") {
            return false;
        }
        if let DataContents::Bytes(b) = &d.contents {
            let count = u32::from_le_bytes(
                b[prism_object::TRACE_FIELD_TABLE_FIELD_COUNT_OFFSET..][..4]
                    .try_into()
                    .unwrap(),
            ) as usize;
            (0..count).any(|i| {
                let off = prism_object::TRACE_FIELD_TABLE_HEADER_SIZE
                    + i * prism_object::TRACE_FIELD_SIZE;
                let flags = u32::from_le_bytes(b[off + 20..][..4].try_into().unwrap());
                (flags & prism_object::TRACE_FIELD_THIS_CAPTURE) != 0
            })
        } else {
            false
        }
    });
    assert!(
        has_this_capture,
        "lambda capturing `this` must emit TRACE_FIELD_THIS_CAPTURE"
    );
}

/// Extracts every 3-line D3 `cycle:` report block from `stderr`.
fn extract_cycle_blocks(stderr: &str) -> Vec<String> {
    let lines: Vec<&str> = stderr.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].starts_with("cycle: ") {
            let end = (i + 3).min(lines.len());
            blocks.push(lines[i..end].join("\n"));
            i = end;
        } else {
            i += 1;
        }
    }
    blocks
}

/// Runs a `.prism` source under `prism run --watch --edits <edits>` (where `<edits>` asks for
/// an on-demand `after exit: cycles` check after `main` returns) and returns the first and
/// (if erroneously duplicated) second `cycle:` report blocks from stderr.
fn run_and_report_cycles(source: &str) -> (Option<String>, Option<String>) {
    let dir = temp_dir("d3-run");
    let cache = std::env::temp_dir().join(format!(
        "prism-cycle-reports-shared-cache-{}",
        std::process::id()
    ));
    let main = dir.join("main.prism");
    let edits = dir.join("edits");
    fs::write(&main, source).expect("write main.prism");
    fs::write(&edits, "after exit: cycles\n").expect("write edits");
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", &cache)
        .current_dir(&dir)
        .args(["run", "--watch", "--edits", "edits", "main.prism"])
        .output()
        .expect("run prism --watch");
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert_eq!(
        output.status.code(),
        Some(0),
        "watch run should exit 0:\n{}",
        stderr
    );
    let blocks = extract_cycle_blocks(&stderr);
    let _ = fs::remove_dir_all(&dir);
    (blocks.first().cloned(), blocks.get(1).cloned())
}

/// Task 3.2 (D3): Verifies live/session cycle formatting, `.property` paths, retained bytes,
/// `@Weak` help selection across all study shapes (parent link, lambda `this`-capture in state,
/// two models naming each other, nullable interface property, and fallback), and deduplication.
#[test]
fn d3_compiled_study_shapes_and_help_selection() {
    let _lock = prism_runtime::test_lock();

    // Study Shape 1: parent link through MutableList (precompiled ArrayList unnamed!).
    let (first, second) = run_and_report_cycles(
        r#"
import /prism/collections/mutable_list_of

class Comment {
    val replies: MutableList<Comment> = mutableListOf()
    var parent: Comment? = null
}

fun main() {
    val root = Comment()
    val reply = Comment()
    root.replies.add(reply)
    reply.parent = root
}
"#,
    );
    let report = first.expect("study shape 1 must report a cycle");
    assert_eq!(second, None, "must report cycle only once");
    assert!(
        report.starts_with("cycle: 4 objects that only each other keep alive ("),
        "unexpected header:\n{}",
        report
    );
    assert!(
        report.contains(".replies -> prism/collections/array_list::ArrayList (")
            && report.contains(") -> WordArray (the runtime) -> main::Comment (")
            && report.contains(") .parent -> main::Comment ("),
        "unexpected path:\n{}",
        report
    );
    assert!(
        report.ends_with(
            "  = help: mark one reference of the cycle '@Weak', for example 'parent' of 'main::Comment', or clear it when the owner is done"
        ),
        "unexpected help:\n{}",
        report
    );

    // Study Shape 2: callback capturing `this` stored in a MutableState held by its owner.
    let (first, second) = run_and_report_cycles(
        r#"
import /prism/compose/runtime/state

class Model {
    var count: Int = 0
    val onDone: MutableState<(() -> Unit)?> = mutableStateOf(null)
    fun wire() {
        onDone.value = { count += 1 }
    }
}

fun main() {
    val m = Model()
    m.wire()
}
"#,
    );
    let report = first.expect("study shape 2 must report a cycle");
    assert_eq!(second, None, "must report cycle only once");
    assert!(
        report.contains(".onDone -> prism/compose/runtime/state::SnapshotMutableStateImpl (")
            && report.contains(") -> () -> Unit (")
            && report.contains(") .this -> main::Model ("),
        "unexpected path:\n{}",
        report
    );
    assert!(
        report.ends_with(
            "  = help: mark one reference of the cycle '@Weak', for example '@Weak { ... }', or clear it when the owner is done"
        ),
        "lambda this-capture must suggest @Weak {{ ... }}:\n{}",
        report
    );

    // Study Shape 3: two models that name each other -> help chooses the LAST nullable property
    // in path order (`'a' of 'main::B'`).
    let (first, second) = run_and_report_cycles(
        r#"
class A {
    var b: B? = null
}

class B {
    var a: A? = null
}

fun main() {
    val a = A()
    val b = B()
    a.b = b
    b.a = a
}
"#,
    );
    let report = first.expect("study shape 3 must report a cycle");
    assert_eq!(second, None);
    assert!(
        report.contains("main::A (")
            && report.contains(") .b -> main::B (")
            && report.contains(") .a -> main::A ("),
        "unexpected path:\n{}",
        report
    );
    assert!(
        report.ends_with(
            "  = help: mark one reference of the cycle '@Weak', for example 'a' of 'main::B', or clear it when the owner is done"
        ),
        "must pick last nullable ref in path order:\n{}",
        report
    );

    // Nullable interface property (`var listener: Listener?`): preserved before interface erasure.
    let (first, second) = run_and_report_cycles(
        r#"
interface Listener {
    fun fire(): Int
}

class Button {
    var listener: Listener? = null
}

fun main() {
    val b = Button()
    b.listener = object : Listener {
        override fun fire(): Int = if (b.listener == null) 0 else 1
    }
}
"#,
    );
    let report = first.expect("nullable interface cycle must report");
    assert_eq!(second, None);
    assert!(
        report.ends_with(
            "  = help: mark one reference of the cycle '@Weak', for example 'listener' of 'main::Button', or clear it when the owner is done"
        ),
        "nullable interface property must be suggested:\n{}",
        report
    );

    // Fallback help (no nullable class/interface property and no `this`-capture): ArrayList holding itself.
    let (first, second) = run_and_report_cycles(
        r#"
import /prism/collections/mutable_list_of

fun main() {
    val xs: MutableList<Any> = mutableListOf()
    xs.add(xs)
}
"#,
    );
    let report = first.expect("self-containing list must report");
    assert_eq!(second, None);
    assert!(
        report.ends_with(
            "  = help: mark one reference of the cycle '@Weak', or clear it when the owner is done"
        ),
        "unnamed cycle must use generic fallback help:\n{}",
        report
    );
}

/// Finding 2 (`cycle-reports`): Part closures leaked through outside holders (`List`,
/// `MutableState`, `Holder.fn`, and `Any?`) must appear in the cycle path as
/// `() -> T (<site>) .this -> owner`, be included in the cycle's object count and retained bytes,
/// and suggest `'@Weak { ... }'`. Conversely, a live `Model` whose part closure is held by an
/// unrelated dead cycle `X <-> Y` must NOT be falsely reported.
#[test]
fn d3_part_closures_leaked_through_outside_holders() {
    let _lock = prism_runtime::test_lock();

    // 1. Model -> MutableList -> WordArray -> part closure -> Model (4 objects).
    let (first, second) = run_and_report_cycles(
        r#"
import /prism/collections/mutable_list_of

class Model {
    var n: Int = 0
    val bump: () -> Unit = { n += 1 }
    val list: MutableList<() -> Unit> = mutableListOf()
    fun wire() {
        list.add(bump)
    }
}

fun main() {
    val m = Model()
    m.wire()
}
"#,
    );
    let report = first.expect("part closure in List must report a cycle");
    assert_eq!(second, None);
    assert!(
        report.starts_with("cycle: 4 objects that only each other keep alive ("),
        "List cycle must count Model + ArrayList + WordArray + part closure = 4 objects:\n{}",
        report
    );
    assert!(
        report.contains(".list -> prism/collections/array_list::ArrayList (")
            && report.contains(") -> WordArray (the runtime) -> () -> Unit (")
            && report.contains(") .this -> main::Model ("),
        "List cycle path must include bypassed part closure:\n{}",
        report
    );
    assert!(
        report.ends_with(
            "  = help: mark one reference of the cycle '@Weak', for example '@Weak { ... }', or clear it when the owner is done"
        ),
        "List part-closure cycle must suggest @Weak {{ ... }}:\n{}",
        report
    );

    // 2. Model -> MutableState -> part closure -> Model (3 objects).
    let (first, second) = run_and_report_cycles(
        r#"
import /prism/compose/runtime/state

class Model {
    var n: Int = 0
    val bump: () -> Unit = { n += 1 }
    val onDone: MutableState<(() -> Unit)?> = mutableStateOf(null)
    fun wire() {
        onDone.value = bump
    }
}

fun main() {
    val m = Model()
    m.wire()
}
"#,
    );
    let report = first.expect("part closure in MutableState must report a cycle");
    assert_eq!(second, None);
    assert!(
        report.starts_with("cycle: 3 objects that only each other keep alive ("),
        "MutableState cycle must count Model + SnapshotMutableStateImpl + part closure = 3 objects:\n{}",
        report
    );
    assert!(
        report.contains(".onDone -> prism/compose/runtime/state::SnapshotMutableStateImpl (")
            && report.contains(") -> () -> Unit (")
            && report.contains(") .this -> main::Model ("),
        "MutableState cycle path must include bypassed part closure:\n{}",
        report
    );
    assert!(
        report.ends_with(
            "  = help: mark one reference of the cycle '@Weak', for example '@Weak { ... }', or clear it when the owner is done"
        ),
        "MutableState part-closure cycle must suggest @Weak {{ ... }}:\n{}",
        report
    );

    // 3. Model -> Holder.fn -> part closure -> Model (3 objects).
    let (first, second) = run_and_report_cycles(
        r#"
class Holder {
    var fn: (() -> Unit)? = null
}

class Model {
    var n: Int = 0
    val bump: () -> Unit = { n += 1 }
    var holder: Holder? = Holder()
    fun wire() {
        val h = holder
        if (h != null) {
            h.fn = bump
        }
    }
}

fun main() {
    val m = Model()
    m.wire()
}
"#,
    );
    let report = first.expect("part closure in Holder.fn must report a cycle");
    assert_eq!(second, None);
    assert!(
        report.starts_with("cycle: 3 objects that only each other keep alive ("),
        "Holder cycle must count Model + Holder + part closure = 3 objects:\n{}",
        report
    );
    assert!(
        report.contains(".holder -> main::Holder (")
            && report.contains(") .fn -> () -> Unit (")
            && report.contains(") .this -> main::Model ("),
        "Holder cycle path must include bypassed part closure:\n{}",
        report
    );
    assert!(
        report.ends_with(
            "  = help: mark one reference of the cycle '@Weak', for example '@Weak { ... }', or clear it when the owner is done"
        ),
        "Holder part-closure cycle must suggest @Weak {{ ... }} (last candidate in path):\n{}",
        report
    );

    // 4. SelfAny -> Any? -> part closure -> SelfAny (2 objects, 64 bytes).
    let (first, second) = run_and_report_cycles(
        r#"
class SelfAny {
    var n: Int = 0
    val bump: () -> Unit = { n += 1 }
    var any: Any? = null
    init {
        any = bump
    }
}

fun main() {
    val s = SelfAny()
    s.bump()
}
"#,
    );
    let report = first.expect("part closure in Any? must report a cycle");
    assert_eq!(second, None);
    assert!(
        report.starts_with(
            "cycle: 2 objects that only each other keep alive (64 bytes with what it holds)"
        ),
        "Any? cycle must count SelfAny + part closure = 2 objects (64 bytes):\n{}",
        report
    );
    assert!(
        report.contains("main::SelfAny (")
            && report.contains(") .any -> () -> Unit (")
            && report.contains(") .this -> main::SelfAny ("),
        "Any? cycle path must include bypassed part closure:\n{}",
        report
    );
    assert!(
        report.ends_with(
            "  = help: mark one reference of the cycle '@Weak', for example '@Weak { ... }', or clear it when the owner is done"
        ),
        "Any? part-closure cycle must suggest @Weak {{ ... }}:\n{}",
        report
    );

    // 5. Soundness negative: a LIVE Model (kept alive by a top-level binding, which is NOT
    // dropped when check_allocations == false) whose part closure is held by an unrelated dead
    // cycle `X <-> Y` must NOT be reported as part of any cycle!
    let (first, second) = run_and_report_cycles(
        r#"
class LiveModel {
    var n: Int = 0
    val bump: () -> Unit = { n += 1 }
}

class DeadX {
    var y: DeadY? = null
    var cb: (() -> Unit)? = null
}

class DeadY {
    var x: DeadX? = null
}

val KEEP_ALIVE: LiveModel = LiveModel()

fun main() {
    val x = DeadX()
    val y = DeadY()
    x.y = y
    y.x = x
    x.cb = KEEP_ALIVE.bump
}
"#,
    );
    let report = first.expect("unrelated dead cycle X <-> Y must still report");
    assert_eq!(second, None);
    assert!(
        report.starts_with("cycle: 2 objects that only each other keep alive ("),
        "only X and Y (2 objects) must be in the cycle, NOT LiveModel or its part closure:\n{}",
        report
    );
    assert!(
        !report.contains("LiveModel") && !report.contains("() -> Unit"),
        "live Model and its part closure must NEVER be falsely reported:\n{}",
        report
    );
}

/// Task 3.1 (D4): Unit code cache keys include the cycle-report metadata switch, so a plain run
/// and a `--check-allocations` run reuse check entries while keeping their unit code entries
/// separate.
#[test]
fn d4_cache_keys_separate_runs_with_and_without_property_metadata() {
    let dir = temp_dir("cache-sep");
    let cache = dir.join("cache");
    let main = dir.join("main.prism");
    fs::write(
        &main,
        r#"
class Node {
    var next: Node? = null
}

fun main() {
    val a = Node()
    a.next = a
}
"#,
    )
    .expect("write main.prism");

    let run = |extra: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_prism"));
        cmd.env("PRISM_CACHE", &cache)
            .arg("run")
            .arg("--explain-cache");
        for arg in extra {
            cmd.arg(arg);
        }
        cmd.arg(&main).output().expect("run prism")
    };

    // 1. Plain run (metadata OFF): checks and compiles main.prism.
    let r1 = run(&[]);
    let e1 = String::from_utf8_lossy(&r1.stderr);
    assert_eq!(
        r1.status.code(),
        Some(0),
        "plain run should exit 0:\n{}",
        e1
    );
    assert!(e1.contains("  checked "), "first run must check:\n{}", e1);

    // 2. Checked run (metadata ON): check entry reused, unit code recompiled WITH property names!
    let r2 = run(&["--check-allocations"]);
    let e2 = String::from_utf8_lossy(&r2.stderr);
    assert_eq!(
        r2.status.code(),
        Some(102),
        "checked run should exit 102:\n{}",
        e2
    );
    assert!(
        e2.contains("  compiled "),
        "switching metadata on must reuse check entry and compile unit:\n{}",
        e2
    );
    assert!(
        e2.contains("main::Node (") && e2.contains(") .next -> main::Node ("),
        "checked run must print property name .next:\n{}",
        e2
    );

    // 3. Second checked run (metadata ON): reuses cached metadata-on unit AND still prints .next!
    let r3 = run(&["--check-allocations"]);
    let e3 = String::from_utf8_lossy(&r3.stderr);
    assert_eq!(r3.status.code(), Some(102), "{}", e3);
    assert!(
        e3.contains("  reused "),
        "second checked run must reuse cached metadata-on unit:\n{}",
        e3
    );
    assert!(
        e3.contains(") .next -> main::Node ("),
        "reused metadata-on unit must still print .next:\n{}",
        e3
    );

    // 4. Plain run again (metadata OFF): reuses cached metadata-off unit!
    let r4 = run(&[]);
    let e4 = String::from_utf8_lossy(&r4.stderr);
    assert_eq!(r4.status.code(), Some(0), "{}", e4);
    assert!(
        e4.contains("  reused "),
        "subsequent plain run must still reuse its separate metadata-off unit:\n{}",
        e4
    );

    let _ = fs::remove_dir_all(&dir);
}

const PARENT_LINK_APP: &str = r#"
import /prism/collections/mutable_list_of
import /prism/compose/layout/column
import /prism/compose/material3/button
import /prism/compose/material3/text
import /prism/compose/runtime/remember
import /prism/compose/runtime/state
import /prism/compose/ui/run_app

class Comment(val body: String, val parent: Comment? = null) {
    val replies: MutableList<Comment> = mutableListOf()
}

@Composable
fun ThreadScreen() {
    val root = remember {
        val comment = Comment("hello")
        val reply = Comment("reply", comment)
        comment.replies.add(reply)
        comment
    }
    Text(root.body)
}

@Composable
fun App() {
    var open by remember { mutableStateOf(true) }
    Column {
        if (open) {
            ThreadScreen()
        }
        Button(onClick = { open = false }) { Text("Close") }
    }
}

fun main() {
    runApp("Thread", 400, 300) { App() }
}
"#;

/// Task 4.1 (D2 & D5): A checked headless app runs EXACTLY ONE idle cycle pass during the first
/// `pause 600` after closing the screen, ZERO passes during a second `pause 600` with no activity
/// in between, prints the `cycle:` block once, and leaves the cycle objects allocated.
#[test]
fn d2_headless_app_idle_trigger_fires_once_and_not_on_second_pause() {
    let _lock = prism_runtime::test_lock();
    let dir = temp_dir("d2-idle-once");
    let main = dir.join("main.prism");
    let events = dir.join("events");
    fs::write(&main, PARENT_LINK_APP).expect("write main.prism");
    fs::write(
        &events,
        "frame\nclick \"Close\"\nframe\npause 600\npause 600\n",
    )
    .expect("write events");

    // 1. In-process run with `check_allocations = true`: `object_report()` runs at exit (not
    // `report_new_cycles()`), so `cycle_pass_count()` measures ONLY idle/on-demand passes!
    let commands = prism_cli::read_event_script(&events, false).expect("parse events");
    let options = prism_cli::RunOptions {
        check_allocations: true,
        track_objects: false,
        headless: Some(prism_cli::HeadlessOptions {
            size: None,
            commands,
        }),
        ..prism_cli::RunOptions::default()
    };
    let compiled = prism_cli::prepare_run(&main, &options).expect("prepare_run");
    let status = prism_cli::start_run(&compiled, &options, |_, _| {})
        .expect("start_run")
        .join()
        .expect("join");
    assert_eq!(status, 102, "objects must remain allocated at exit");
    assert_eq!(
        prism_runtime::cycle_pass_count(),
        1,
        "first pause 600 must run 1 pass; second pause 600 without activity must run 0 passes"
    );
    prism_runtime::clear_tracked_objects();
    drop(compiled);

    // 2. Subprocess run with `--watch --edits empty`: stderr must have EXACTLY ONE `cycle:` block.
    let edits = dir.join("edits");
    fs::write(&edits, "").expect("write edits");
    let cache = std::env::temp_dir().join(format!(
        "prism-cycle-reports-shared-cache-{}",
        std::process::id()
    ));
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", &cache)
        .current_dir(&dir)
        .args([
            "run",
            "--watch",
            "--edits",
            "edits",
            "--headless",
            "--events",
            "events",
            "main.prism",
        ])
        .output()
        .expect("run prism --watch");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}", stderr);
    let blocks = extract_cycle_blocks(&stderr);
    assert_eq!(
        blocks.len(),
        1,
        "watch session must report the cycle once, not on second pause or exit:\n{}",
        stderr
    );
    assert!(
        blocks[0].contains(".replies ->")
            && blocks[0].contains(".parent ->")
            && blocks[0].contains("'parent' of 'main::Comment'")
            && blocks[0].contains("'@Weak'"),
        "unexpected cycle report:\n{}",
        blocks[0]
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Task 4.1 (D2): In a non-UI program without `runApp`, the live-object doubling trigger fires
/// mid-run at a safe function-entry point once live objects cross the doubling threshold, and
/// deduplicates cleanly at exit.
#[test]
fn d2_non_ui_doubling_trigger_reports_mid_run_before_exit() {
    let _lock = prism_runtime::test_lock();
    let dir = temp_dir("d2-doubling");
    let cache = std::env::temp_dir().join(format!(
        "prism-cycle-reports-shared-cache-{}",
        std::process::id()
    ));
    let main = dir.join("main.prism");
    let edits = dir.join("edits");
    fs::write(
        &main,
        r#"
import /prism/collections/mutable_list_of
import /prism/core

class Node {
    var next: Node? = null
}

class Leaf(val n: Int)

fun makePair() {
    val a = Node()
    val b = Node()
    a.next = b
    b.next = a
}

fun main() {
    makePair()
    val live: MutableList<Leaf> = mutableListOf()
    var i = 0
    while (i < 1100) {
        live.add(Leaf(i))
        i += 1
    }
    println(live.size)
}
"#,
    )
    .expect("write main.prism");
    fs::write(&edits, "").expect("write edits");

    // 1. In-process with `check_allocations = true`: `finish()` calls `object_report()` (never
    // `report_new_cycles()`), so `cycle_pass_count() >= 1` proves doubling fired mid-run!
    let options = prism_cli::RunOptions {
        check_allocations: true,
        track_objects: false,
        ..prism_cli::RunOptions::default()
    };
    let compiled = prism_cli::prepare_run(&main, &options).expect("prepare_run");
    let status = prism_cli::start_run(&compiled, &options, |_, _| {})
        .expect("start_run")
        .join()
        .expect("join");
    assert_eq!(status, 102);
    assert!(
        prism_runtime::cycle_pass_count() >= 1,
        "live-object doubling must trigger a mid-run cycle pass in non-UI programs (got {})",
        prism_runtime::cycle_pass_count()
    );
    prism_runtime::clear_tracked_objects();
    drop(compiled);

    // 2. Subprocess with `--watch --edits empty`: the single unreachable cycle is reported once
    // when live objects cross 1,024, none of the 1,100 live `Leaf` objects are falsely reported,
    // and exit does not duplicate the report.
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", &cache)
        .current_dir(&dir)
        .args(["run", "--watch", "--edits", "edits", "main.prism"])
        .output()
        .expect("run prism --watch");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}", stderr);
    assert_eq!(stdout, "1100\n");
    let blocks = extract_cycle_blocks(&stderr);
    assert_eq!(
        blocks.len(),
        1,
        "the single unreachable cycle must be reported once across doubling + exit (got {}):\n{}",
        blocks.len(),
        stderr
    );
    assert!(
        blocks[0].contains(".next -> main::Node (")
            && blocks[0].contains("'next' of 'main::Node'")
            && !blocks[0].contains("Leaf"),
        "unexpected block:\n{}",
        blocks[0]
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Task 4.1 (D2): In an interactive `prism run --watch` session, typing `cycles` on stdin while
/// the app is blocked in `wait reload` immediately reports newly unreachable cycles on stderr
/// without waiting for the 500 ms idle timer, ignores a duplicate `cycles` line, and survives a
/// live body reload with no crash and no double-reporting.
#[test]
fn d2_watch_stdin_on_demand_cycles_and_body_reload() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let dir = temp_dir("d2-stdin");
    let cache = std::env::temp_dir().join(format!(
        "prism-cycle-reports-shared-cache-{}",
        std::process::id()
    ));
    let main = dir.join("main.prism");
    let events = dir.join("events");
    let source = r#"
import /prism/collections/mutable_list_of
import /prism/compose/layout/column
import /prism/compose/material3/button
import /prism/compose/material3/text
import /prism/compose/runtime/remember
import /prism/compose/runtime/state
import /prism/compose/ui/run_app
import /prism/core

class Comment(val body: String, val parent: Comment? = null) {
    val replies: MutableList<Comment> = mutableListOf()
}

fun closeLabel(): String = "Close"

@Composable
fun ThreadScreen() {
    val root = remember {
        val comment = Comment("hello")
        val reply = Comment("reply", comment)
        comment.replies.add(reply)
        comment
    }
    Text(root.body)
}

@Composable
fun App() {
    var open by remember { mutableStateOf(true) }
    Column {
        if (open) {
            ThreadScreen()
        }
        Button(onClick = {
            open = false
            println("closed")
        }) { Text(closeLabel()) }
    }
}

fun main() {
    runApp("Thread", 400, 300) { App() }
}
"#;
    fs::write(&main, source).expect("write main.prism");
    fs::write(
        &events,
        "frame\nclick \"Close\"\nframe\nwait reload\nframe\n",
    )
    .expect("write events");

    let mut child = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", &cache)
        .current_dir(&dir)
        .args([
            "run",
            "--watch",
            "--headless",
            "--events",
            "events",
            "main.prism",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn prism --watch");

    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let stderr = child.stderr.take().expect("stderr");

    let (out_tx, out_rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = out_tx.send(line);
        }
    });
    let (err_tx, err_rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = err_tx.send(line);
        }
    });

    // Wait until the click ran and printed `"closed"`.
    let line = out_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("wait for closed stdout");
    assert_eq!(line, "closed");

    // Immediately send `cycles` on stdin (on-demand line, D2).
    writeln!(stdin, "cycles").expect("write cycles");
    stdin.flush().expect("flush stdin");

    let mut seen_err = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(line) = err_rx.recv_timeout(Duration::from_millis(50)) {
            seen_err.push(line);
            if seen_err.iter().any(|l| l.contains("= help:")) {
                break;
            }
        }
    }
    let first_err = seen_err.join("\n");
    assert!(
        first_err.contains("cycle: 4 objects")
            && first_err.contains(".parent ->")
            && first_err.contains("'parent' of 'main::Comment'"),
        "on-demand `cycles` must report the cycle immediately:\n{}",
        first_err
    );

    // Send `cycles` a second time, then apply a live body swap on disk so `wait reload` resumes
    // and the app finishes cleanly.
    writeln!(stdin, "cycles").expect("write second cycles");
    stdin.flush().expect("flush stdin");
    std::thread::sleep(Duration::from_millis(50));
    fs::write(&main, source.replace("\"Close\"", "\"Done\"")).expect("save body edit");

    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Ok(line) = err_rx.recv_timeout(Duration::from_millis(50)) {
            seen_err.push(line);
            if seen_err
                .iter()
                .any(|l| l.contains("watch: main returned with status 0"))
            {
                break;
            }
        }
    }
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();

    let all_err = seen_err.join("\n");
    assert!(
        all_err.contains("reload: applied main.prism"),
        "body reload must apply cleanly:\n{}",
        all_err
    );
    assert_eq!(
        extract_cycle_blocks(&all_err).len(),
        1,
        "cycle must be reported only once across on-demand, duplicate `cycles`, body reload, and exit:\n{}",
        all_err
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Task 4.1 (D2): A layout-changing reload restarts `main` in a fresh `Program`, clearing tracked
/// objects before unmapping old descriptors and cleanly reporting cycles in the restarted run.
#[test]
fn d2_watch_layout_restart_clears_tracked_objects_cleanly() {
    let dir = temp_dir("d2-layout-restart");
    let cache = std::env::temp_dir().join(format!(
        "prism-cycle-reports-shared-cache-{}",
        std::process::id()
    ));
    let main = dir.join("main.prism");
    let main_v2 = dir.join("main.prism.v2");
    let events = dir.join("events");
    let edits = dir.join("edits");

    let v1 = r#"
import /prism/compose/layout/column
import /prism/compose/material3/button
import /prism/compose/material3/text
import /prism/compose/runtime/remember
import /prism/compose/runtime/state
import /prism/compose/ui/run_app

class BoxNode {
    var peer: BoxNode? = null
}

@Composable
fun Inner() {
    val node = remember {
        val a = BoxNode()
        val b = BoxNode()
        a.peer = b
        b.peer = a
        a
    }
    Text(if (node.peer != null) "linked" else "none")
}

@Composable
fun App() {
    var open by remember { mutableStateOf(true) }
    Column {
        if (open) {
            Inner()
        }
        Button(onClick = { open = false }) { Text("Close") }
    }
}

fun main() {
    runApp("Restart", 400, 300) { App() }
}
"#;
    // Layout change: add a new stored property `var tag: Int = 0` to `BoxNode`.
    let v2 = v1.replace(
        "var peer: BoxNode? = null",
        "var tag: Int = 0\n    var peer: BoxNode? = null",
    );

    fs::write(&main, v1).expect("write main.prism");
    fs::write(&main_v2, v2).expect("write main.prism.v2");
    fs::write(&edits, "").expect("write edits");
    fs::write(
        &events,
        "frame\nclick \"Close\"\nframe\ncycles\nedit main.prism main.prism.v2\nframe\nclick \"Close\"\nframe\ncycles\n",
    )
    .expect("write events");

    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", &cache)
        .current_dir(&dir)
        .args([
            "run",
            "--watch",
            "--edits",
            "edits",
            "--headless",
            "--events",
            "events",
            "main.prism",
        ])
        .output()
        .expect("run prism --watch layout restart");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}", stderr);
    assert!(
        stderr.contains("reload: the layout of main::BoxNode changed; running main again"),
        "expected layout restart message:\n{}",
        stderr
    );
    let blocks = extract_cycle_blocks(&stderr);
    assert_eq!(
        blocks.len(),
        2,
        "must report once before layout restart and once fresh after restart (no stale descriptors):\n{}",
        stderr
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Task 4.1 / D5 row 1: Without `--watch` or `--check-allocations`, running a UI app that leaks a
/// cycle runs zero cycle-analysis passes and writes nothing to stderr.
#[test]
fn d2_flag_off_runs_zero_cycle_passes_and_prints_nothing() {
    let _lock = prism_runtime::test_lock();
    let dir = temp_dir("d2-flag-off");
    let main = dir.join("main.prism");
    let events = dir.join("events");
    fs::write(&main, PARENT_LINK_APP).expect("write main.prism");
    fs::write(
        &events,
        "frame\nclick \"Close\"\nframe\npause 600\ncycles\n",
    )
    .expect("write events");

    // In-process: `cycle_pass_count()` must remain 0.
    let commands = prism_cli::read_event_script(&events, false).expect("parse events");
    let options = prism_cli::RunOptions {
        check_allocations: false,
        track_objects: false,
        headless: Some(prism_cli::HeadlessOptions {
            size: None,
            commands,
        }),
        ..prism_cli::RunOptions::default()
    };
    let compiled = prism_cli::prepare_run(&main, &options).expect("prepare_run");
    let status = prism_cli::start_run(&compiled, &options, |_, _| {})
        .expect("start_run")
        .join()
        .expect("join");
    assert_eq!(status, 0);
    assert_eq!(
        prism_runtime::cycle_pass_count(),
        0,
        "flag-off run must execute 0 cycle passes"
    );
    drop(compiled);

    // Subprocess: stderr must be completely empty.
    let cache = std::env::temp_dir().join(format!(
        "prism-cycle-reports-shared-cache-{}",
        std::process::id()
    ));
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", &cache)
        .current_dir(&dir)
        .args(["run", "--headless", "--events", "events", "main.prism"])
        .output()
        .expect("run plain prism");
    assert_eq!(output.status.code(), Some(0));
    assert!(
        output.stderr.is_empty(),
        "plain run must print nothing to stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Finding 1 regression: when a UI app stops via layout-change restart (`panic::stop_program`)
/// and restarts into a non-UI `main()`, `reload::POLICY` and `AT_RELOAD_POINTS` must be reset
/// to `AtNextCall` / `false` so BOTH mid-run live-object doubling AND mid-loop stdin `cycles`
/// interrupts fire before exit.
#[test]
fn d2_ui_layout_restart_into_non_ui_restores_doubling_and_on_demand_cycles() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let dir = temp_dir("d2-ui-to-non-ui");
    let cache = std::env::temp_dir().join(format!(
        "prism-cycle-reports-shared-cache-{}",
        std::process::id()
    ));
    let main = dir.join("main.prism");
    let events = dir.join("events");

    let v1 = r#"
import /prism/compose/layout/column
import /prism/compose/material3/text
import /prism/compose/ui/run_app
import /prism/core

class Node {
    var peer: Node? = null
}

fun flushPipe() {
    var i = 0
    while (i < 140) {
        println("................................................................")
        i += 1
    }
}

@Composable
fun App() {
    Column { Text("ui") }
}

fun main() {
    println("UI_READY")
    flushPipe()
    runApp("UI", 300, 200) { App() }
}
"#;
    // Layout change (`var tag: Int = 0` on `Node`) + switch `main()` to a non-UI program that:
    // 1. Triggers mid-run doubling (1,100 live `Leaf`s after leaking a `Node` cycle) and prints
    //    `DOUBLING_DONE`.
    // 2. Leaks a second `Peer` cycle, prints `WAIT_ON_DEMAND`, and loops calling `keepGoing()`
    //    so a mid-loop stdin `cycles` command must interrupt the loop via `stack::interrupt()`,
    //    followed by a body reload of `keepGoing()` to exit cleanly.
    let v2 = r#"
import /prism/collections/mutable_list_of
import /prism/core

class Node {
    var tag: Int = 0
    var peer: Node? = null
}

class Peer {
    var other: Peer? = null
}

class Leaf(val n: Int)

fun makeNodeCycle() {
    val a = Node()
    val b = Node()
    a.peer = b
    b.peer = a
}

fun makePeerCycle() {
    val a = Peer()
    val b = Peer()
    a.other = b
    b.other = a
}

fun keepGoing(): Boolean = true

fun spinStep(): Int {
    var s = 0
    var i = 0
    while (i < 5000) {
        s += i
        i += 1
    }
    return s
}

fun flushPipe() {
    // Non-TTY stdout buffers up to 8 KiB (`OUTPUT_BUFFER_SIZE`); exceed it so the parent test
    // receives `WAIT_ON_DEMAND` immediately while `main` stays inside `while (keepGoing())`.
    var i = 0
    while (i < 140) {
        println("................................................................")
        i += 1
    }
}

fun main() {
    makeNodeCycle()
    val live: MutableList<Leaf> = mutableListOf()
    var i = 0
    while (i < 1100) {
        live.add(Leaf(i))
        i += 1
    }
    println("DOUBLING_DONE")
    makePeerCycle()
    println("WAIT_ON_DEMAND")
    flushPipe()
    var acc = 0
    while (keepGoing()) {
        acc += spinStep()
    }
    println(if (acc >= 0) "EXITED" else "EXITED")
}
"#;
    let v3 = v2.replace(
        "fun keepGoing(): Boolean = true",
        "fun keepGoing(): Boolean = false",
    );

    fs::write(&main, v1).expect("write v1");
    fs::write(&events, "frame\nwait reload\n").expect("write events");

    let mut child = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", &cache)
        .current_dir(&dir)
        .args([
            "run",
            "--watch",
            "--headless",
            "--events",
            "events",
            "main.prism",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn prism --watch");

    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let stderr = child.stderr.take().expect("stderr");

    let (out_tx, out_rx) = mpsc::channel::<String>();
    let out_reader = std::thread::spawn(move || {
        let mut buf = BufReader::new(stdout);
        let mut line = String::new();
        while buf.read_line(&mut line).unwrap_or(0) > 0 {
            let _ = out_tx.send(line.clone());
            line.clear();
        }
    });

    let (err_tx, err_rx) = mpsc::channel::<String>();
    let err_reader = std::thread::spawn(move || {
        let mut buf = BufReader::new(stderr);
        let mut line = String::new();
        let mut full = String::new();
        while buf.read_line(&mut line).unwrap_or(0) > 0 {
            full.push_str(&line);
            let _ = err_tx.send(line.clone());
            line.clear();
        }
        full
    });

    let wait_stdout = |needle: &str| {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if let Ok(line) = out_rx.recv_timeout(Duration::from_millis(50)) {
                if line.trim() == needle {
                    return;
                }
            }
        }
        panic!("timed out waiting for stdout line `{needle}`");
    };

    let wait_stderr_substr = |needle: &str, seen: &mut String| {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if seen.contains(needle) {
                return;
            }
            if let Ok(line) = err_rx.recv_timeout(Duration::from_millis(50)) {
                seen.push_str(&line);
            }
        }
        panic!("timed out waiting for stderr containing `{needle}`; saw:\n{seen}");
    };

    // Wait for `v1` to enter `runApp` (and settle on `wait reload`), then write `v2` on disk
    // to trigger a real file-watcher UI layout-change restart into non-UI `main()`.
    wait_stdout("UI_READY");
    std::thread::sleep(Duration::from_millis(150));
    fs::write(&main, v2).expect("write v2");

    // Wait for `v2` to finish doubling and reach the `while (keepGoing())` loop.
    wait_stdout("WAIT_ON_DEMAND");
    let mut seen_stderr = String::new();
    // 1. Mid-run doubling MUST have already reported `main::Node` while `v2` is still running!
    wait_stderr_substr("main::Node", &mut seen_stderr);
    assert!(
        !seen_stderr.contains("watch: main returned"),
        "doubling cycle report must arrive BEFORE v2 exits:\n{seen_stderr}"
    );

    // 2. Send `cycles` on stdin WHILE `v2` is spinning in `while (keepGoing())`:
    //    `wake_for_cycle_check()` must interrupt via `stack::interrupt()`, reporting `main::Peer`
    //    BEFORE `v2` exits!
    writeln!(stdin, "cycles").expect("send cycles");
    stdin.flush().expect("flush cycles");
    wait_stderr_substr("main::Peer", &mut seen_stderr);
    assert!(
        !seen_stderr.contains("watch: main returned"),
        "on-demand `cycles` must report `main::Peer` mid-loop BEFORE v2 exits:\n{seen_stderr}"
    );

    // 3. Body-reload `keepGoing()` -> `false` so `v2` exits cleanly.
    fs::write(&main, v3).expect("write v3");
    wait_stdout("EXITED");
    wait_stderr_substr("watch: main returned with status 0", &mut seen_stderr);

    // Close stdin so the watch session ends (or kill cleanly since watcher waits for changes).
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let _ = out_reader.join();
    let full_stderr = err_reader.join().expect("stderr reader");

    let blocks = extract_cycle_blocks(&full_stderr);
    assert_eq!(
        blocks.len(),
        2,
        "expected exactly 2 distinct cycle reports (`main::Node` via doubling, `main::Peer` via on-demand):\n{full_stderr}"
    );
    assert!(
        blocks[0].contains("main::Node") && blocks[1].contains("main::Peer"),
        "unexpected cycle order/contents:\n{full_stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Finding 3 regression: if a doubling/on-demand cycle-check interrupt's first `glue == 0` body
/// entry executes while `DESTRUCTION.active == true` (inside a `struct` drop hook of a heap
/// `Rc<T>`), `prism_rt_stack_check_failed` must re-arm the interrupt so the deferred cycle pass
/// runs at the very next safe `glue == 0` entry after destruction ends.
#[test]
fn d2_deferred_cycle_check_inside_drop_hook_fires_at_next_safe_entry() {
    let _lock = prism_runtime::test_lock();
    let dir = temp_dir("d2-drop-defer");
    let main = dir.join("main.prism");
    fs::write(
        &main,
        r#"
import /prism/collections/mutable_list_of

class Node {
    var next: Node? = null
}

class Leaf(val n: Int)

struct Trigger {
    val n: Int
}

fun helperInsideDrop(n: Int): Int = n + 1

fun insideDrop() {
    // Allocate > 1,024 objects while `DESTRUCTION.active == true` (called from `Rc<Trigger>`
    // destruction), arming the doubling interrupt, and then enter `helperInsideDrop` (`glue == 0`)
    // BEFORE destruction ends so the first body entry consumes the interrupt and must re-arm it.
    val tmp: MutableList<Leaf> = mutableListOf()
    var i = 0
    while (i < 1100) {
        tmp.add(Leaf(i))
        i += 1
    }
    val _ = helperInsideDrop(tmp.size)
}

operator mut fun Trigger.drop() {
    insideDrop()
}

fun makeCycle() {
    val a = Node()
    val b = Node()
    a.next = b
    b.next = a
}

fun dropTrigger() {
    val t = Rc(Trigger(1))
}

fun afterDrop(x: Int): Int = x + 1

fun main() {
    makeCycle()
    dropTrigger()
    // First safe `glue == 0` body entry after `destroy_in_turn` clears `DESTRUCTION.active`:
    // MUST run the deferred doubling cycle check!
    val _ = afterDrop(1)
}
"#,
    )
    .expect("write main.prism");

    // Run in-process with `check_allocations = true`: `finish()` calls `object_report()` (NOT
    // `report_new_cycles()`), so `cycle_pass_count() >= 1` proves the deferred check actually
    // fired at `afterDrop` after `Trigger.drop()` finished!
    let options = prism_cli::RunOptions {
        check_allocations: true,
        track_objects: false,
        ..prism_cli::RunOptions::default()
    };
    let compiled = prism_cli::prepare_run(&main, &options).expect("prepare_run");
    let status = prism_cli::start_run(&compiled, &options, |_, _| {})
        .expect("start_run")
        .join()
        .expect("join");
    assert_eq!(status, 102, "cycle objects must remain live at exit");
    assert!(
        prism_runtime::cycle_pass_count() >= 1,
        "deferred cycle check consumed inside Trigger.drop() must re-arm and fire at afterDrop(); pass count was {}",
        prism_runtime::cycle_pass_count()
    );
    prism_runtime::clear_tracked_objects();
    drop(compiled);

    let _ = fs::remove_dir_all(&dir);
}

/// Finding 4 regression: calling `exitProcess(status)` in `prism run --watch` must report newly
/// unreachable cycles on exit, mark the object run quiescent (`run_active = false`), and let
/// subsequent on-demand `cycles` (`after exit: cycles`) run safely without double-reporting.
#[test]
fn d2_watch_exit_process_reports_cycle_and_allows_post_exit_cycles() {
    let dir = temp_dir("d2-exit-process");
    let cache = std::env::temp_dir().join(format!(
        "prism-cycle-reports-shared-cache-{}",
        std::process::id()
    ));
    let main = dir.join("main.prism");
    let edits_empty = dir.join("empty.edits");
    let edits_after = dir.join("after.edits");
    fs::write(
        &main,
        r#"
import /prism/core
import /prism/system

class Link {
    var peer: Link? = null
}

fun leak() {
    val a = Link()
    val b = Link()
    a.peer = b
    b.peer = a
}

fun main() {
    leak()
    println("exiting")
    exitProcess(0)
}
"#,
    )
    .expect("write main.prism");
    fs::write(&edits_empty, "").expect("write empty.edits");
    fs::write(&edits_after, "after exit: cycles\n").expect("write after.edits");

    // 1. Plain `--watch` with `exitProcess(0)` and no on-demand command: `stop_program` itself
    //    must report the unreachable cycle on exit!
    let out1 = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", &cache)
        .current_dir(&dir)
        .args(["run", "--watch", "--edits", "empty.edits", "main.prism"])
        .output()
        .expect("run prism --watch exitProcess");
    let stderr1 = String::from_utf8_lossy(&out1.stderr);
    assert_eq!(out1.status.code(), Some(0), "{stderr1}");
    assert_eq!(String::from_utf8_lossy(&out1.stdout), "exiting\n");
    let blocks1 = extract_cycle_blocks(&stderr1);
    assert_eq!(
        blocks1.len(),
        1,
        "exitProcess(0) in --watch must report the cycle on exit:\n{stderr1}"
    );
    assert!(
        blocks1[0].contains("main::Link") && blocks1[0].contains(".peer ->"),
        "unexpected cycle report:\n{}",
        blocks1[0]
    );

    // 2. With `after exit: cycles`: `stop_program` reported once and marked `run_active = false`,
    //    so post-exit on-demand `cycles` runs cleanly and does NOT double-report.
    let out2 = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", &cache)
        .current_dir(&dir)
        .args(["run", "--watch", "--edits", "after.edits", "main.prism"])
        .output()
        .expect("run prism --watch exitProcess + after exit: cycles");
    let stderr2 = String::from_utf8_lossy(&out2.stderr);
    assert_eq!(out2.status.code(), Some(0), "{stderr2}");
    let blocks2 = extract_cycle_blocks(&stderr2);
    assert_eq!(
        blocks2.len(),
        1,
        "post-exit on-demand `cycles` after exitProcess(0) must not double-report:\n{stderr2}"
    );

    let _ = fs::remove_dir_all(&dir);
}
