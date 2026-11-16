//! The data class and enum class benchmark (D20 of `data-enum-sealed`): the wall time of
//! `prism run` on loops over data classes, each against a baseline program that differs by the
//! one thing measured, beside the stand-ins its design measured (a class whose members are
//! written out as Kotlin generates them).
//!
//! It is ignored by default, since a debug build or a busy machine says nothing about the cost.
//! Run it on a release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test data_timing -- --ignored --nocapture
//! ```
//!
//! It reports each figure as the difference of the medians of 15 interleaved runs of a
//! program and its baseline, startup and compilation included, which the difference cancels,
//! per iteration, beside its target and the machine's load. It fails on a figure over its
//! target only with `PRISM_ASSERT_TIMING=1`.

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

/// The machine's one-minute load average, as `uptime` prints it.
fn load() -> String {
    Command::new("uptime")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .and_then(|text| {
            text.split("load average")
                .nth(1)
                .map(|rest| rest.trim_start_matches(['s', ':', ' ']).to_string())
        })
        .unwrap_or_else(|| "unknown".to_string())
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

const DIRECTORY: &str = "tests/benchmarks/data";

const FIGURES: &[Figure] = &[
    // D20's data class figures (`execution`, "Data Classes Are Measured Against Targets").
    Figure {
        name: "a data class (Int, String, Boolean) made and dropped, over a plain class",
        program: "data_objects.prism",
        baseline: "plain_objects.prism",
        iterations: 10_000_000,
        target: Some(0.2),
    },
    Figure {
        name: "copy changing one of three, over constructing it",
        program: "data_copy.prism",
        baseline: "data_objects.prism",
        iterations: 10_000_000,
        target: Some(1.5),
    },
    Figure {
        name: "== of two equal distinct data objects of three properties",
        program: "data_equals.prism",
        baseline: "data_equals_baseline.prism",
        iterations: 10_000_000,
        target: Some(2.0),
    },
    Figure {
        name: "== of two equal distinct data objects of ten Ints",
        program: "data_ten_equals.prism",
        baseline: "data_ten_baseline.prism",
        iterations: 10_000_000,
        target: Some(2.5),
    },
    Figure {
        name: "== of a data object with itself",
        program: "data_equals_same.prism",
        baseline: "data_equals_baseline.prism",
        iterations: 10_000_000,
        target: Some(0.5),
    },
    Figure {
        name: "hashCode() of ten Ints",
        program: "data_ten_hash.prism",
        baseline: "data_ten_baseline.prism",
        iterations: 10_000_000,
        target: Some(2.5),
    },
    // D20's enum class figures (`enum-classes`, "Enum Classes Are Measured Against Targets").
    Figure {
        name: "a when over an enum class of three entries",
        program: "enum_when.prism",
        baseline: "enum_baseline.prism",
        iterations: 10_000_000,
        target: Some(0.3),
    },
    Figure {
        name: "an enum class property read (String)",
        program: "enum_property.prism",
        baseline: "enum_property_baseline.prism",
        iterations: 10_000_000,
        target: Some(1.5),
    },
    Figure {
        name: "an enum value stored in an Any?",
        program: "enum_word.prism",
        baseline: "enum_baseline.prism",
        iterations: 10_000_000,
        target: Some(0.1),
    },
    // D20's object figure (`execution`, "Data Classes Are Measured Against Targets").
    Figure {
        name: "an object's member access, over a local's",
        program: "object_member.prism",
        baseline: "object_member_baseline.prism",
        iterations: 10_000_000,
        target: Some(0.5),
    },
    // D20's sealed figure.
    Figure {
        name: "a when of three is branches over a sealed interface of final classes",
        program: "sealed_when.prism",
        baseline: "sealed_baseline.prism",
        iterations: 10_000_000,
        target: Some(1.5),
    },
    // The stand-ins of D2's table: a class whose members are written out as Kotlin's.
    Figure {
        name: "stand-in: an object (Int, String, Boolean) made and dropped, over a plain class",
        program: "standin_objects.prism",
        baseline: "plain_objects.prism",
        iterations: 10_000_000,
        target: None,
    },
    Figure {
        name: "stand-in: copy changing one of three, over constructing it",
        program: "standin_copy.prism",
        baseline: "standin_objects.prism",
        iterations: 10_000_000,
        target: None,
    },
    Figure {
        name: "stand-in: == of two equal distinct objects of three properties",
        program: "standin_equals.prism",
        baseline: "standin_equals_baseline.prism",
        iterations: 10_000_000,
        target: None,
    },
    Figure {
        name: "stand-in: == of two equal distinct objects of ten Ints",
        program: "standin_ten_equals.prism",
        baseline: "standin_ten_baseline.prism",
        iterations: 10_000_000,
        target: None,
    },
    Figure {
        name: "stand-in: == of an object with itself",
        program: "standin_equals_same.prism",
        baseline: "standin_equals_baseline.prism",
        iterations: 10_000_000,
        target: None,
    },
    Figure {
        name: "stand-in: hashCode() of ten Ints",
        program: "standin_ten_hash.prism",
        baseline: "standin_ten_baseline.prism",
        iterations: 10_000_000,
        target: None,
    },
];

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn data_operations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "{} build, medians of {} interleaved runs, load {}",
        build,
        RUNS,
        load()
    );
    let mut missed = Vec::new();
    for figure in FIGURES {
        let program = format!("{}/{}", DIRECTORY, figure.program);
        let baseline = format!("{}/{}", DIRECTORY, figure.baseline);
        let (measured, base) = medians(root, &program, &baseline, figure.iterations);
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
    println!("load after: {}", load());
    if std::env::var("PRISM_ASSERT_TIMING").is_ok() {
        assert!(
            missed.is_empty(),
            "over their targets:\n{}",
            missed.join("\n")
        );
    }
}
