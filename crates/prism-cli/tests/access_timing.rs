//! The field access benchmark (D8 and D11 of `mutable-fields-through-references`): the wall time
//! of `prism run` on 10 million borrows of a guarded field, one per iteration of a 1,000-element
//! loop, against the same loops over a `val` field, which take no access, and on 10 million
//! calls returning a borrow, each bracketed by the depth reads of the accesses its callee may
//! leave held. It reports the cost of one access and of one bracket.
//!
//! It is ignored by default, since a debug build or a busy machine says nothing about the cost.
//! Run it on a release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test access_timing -- --ignored --nocapture
//! ```
//!
//! It reports the median over 10 runs of each program, startup and compilation included, which
//! the difference cancels.

use std::path::Path;
use std::process::Command;
use std::time::Instant;

const RUNS: usize = 10;
const BORROWS: f64 = 10_000_000.0;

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
    assert_eq!(String::from_utf8_lossy(&output.stdout), "4995000000\n");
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
fn guarded_borrows_in_a_loop() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let guarded = median(root, "tests/benchmarks/guarded_borrows.prism");
    let unguarded = median(root, "tests/benchmarks/unguarded_borrows.prism");
    let returned = median(root, "tests/benchmarks/returned_borrows.prism");
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "{} build, median of {} runs: guarded {:.1} ms, unguarded {:.1} ms, returned borrows {:.1} ms",
        build, RUNS, guarded, unguarded, returned
    );
    println!(
        "  one access (begin and end): {:.2} ns; one returned borrow, bracket included: {:.2} ns",
        (guarded - unguarded) * 1_000_000.0 / BORROWS,
        (returned - unguarded) * 1_000_000.0 / BORROWS
    );
}
