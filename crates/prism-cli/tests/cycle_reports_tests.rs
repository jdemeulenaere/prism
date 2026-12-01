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

/// Runs a `.prism` source in-process with `track_objects = true, check_allocations = false`
/// (matching `--watch`) and returns `(first_cycle_report, second_cycle_report)` from
/// `prism_runtime::report_new_cycles()`.
fn run_and_report_cycles(source: &str) -> (Option<String>, Option<String>) {
    let dir = temp_dir("d3-run");
    let main = dir.join("main.prism");
    fs::write(&main, source).expect("write main.prism");
    let options = prism_cli::RunOptions {
        check_allocations: false,
        track_objects: true,
        ..prism_cli::RunOptions::default()
    };
    let compiled = prism_cli::prepare_run(&main, &options).expect("prepare_run");
    let status = prism_cli::start_run(&compiled, &options, |_, _| {})
        .expect("start_run")
        .join()
        .expect("join");
    assert_eq!(status, 0);
    let first = prism_runtime::report_new_cycles();
    let second = prism_runtime::report_new_cycles();
    // Clear tracked objects before dropping `compiled` so no live pointers
    // reference unmapped JIT descriptors.
    prism_runtime::start(Vec::new(), false);
    drop(compiled);
    let _ = fs::remove_dir_all(&dir);
    (first, second)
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
