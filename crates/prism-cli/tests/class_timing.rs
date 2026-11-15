//! The class benchmark (D24 of `classes`): the wall time of `prism run` on loops over a class,
//! each against a baseline program that differs by the one thing measured.
//!
//! - a stored property read in the file that declares its class, and from another file,
//!   where its offset is loaded from a cell the load fills (D18);
//! - a `String` property and a property of class type read where their storage is tested for
//!   `null` (D13), against the same field of a struct in an `Rc`, read without a test;
//! - a member call, whose receiver is another reference to the object (D5), against a call
//!   of an extension on a struct, whose receiver is a borrow;
//! - an object of two properties constructed by its constructor and dropped (D12), against
//!   an `Rc` of a struct made in place;
//! - a class value passed down five calls (D3), against a borrow passed down them;
//! - an owning closure taking another reference to the object it reads (D4), against the
//!   same closure copying an `Int`.
//!
//! It is ignored by default, since a debug build or a busy machine says nothing about the cost.
//! Run it on a release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test class_timing -- --ignored --nocapture
//! ```
//!
//! It reports each figure as the difference of the medians of 15 interleaved runs of a
//! program and its baseline, startup and compilation included, which the difference cancels,
//! beside its target. It fails on a figure over its target only with `PRISM_ASSERT_TIMING=1`.

use std::path::Path;
use std::process::Command;
use std::time::Instant;

const RUNS: usize = 15;

/// The wall time of one `prism run` of `program`, in milliseconds, which must print
/// `iterations`.
fn run_once(root: &Path, program: &str, iterations: u64) -> f64 {
    let start = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .args(["run", program])
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}: {}",
        program,
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{}\n", iterations),
        "{}",
        program
    );
    elapsed
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times[times.len() / 2]
}

/// The medians of `program` and of `baseline`, in milliseconds, over runs that alternate
/// between the two, after a warming run of each.
fn medians(root: &Path, program: &str, baseline: &str, iterations: u64) -> (f64, f64) {
    run_once(root, program, iterations);
    run_once(root, baseline, iterations);
    let (mut measured, mut base) = (Vec::new(), Vec::new());
    for _ in 0..RUNS {
        measured.push(run_once(root, program, iterations));
        base.push(run_once(root, baseline, iterations));
    }
    (median(measured), median(base))
}

/// One figure: what it measures, the program and its baseline, the iterations of their
/// loops, and the target in nanoseconds per iteration, if it has one.
struct Figure {
    name: &'static str,
    program: &'static str,
    baseline: &'static str,
    iterations: u64,
    target: Option<f64>,
}

const FIGURES: &[Figure] = &[
    Figure {
        name: "a property of another file's class, over one of this file's (the cell)",
        program: "tests/benchmarks/class_reads_imported/app/main.prism",
        baseline: "tests/benchmarks/class_reads.prism",
        iterations: 50_000_000,
        target: Some(0.4),
    },
    Figure {
        name: "a checked read of a String property, over a struct's field",
        program: "tests/benchmarks/class_string_reads.prism",
        baseline: "tests/benchmarks/class_string_reads_baseline.prism",
        iterations: 50_000_000,
        target: Some(0.3),
    },
    Figure {
        name: "a checked read of a class property, over a struct's field",
        program: "tests/benchmarks/class_object_reads.prism",
        baseline: "tests/benchmarks/class_object_reads_baseline.prism",
        iterations: 50_000_000,
        target: Some(0.3),
    },
    Figure {
        name: "a member call, over an extension on a struct reference",
        program: "tests/benchmarks/class_calls.prism",
        baseline: "tests/benchmarks/class_calls_baseline.prism",
        iterations: 10_000_000,
        target: Some(1.2),
    },
    Figure {
        name: "an object constructed and dropped, over Rc(struct)",
        program: "tests/benchmarks/class_objects.prism",
        baseline: "tests/benchmarks/class_objects_baseline.prism",
        iterations: 10_000_000,
        target: Some(1.5),
    },
    Figure {
        name: "a class value passed down five calls, over a borrow",
        program: "tests/benchmarks/class_arguments.prism",
        baseline: "tests/benchmarks/class_arguments_baseline.prism",
        iterations: 10_000_000,
        target: None,
    },
    Figure {
        name: "an owning closure sharing an object, over one copying an Int",
        program: "tests/benchmarks/class_captures.prism",
        baseline: "tests/benchmarks/copy_captures.prism",
        iterations: 10_000_000,
        target: None,
    },
];

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn class_operations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!("{} build, medians of {} interleaved runs", build, RUNS);
    let mut missed = Vec::new();
    for figure in FIGURES {
        let (measured, base) = medians(root, figure.program, figure.baseline, figure.iterations);
        let each = (measured - base) * 1_000_000.0 / figure.iterations as f64;
        let target = match figure.target {
            Some(target) => format!("target at most {:.1} ns", target),
            None => "reported".to_string(),
        };
        println!(
            "  {}: {:+.2} ns ({:.1} ms against {:.1} ms; {})",
            figure.name, each, measured, base, target
        );
        if figure.target.is_some_and(|target| each > target) {
            missed.push(format!("{}: {:+.2} ns", figure.name, each));
        }
    }
    if std::env::var("PRISM_ASSERT_TIMING").is_ok() {
        assert!(
            missed.is_empty(),
            "over their targets:\n{}",
            missed.join("\n")
        );
    }
}
