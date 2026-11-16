//! The dispatch benchmark (D24 of `interfaces-and-inheritance`): the wall time of `prism run`
//! on loops over classes and interfaces, each against a baseline program that differs by the
//! one thing measured.
//!
//! - a call of an open member through its class's table, and of an interface member through
//!   the class's directory, against a call of a final member (D9);
//! - the virtual calls over four classes in a fixed shuffle, which the predictor cannot learn,
//!   against the same calls on objects of one class;
//! - `is` to a subclass and to an interface, against a property read (D16);
//! - `==` on an open class without an override and on a class with one, against a final
//!   class (D15);
//! - an own property of a subclass of another file's class, reached from its base cell,
//!   against a final class's property (D13);
//! - a subclass of depth 2 constructed and dropped, against a final class (D13, D14);
//! - an object expression that captures one object, evaluated and called once, against a
//!   lambda that owns the same capture (D18).
//!
//! It is ignored by default, since a debug build or a busy machine says nothing about the cost.
//! Run it on a release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test dispatch_timing -- --ignored --nocapture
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
        name: "a call of an open member, over a final one",
        program: "tests/benchmarks/dispatch_virtual.prism",
        baseline: "tests/benchmarks/class_calls.prism",
        iterations: 10_000_000,
        target: Some(0.3),
    },
    Figure {
        name: "a call through an interface, over a final member",
        program: "tests/benchmarks/dispatch_interface.prism",
        baseline: "tests/benchmarks/class_calls.prism",
        iterations: 10_000_000,
        target: Some(0.6),
    },
    Figure {
        name: "a virtual call over four classes in a fixed shuffle, over one class",
        program: "tests/benchmarks/dispatch_shuffled.prism",
        baseline: "tests/benchmarks/dispatch_shuffled_baseline.prism",
        iterations: 10_000_000,
        target: None,
    },
    Figure {
        name: "`is` to a subclass, over a property read",
        program: "tests/benchmarks/dispatch_tests_class.prism",
        baseline: "tests/benchmarks/dispatch_tests_baseline.prism",
        iterations: 50_000_000,
        target: Some(0.3),
    },
    Figure {
        name: "`is` to an interface, over a property read",
        program: "tests/benchmarks/dispatch_tests_interface.prism",
        baseline: "tests/benchmarks/dispatch_tests_baseline.prism",
        iterations: 50_000_000,
        target: Some(0.5),
    },
    Figure {
        name: "`==` on an open class without an override, over a final class",
        program: "tests/benchmarks/dispatch_equals_open.prism",
        baseline: "tests/benchmarks/dispatch_equals_baseline.prism",
        iterations: 10_000_000,
        target: Some(0.3),
    },
    Figure {
        name: "`==` on a class with an override, over a final class",
        program: "tests/benchmarks/dispatch_equals_override.prism",
        baseline: "tests/benchmarks/dispatch_equals_baseline.prism",
        iterations: 10_000_000,
        target: None,
    },
    Figure {
        name: "an own property of a subclass of another file's class, over a final class's",
        program: "tests/benchmarks/dispatch_subclass_reads/app/main.prism",
        baseline: "tests/benchmarks/class_reads.prism",
        iterations: 50_000_000,
        target: Some(0.4),
    },
    Figure {
        name: "a subclass of depth 2 constructed and dropped, over a final class",
        program: "tests/benchmarks/dispatch_construction.prism",
        baseline: "tests/benchmarks/class_objects.prism",
        iterations: 10_000_000,
        target: Some(2.5),
    },
    Figure {
        name: "an object expression evaluated and called, over a lambda that owns its capture",
        program: "tests/benchmarks/dispatch_objects.prism",
        baseline: "tests/benchmarks/dispatch_objects_baseline.prism",
        iterations: 10_000_000,
        target: Some(1.0),
    },
];

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn dispatch_operations() {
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
