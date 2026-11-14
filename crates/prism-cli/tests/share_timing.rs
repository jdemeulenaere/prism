//! The share benchmark (D5 and D7 of `shared-references`; D6 and D7 of `object-headers`): the
//! wall time of `prism run` on 10 million shares taken and dropped, one per iteration of a
//! loop, against the same loop reading through a borrow of the share; on 10 million shares
//! constructed and dropped, against that same loop; and on 10 million owning closures that take
//! a share of what they read, against the same closures copying an `Int`. It reports the cost
//! of one share (an increment in place, and a release through the runtime), of one object made
//! and destroyed (allocated with its header, released and destroyed through its descriptor),
//! and of one closure's share.
//!
//! It is ignored by default, since a debug build or a busy machine says nothing about the cost.
//! Run it on a release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test share_timing -- --ignored --nocapture
//! ```
//!
//! It reports the median over 10 runs of each program, startup and compilation included, which
//! the difference cancels.

use std::path::Path;
use std::process::Command;
use std::time::Instant;

const RUNS: usize = 10;
const ITERATIONS: f64 = 10_000_000.0;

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
fn shares_taken_and_dropped() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let shares = median(root, "tests/benchmarks/shares.prism");
    let borrows = median(root, "tests/benchmarks/share_borrows.prism");
    let lifetimes = median(root, "tests/benchmarks/share_lifetimes.prism");
    let share_captures = median(root, "tests/benchmarks/share_captures.prism");
    let copy_captures = median(root, "tests/benchmarks/copy_captures.prism");
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "{} build, median of {} runs: shares {:.1} ms, borrows {:.1} ms, shares constructed {:.1} ms, closures sharing {:.1} ms, closures copying {:.1} ms",
        build, RUNS, shares, borrows, lifetimes, share_captures, copy_captures
    );
    println!(
        "  one share (clone and drop): {:.2} ns; one object (construct and drop): {:.2} ns; one closure's share: {:.2} ns",
        (shares - borrows) * 1_000_000.0 / ITERATIONS,
        (lifetimes - borrows) * 1_000_000.0 / ITERATIONS,
        (share_captures - copy_captures) * 1_000_000.0 / ITERATIONS
    );
}
