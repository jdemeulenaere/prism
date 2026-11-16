//! The generic-class benchmark (`execution`, "Generic Classes Are Measured Against Targets";
//! D22 of `generic-classes`): the wall time of `prism run` on loops over generic classes and
//! interfaces, each against a baseline program that differs by the one thing measured.
//!
//! - a `Box<Int>` property read, against a final class's `Int` property (target 0.2 ns), and
//!   a `Box<Long>`'s, reported;
//! - a call through `Comparator<Int>` reaching a typed override through its thunk, against a
//!   final member of two `Int`s (target 1.2 ns), and one reaching a generic implementation
//!   with no thunk, reported;
//! - a direct call of an override in the generic form, against the same (target 0.9 ns);
//! - a `Box<Int>` made and dropped, against a final class holding an `Any?` (target 0.3 ns),
//!   and a `Box<Long>`, reported.
//!
//! `cargo test --release -p prism-cli --test generic_timing -- --ignored --nocapture`;
//! `PRISM_ASSERT_TIMING=1` fails on a missed target.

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
        name: "a `Box<Int>` property read, over a final class's `Int`",
        program: "tests/benchmarks/generic_box_reads.prism",
        baseline: "tests/benchmarks/class_reads.prism",
        iterations: 50_000_000,
        target: Some(0.2),
    },
    Figure {
        name: "a `Box<Long>` property read, over a final class's `Int`",
        program: "tests/benchmarks/generic_long_reads.prism",
        baseline: "tests/benchmarks/class_reads.prism",
        iterations: 50_000_000,
        target: None,
    },
    Figure {
        name: "a call through `Comparator<Int>` and a thunk, over a final member of two `Int`s",
        program: "tests/benchmarks/generic_comparator_calls.prism",
        baseline: "tests/benchmarks/generic_calls_baseline.prism",
        iterations: 10_000_000,
        target: Some(1.2),
    },
    Figure {
        name: "a call through `Comparator<Int>` to a generic class, over a final member",
        program: "tests/benchmarks/generic_comparator_words.prism",
        baseline: "tests/benchmarks/generic_calls_baseline.prism",
        iterations: 10_000_000,
        target: None,
    },
    Figure {
        name: "a direct call of an override in the generic form, over a final member",
        program: "tests/benchmarks/generic_override_calls.prism",
        baseline: "tests/benchmarks/generic_calls_baseline.prism",
        iterations: 10_000_000,
        target: Some(0.9),
    },
    Figure {
        name: "a `Box<Int>` made and dropped, over a final class holding an `Any?`",
        program: "tests/benchmarks/generic_box_objects.prism",
        baseline: "tests/benchmarks/generic_objects_baseline.prism",
        iterations: 10_000_000,
        target: Some(0.3),
    },
    Figure {
        name: "a `Box<Long>` made and dropped, over a final class holding an `Any?`",
        program: "tests/benchmarks/generic_long_objects.prism",
        baseline: "tests/benchmarks/generic_objects_baseline.prism",
        iterations: 10_000_000,
        target: None,
    },
];

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn generic_operations() {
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
