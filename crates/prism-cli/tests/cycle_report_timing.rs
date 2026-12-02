//! Benchmarks for `cycle-reports` (D5).
//!
//! Run on a release build:
//! ```text
//! cargo test --release -p prism-cli --test cycle_report_timing watch_registry_overhead -- --ignored --exact --nocapture
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// Parses `frame instructions median <n>, p90 ..., p99 ..., max <m>` from stderr.
fn parse_frame_instructions(stderr: &str) -> (u64, u64) {
    for line in stderr.lines() {
        let Some(rest) = line.strip_prefix("frame stats: frame instructions median ") else {
            continue;
        };
        let parts: Vec<&str> = rest.split(", ").collect();
        let median: u64 = parts[0].trim().parse().expect("median instructions");
        let max: u64 = parts[3]
            .strip_prefix("max ")
            .expect("max prefix")
            .trim()
            .parse()
            .expect("max instructions");
        return (median, max);
    }
    panic!("no `frame instructions` line in stderr:\n{}", stderr);
}

fn median_u64(mut values: Vec<u64>) -> u64 {
    values.sort_unstable();
    values[values.len() / 2]
}

/// Subprocess worker: runs `prism_cli::run_watch` on `PRISM_MEASURE_ENTRY` with or without
/// `track_objects`, WITHOUT enabling `allocation_counter`, so the baseline runs on the real
/// uninstrumented fast path (`INSTRUMENTED = false`).
#[test]
#[ignore]
fn watch_registry_worker() {
    let Ok(entry) = std::env::var("PRISM_MEASURE_ENTRY") else {
        // Subprocess helper invoked by `watch_registry_overhead`; no-op when invoked directly
        // via `cargo test --release -p prism-cli --test cycle_report_timing -- --ignored`.
        return;
    };
    let entry = PathBuf::from(entry);
    let events_path = PathBuf::from(std::env::var("PRISM_MEASURE_EVENTS").expect("events"));
    let edits_path = PathBuf::from(std::env::var("PRISM_MEASURE_EDITS").expect("edits"));
    let track = std::env::var("PRISM_MEASURE_TRACK").as_deref() == Ok("1");
    let commands = prism_cli::read_event_script(&events_path, true).expect("parse events");
    let options = prism_cli::RunOptions {
        frame_stats: true,
        track_objects: track,
        cache: prism_cli::BuildCache::from_environment(),
        headless: Some(prism_cli::HeadlessOptions {
            size: None,
            commands,
        }),
        ..prism_cli::RunOptions::default()
    };
    let status = prism_cli::run_watch(&entry, options, Some(&edits_path));
    assert_eq!(status, 0, "watch session failed with status {}", status);
}

fn run_one(entry: &Path, events: &Path, edits: &Path, cache: &Path, track: bool) -> (u64, u64) {
    let output = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "watch_registry_worker",
            "--nocapture",
        ])
        .env("PRISM_CACHE", cache)
        .env("PRISM_MEASURE_ENTRY", entry)
        .env("PRISM_MEASURE_EVENTS", events)
        .env("PRISM_MEASURE_EDITS", edits)
        .env("PRISM_MEASURE_TRACK", if track { "1" } else { "0" })
        .current_dir(examples())
        .output()
        .expect("spawn worker");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "worker failed (track={}):\n{}",
        track,
        stderr
    );
    parse_frame_instructions(&stderr)
}

/// Task 1.2 / D5: Measures instructions per frame of the todo app in a `--watch` session with
/// and without the live-object registry (`track_objects`).
#[test]
#[ignore]
fn watch_registry_overhead() {
    let dir =
        std::env::temp_dir().join(format!("prism-cycle-registry-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let cache = dir.join("cache");
    std::fs::create_dir_all(&cache).expect("cache dir");
    let edits = dir.join("empty.edits");
    std::fs::write(&edits, "").expect("write edits");

    let cases: Vec<(&str, &str, String)> = vec![
        (
            "todo/large — first frame (~111k objs)",
            "apps/todo/large.prism",
            "frame\n".to_string(),
        ),
        (
            "todo/large — toggle (100 frames)",
            "apps/todo/large.prism",
            "click checkbox 2\nframe\n".repeat(100),
        ),
        (
            "todo/large — typing (100 frames)",
            "apps/todo/large.prism",
            format!(
                "click textfield\nframe\n{}",
                "type \"a\"\nframe\n".repeat(100)
            ),
        ),
        (
            "todo/large — resize (40 frames)",
            "apps/todo/large.prism",
            format!(
                "frame\n{}",
                "resize 801 600\nframe\nresize 800 600\nframe\n".repeat(20)
            ),
        ),
        (
            "todo/large — empty click (50 frames)",
            "apps/todo/large.prism",
            format!("frame\n{}", "click 600 80\nframe\n".repeat(50)),
        ),
        (
            "todo/main — add 20 items",
            "apps/todo/main.prism",
            format!(
                "frame\n{}",
                "click textfield\nframe\ntype \"task\"\nframe\nclick button 1\nframe\n".repeat(20)
            ),
        ),
    ];

    let runs = 5;
    println!("\n=== Task 1.2 / D5: Live-object registry overhead in `--watch` (release, {} interleaved runs) ===", runs);
    println!(
        "{:<40} {:>14} {:>14} {:>10} | {:>14} {:>14} {:>10}",
        "Session", "med off", "med on", "med delta", "max off", "max on", "max delta"
    );

    for (index, (label, entry, script)) in cases.iter().enumerate() {
        let events = dir.join(format!("case-{}.events", index));
        std::fs::write(&events, script).expect("write events");
        let entry_path = examples().join(entry);
        // Warm cache once before measuring.
        let _ = run_one(&entry_path, &events, &edits, &cache, false);

        let mut med_off = Vec::with_capacity(runs);
        let mut med_on = Vec::with_capacity(runs);
        let mut max_off = Vec::with_capacity(runs);
        let mut max_on = Vec::with_capacity(runs);
        for _ in 0..runs {
            let (m0, x0) = run_one(&entry_path, &events, &edits, &cache, false);
            let (m1, x1) = run_one(&entry_path, &events, &edits, &cache, true);
            med_off.push(m0);
            med_on.push(m1);
            max_off.push(x0);
            max_on.push(x1);
        }
        let m0 = median_u64(med_off);
        let m1 = median_u64(med_on);
        let x0 = median_u64(max_off);
        let x1 = median_u64(max_on);
        let med_pct = (m1 as f64 - m0 as f64) / m0 as f64 * 100.0;
        let max_pct = (x1 as f64 - x0 as f64) / x0 as f64 * 100.0;
        println!(
            "{:<40} {:>14} {:>14} {:>+9.3}% | {:>14} {:>14} {:>+9.3}%",
            label, m0, m1, med_pct, x0, x1, max_pct
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// Finding 3 / D5: Measures D1's side-table reachability pass (`report_new_cycles()`) on a
/// 111,000-object live heap (matching the 1,000-item todo app) — both clean (0 cycles) and with
/// a 2-object unreachable cycle — against D5's 50 ns/object bound.
#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn d1_pass_speed_on_111k_objects() {
    use prism_object::{
        TraceField, TraceFieldTable, FIELD_NAMES_FLAG, TRACE_FIELD_NULLABLE_REF, TRACE_SLOT_POINTER,
    };
    use prism_runtime::{
        prism_rt_object_allocate_zeroed, prism_rt_object_release, Location, TypeDescriptor,
    };
    use std::time::Instant;

    #[repr(C)]
    struct TwoFieldTable {
        header: TraceFieldTable,
        fields: [TraceField; 2],
    }
    unsafe impl Sync for TwoFieldTable {}

    #[repr(C)]
    struct NamedDesc {
        descriptor: TypeDescriptor,
        fields_ptr: *const TraceFieldTable,
    }
    unsafe impl Sync for NamedDesc {}

    unsafe extern "C" fn trace_two(
        value: *const u8,
        visit: prism_runtime::VisitFunction,
        context: *mut u8,
    ) {
        let slots = value as *const *mut u8;
        let a = *slots;
        if !a.is_null() {
            visit(context, a);
        }
        let b = *slots.add(1);
        if !b.is_null() {
            visit(context, b);
        }
    }
    unsafe extern "C" fn drop_two(value: *mut u8) {
        let slots = value as *const *mut u8;
        let a = *slots;
        if !a.is_null() {
            prism_rt_object_release(a);
        }
        let b = *slots.add(1);
        if !b.is_null() {
            prism_rt_object_release(b);
        }
    }

    static SITE: Location = Location::new("bench.prism", 10, 5);
    static TABLE: TwoFieldTable = TwoFieldTable {
        header: TraceFieldTable {
            super_table: std::ptr::null(),
            super_trace_slot: std::ptr::null(),
            base_offset: 0,
            field_count: 2,
        },
        fields: [
            TraceField {
                name: b"left".as_ptr(),
                name_length: 4,
                offset: 0,
                flags: TRACE_SLOT_POINTER | TRACE_FIELD_NULLABLE_REF,
                sub_trace: None,
            },
            TraceField {
                name: b"right".as_ptr(),
                name_length: 5,
                offset: 8,
                flags: TRACE_SLOT_POINTER | TRACE_FIELD_NULLABLE_REF,
                sub_trace: None,
            },
        ],
    };
    static NODE_DESC: NamedDesc = NamedDesc {
        descriptor: TypeDescriptor {
            flags: FIELD_NAMES_FLAG,
            drop: Some(drop_two),
            trace: Some(trace_two),
            ..TypeDescriptor::new("bench::Node", 16, 8, [99; 32])
        },
        fields_ptr: &TABLE.header,
    };
    static LEAF_DESC: TypeDescriptor = TypeDescriptor::new("bench::Leaf", 16, 8, [98; 32]);

    const TOTAL_LIVE: usize = 111_000;
    const ROOTS: usize = 1_000;
    const RUNS: usize = 11;
    let assert = std::env::var("PRISM_ASSERT_TIMING").is_ok_and(|v| v == "1");

    let _lock = prism_runtime::test_lock();
    prism_runtime::start_with_tracking(Vec::new(), false, true);

    unsafe {
        // Build 1,000 rooted binary trees totaling 111,000 live objects (~55.5k internal nodes
        // with 2 traced fields + ~55.5k leaves), matching the 1,000-item todo app's heap scale.
        let mut all: Vec<*mut u8> = Vec::with_capacity(TOTAL_LIVE);
        let mut roots: Vec<*mut u8> = Vec::with_capacity(ROOTS);
        let per_tree = TOTAL_LIVE / ROOTS; // 111 objects per tree
        for _ in 0..ROOTS {
            let base = all.len();
            for i in 0..per_tree {
                let is_internal = 2 * i + 1 < per_tree;
                let desc = if is_internal {
                    &NODE_DESC.descriptor
                } else {
                    &LEAF_DESC
                };
                all.push(prism_rt_object_allocate_zeroed(desc, &SITE));
            }
            for i in 0..per_tree {
                let left = 2 * i + 1;
                let right = 2 * i + 2;
                if left < per_tree {
                    *(all[base + i] as *mut *mut u8).add(0) = all[base + left];
                }
                if right < per_tree {
                    *(all[base + i] as *mut *mut u8).add(1) = all[base + right];
                }
            }
            roots.push(all[base]);
        }
        assert_eq!(all.len(), TOTAL_LIVE);

        // Warm once.
        assert_eq!(prism_runtime::report_new_cycles(), None);

        // 1. Clean 111,000-object heap (0 cycles).
        let mut clean_ns = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let start = Instant::now();
            let result = prism_runtime::report_new_cycles();
            let elapsed = start.elapsed().as_nanos() as u64;
            assert_eq!(result, None);
            clean_ns.push(elapsed);
        }
        let clean_med = median_u64(clean_ns);
        let clean_per_obj = clean_med as f64 / TOTAL_LIVE as f64;

        // 2. 111,000 live objects + 1 fresh 2-object cycle per run.
        let mut cycle_ns = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let a = prism_rt_object_allocate_zeroed(&NODE_DESC.descriptor, &SITE);
            let b = prism_rt_object_allocate_zeroed(&NODE_DESC.descriptor, &SITE);
            *(a as *mut *mut u8).add(0) = b;
            *(b as *mut *mut u8).add(0) = a;

            let start = Instant::now();
            let result = prism_runtime::report_new_cycles();
            let elapsed = start.elapsed().as_nanos() as u64;
            let report = result.expect("must detect 2-object cycle");
            assert!(report.contains("cycle: 2 objects"), "{}", report);
            cycle_ns.push(elapsed);

            // Break and free the cycle before the next iteration.
            *(a as *mut *mut u8).add(0) = std::ptr::null_mut();
            prism_rt_object_release(b);
        }
        let cycle_med = median_u64(cycle_ns);
        let cycle_per_obj = cycle_med as f64 / (TOTAL_LIVE + 2) as f64;

        println!(
            "\n=== Finding 3 / D5: D1 pass speed on {} live objects (release, median of {}) ===",
            TOTAL_LIVE, RUNS
        );
        println!(
            "  clean (0 cycles):    {:>7.3} ms ({:>5.1} ns/object, bound 50.0 ns/object)",
            clean_med as f64 / 1e6,
            clean_per_obj
        );
        println!(
            "  with 2-object cycle: {:>7.3} ms ({:>5.1} ns/object, bound 50.0 ns/object)",
            cycle_med as f64 / 1e6,
            cycle_per_obj
        );

        // Release all 1,000 live trees cleanly.
        for root in roots {
            prism_rt_object_release(root);
        }
        prism_runtime::start(Vec::new(), false);

        if assert {
            assert!(
                clean_per_obj <= 50.0,
                "clean D1 pass {:.1} ns/obj exceeds 50.0 ns/obj bound",
                clean_per_obj
            );
            assert!(
                cycle_per_obj <= 50.0,
                "cycle D1 pass {:.1} ns/obj exceeds 50.0 ns/obj bound",
                cycle_per_obj
            );
        }
    }
}
