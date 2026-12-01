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
    let entry = PathBuf::from(std::env::var("PRISM_MEASURE_ENTRY").expect("entry"));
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
