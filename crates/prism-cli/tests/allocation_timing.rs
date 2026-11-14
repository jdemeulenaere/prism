//! The allocation benchmark (`code-generation`, "Allocation Cost Target"; D7 of
//! `pool-allocator`): the wall time of `prism run` on 10 million boxes allocated and freed, one
//! per iteration of a loop, against the same loop with the value on the stack, for boxes of 32
//! and of 128 bytes; and on 10,000 bursts of 1,000 boxes of 32 bytes held in a list and then
//! freed together, against the same loops holding the values in the list itself. It reports the
//! cost of one allocation and its free, against a target of 6 ns for the 32-byte boxes and of
//! 8 ns for the 128-byte one, whose number also holds the copy of the value into the box.
//!
//! It is ignored by default, since a debug build or a busy machine says nothing about the cost.
//! Run it on a release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test allocation_timing -- --ignored --nocapture
//! ```
//!
//! It reports the median over 10 runs of each program, startup and compilation included, which
//! the difference cancels, and fails on the target only when `PRISM_ASSERT_TIMING=1` is set.

use std::path::Path;
use std::process::Command;
use std::time::Instant;

const RUNS: usize = 10;
const ALLOCATIONS: f64 = 10_000_000.0;

/// The wall time of one `prism run` of `program`, in milliseconds.
fn run_once(root: &Path, program: &str) -> f64 {
    let start = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .args(["run", program])
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(output.status.code(), Some(0), "{}", program);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "10000000\n");
    elapsed
}

/// The median wall time of `program`, in milliseconds, after a warming run.
fn median(root: &Path, program: &str) -> f64 {
    run_once(root, program);
    let mut times: Vec<f64> = (0..RUNS).map(|_| run_once(root, program)).collect();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times[RUNS / 2]
}

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn allocations_and_their_frees() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!("{} build, median of {} runs:", build, RUNS);
    let mut missed = Vec::new();
    for (title, program, baseline, target) in [
        (
            "a box of 32 bytes",
            "box_allocations",
            "box_allocations_baseline",
            6.0,
        ),
        (
            "a box of 128 bytes",
            "large_box_allocations",
            "large_box_allocations_baseline",
            8.0,
        ),
        (
            "bursts of 1,000 boxes of 32 bytes",
            "allocation_bursts",
            "allocation_bursts_baseline",
            6.0,
        ),
    ] {
        let allocating = median(root, &format!("tests/benchmarks/{}.prism", program));
        let without = median(root, &format!("tests/benchmarks/{}.prism", baseline));
        let pair = (allocating - without) * 1_000_000.0 / ALLOCATIONS;
        println!(
            "  {}: {:.1} ms against {:.1} ms without: {:.2} ns for an allocation and its free (target {} ns)",
            title, allocating, without, pair, target
        );
        if pair >= target {
            missed.push(title);
        }
    }
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        assert!(missed.is_empty(), "missed the target: {:?}", missed);
    }
}
