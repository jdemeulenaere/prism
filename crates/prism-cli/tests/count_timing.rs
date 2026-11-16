//! The count benchmark (D11 of `count-optimizer`): the instructions per operation, over each
//! operation's baseline, of the rows whose counts the count pass removes, in both counting
//! modes, beside their bounds (the `execution` scenario "Running the count benchmark").
//!
//! Each figure is the least of three runs' instructions of `main`'s thread (`--timings` with
//! `PRISM_INSTRUCTION_STATS`), which a loaded machine does not move, over the least of the
//! baseline's, divided by the iterations of their loops. The programs are the benchmarks of
//! `collection_timing`, `class_timing`, `generic_timing` and `dispatch_timing`, and
//! `class_var_reads.prism`.
//!
//! It is ignored by default. Run it on a release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test count_timing -- --ignored --nocapture
//! ```
//!
//! It fails on a bound only under `PRISM_ASSERT_TIMING=1`, in the default mode; the naive
//! mode's figures are reported.

use std::path::Path;
use std::process::Command;

const RUNS: usize = 3;

/// The least instructions of `main`'s thread over [`RUNS`] runs of `program` in the counting
/// mode `mode`, which must print `expected`.
fn instructions(root: &Path, program: &str, mode: &str, expected: u64) -> u64 {
    (0..RUNS)
        .map(|_| {
            let output = Command::new(env!("CARGO_BIN_EXE_prism"))
                .env("PRISM_CACHE", "off")
                .env("PRISM_INSTRUCTION_STATS", "1")
                .env("PRISM_COUNTS", mode)
                // The naive mode's library compiled naive too, not the precompiled one.
                .env(
                    "PRISM_COUNTS_LIBRARY",
                    if mode == "naive" { "1" } else { "" },
                )
                .args(["run", "--timings", program])
                .current_dir(root)
                .output()
                .expect("failed to run prism");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(0), "{}: {}", program, stderr);
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                format!("{}\n", expected),
                "{}",
                program
            );
            stderr
                .lines()
                .find_map(|line| line.strip_prefix("timing: instructions of main "))
                .and_then(|value| value.trim().parse().ok())
                .expect("no instruction count: this platform does not count them")
        })
        .min()
        .unwrap()
}

/// One row: what it measures, the program and its baseline under `tests/benchmarks/`, the
/// iterations of their loops (what they print), and the bound in instructions per operation.
struct Row {
    name: &'static str,
    program: &'static str,
    baseline: &'static str,
    iterations: u64,
    bound: f64,
}

const ROWS: &[Row] = &[
    Row {
        name: "ArrayList.add of an Int, amortized",
        program: "collection_adds",
        baseline: "collection_adds_baseline",
        iterations: 10_000_000,
        bound: 125.0,
    },
    Row {
        name: "xs[i] through MutableList<Int>",
        program: "collection_get",
        baseline: "collection_get_baseline",
        iterations: 10_000_000,
        bound: 48.0,
    },
    Row {
        name: "the index loop over an ArrayList, an element",
        program: "collection_for_array_list",
        baseline: "collection_for_baseline",
        iterations: 10_000_000,
        bound: 36.0,
    },
    Row {
        name: "map get, Int keys",
        program: "collection_map_get_ints",
        baseline: "collection_map_get_ints_baseline",
        iterations: 10_000_000,
        bound: 400.0,
    },
    Row {
        name: "map get, String keys",
        program: "collection_map_get_strings",
        baseline: "collection_map_get_strings_baseline",
        iterations: 1_000_000,
        bound: 705.0,
    },
    Row {
        name: "a class value passed down five calls",
        program: "class_arguments",
        baseline: "class_arguments_baseline",
        iterations: 10_000_000,
        bound: 6.0,
    },
    Row {
        name: "a member call",
        program: "class_calls",
        baseline: "class_calls_baseline",
        iterations: 10_000_000,
        bound: 4.0,
    },
    Row {
        name: "a direct call in the generic form",
        program: "generic_override_calls",
        baseline: "generic_calls_baseline",
        iterations: 10_000_000,
        bound: 18.0,
    },
    Row {
        name: "a call through Comparator<Int> and a thunk",
        program: "generic_comparator_calls",
        baseline: "generic_calls_baseline",
        iterations: 10_000_000,
        bound: 50.0,
    },
    Row {
        name: "a two-level construction",
        program: "dispatch_construction",
        baseline: "class_objects",
        iterations: 10_000_000,
        bound: 55.0,
    },
    Row {
        name: "h.child.id, a var property of class type",
        program: "class_var_reads",
        baseline: "class_var_reads_baseline",
        iterations: 10_000_000,
        bound: 10.0,
    },
];

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn count_operations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "{} build, instructions per operation over the baseline, least of {} runs",
        build, RUNS
    );
    let mut missed = Vec::new();
    for row in ROWS {
        let path = |name: &str| format!("tests/benchmarks/{}.prism", name);
        let mut figures = Vec::new();
        for mode in ["all", "naive"] {
            let measured = instructions(root, &path(row.program), mode, row.iterations);
            let base = instructions(root, &path(row.baseline), mode, row.iterations);
            figures.push((measured as f64 - base as f64) / row.iterations as f64);
        }
        println!(
            "  {}: {:.1} (naive {:.1}; bound {:.0})",
            row.name, figures[0], figures[1], row.bound
        );
        if figures[0] > row.bound {
            missed.push(format!(
                "{}: {:.1} over {:.0}",
                row.name, figures[0], row.bound
            ));
        }
    }
    if std::env::var("PRISM_ASSERT_TIMING").is_ok() {
        assert!(
            missed.is_empty(),
            "over their bounds:\n{}",
            missed.join("\n")
        );
    }
}
