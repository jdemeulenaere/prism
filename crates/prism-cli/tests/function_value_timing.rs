//! The function value benchmark (D14 of `shared-function-values`): what function values cost
//! as Cranelift compiles them, each program against a baseline that runs the same loop
//! without the thing measured.
//!
//! - the call of a function value its function was lent, over a direct call of the same body
//!   (bound: 6 instructions);
//! - a lambda with one capture and with three, bound to a local and left behind at the end of
//!   its scope, over the loop without it (4 + n instructions for n captures, with nothing at
//!   the scope's end and no allocation);
//! - one higher-order call with a capturing lambda, created, passed, called once and left,
//!   over the lambda's body called directly through a function of the same shape (14);
//! - the same with a lambda that captures nothing, which is the address of a static object
//!   (11: the 14 of a capturing lambda less the 3 its creation costs over 2);
//! - a lambda with one captured `Int` and with three, kept by a value, called once and
//!   released, over a value that holds the capture: promotion and release (one pool
//!   allocation and n words, 3 ns + 0.5 ns a capture, and a class's pair, 0.6 ns), reported
//!   beside the allocations it makes.
//!
//! Each cost is read two ways: by **instructions**, the instructions of `main`'s thread
//! (`--timings` with `PRISM_INSTRUCTION_STATS`), the least of the runs, which a loaded machine
//! does not move and which the bounds are judged in; and by **wall time**, the difference of
//! the medians of interleaved runs, with the machine's load beside it, judged for the kept
//! rows only and never on a busy machine.
//!
//! A second test, `function_values_cost_to_compile`, reports what each construct costs to
//! **compile**: the instructions to `main` of a file of 200 functions holding it once, less
//! those of an empty program, a function; beside a function of three statements without it.
//! Nothing bounds these yet: they are the constants a change to how closures are lowered
//! moves.
//!
//! It is ignored by default. Run it on a release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test function_value_timing -- --ignored --nocapture
//! ```
//!
//! It fails on a bound only under `PRISM_ASSERT_TIMING=1`. `PRISM_TIMING_BINARY=<path>` measures
//! another build of `prism` on the same programs, for a baseline.

use std::path::Path;
use std::process::Command;
use std::time::Instant;

#[path = "support/machine_load.rs"]
mod machine_load;

const RUNS: usize = 9;

/// How many times each program's loop runs, which is what it prints.
const ITERATIONS: u64 = 10_000_000;

/// One run of a program: its wall time in milliseconds and the instructions of `main`'s
/// thread.
#[derive(Clone, Copy)]
struct Run {
    wall: f64,
    instructions: u64,
}

/// The `prism` binary measured: this build's, or the one `PRISM_TIMING_BINARY` names, to read
/// the same rows on another commit's build.
fn prism_binary() -> std::path::PathBuf {
    std::env::var_os("PRISM_TIMING_BINARY")
        .map(Into::into)
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_prism").into())
}

fn program_path(program: &str) -> String {
    format!("tests/benchmarks/function_value_{}.prism", program)
}

fn run_once(root: &Path, program: &str) -> Run {
    let start = Instant::now();
    let output = Command::new(prism_binary())
        .env("PRISM_CACHE", "off")
        .env("PRISM_INSTRUCTION_STATS", "1")
        .args(["run", "--timings", &program_path(program)])
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let wall = start.elapsed().as_secs_f64() * 1000.0;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}: {}", program, stderr);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{}\n", ITERATIONS),
        "{}",
        program
    );
    Run {
        wall,
        instructions: stderr
            .lines()
            .find_map(|line| line.strip_prefix("timing: instructions of main "))
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0),
    }
}

/// The allocations `main` made, under the allocation check, which must find nothing live.
fn allocations(root: &Path, program: &str) -> u64 {
    let output = Command::new(prism_binary())
        .env("PRISM_CACHE", "off")
        .env("PRISM_INSTRUCTION_STATS", "1")
        .args([
            "run",
            "--timings",
            "--check-allocations",
            &program_path(program),
        ])
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}: {}", program, stderr);
    stderr
        .lines()
        .find_map(|line| line.strip_prefix("timing: allocations of main "))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0)
}

/// The cost of one iteration of `program` over `baseline`: instructions (the least of the
/// runs of each) and nanoseconds (the medians), over runs that alternate between the two
/// after a warming run of each.
struct Cost {
    instructions: f64,
    nanoseconds: f64,
}

fn cost(root: &Path, program: &str, baseline: &str) -> Cost {
    run_once(root, program);
    run_once(root, baseline);
    let (mut measured, mut base) = (Vec::new(), Vec::new());
    for _ in 0..RUNS {
        measured.push(run_once(root, program));
        base.push(run_once(root, baseline));
    }
    let least = |runs: &[Run]| runs.iter().map(|run| run.instructions).min().unwrap_or(0) as f64;
    let median = |runs: &[Run]| {
        let mut walls: Vec<f64> = runs.iter().map(|run| run.wall).collect();
        walls.sort_by(|a, b| a.partial_cmp(b).unwrap());
        walls[walls.len() / 2]
    };
    Cost {
        instructions: (least(&measured) - least(&base)) / ITERATIONS as f64,
        nanoseconds: (median(&measured) - median(&base)) * 1_000_000.0 / ITERATIONS as f64,
    }
}

/// What a row is judged by.
enum Bound {
    /// At most this many instructions an iteration.
    Instructions(f64),
    /// At most this many nanoseconds an iteration, on a quiet machine.
    Nanoseconds(f64),
}

/// One row: what it measures, the program and its baseline (names after `function_value_`
/// under `tests/benchmarks/`), its bound, and the most allocations the program's loop may
/// make over its baseline's, when the row bounds them.
struct Row {
    name: &'static str,
    program: &'static str,
    baseline: &'static str,
    bound: Bound,
    allocations: Option<u64>,
}

const ROWS: &[Row] = &[
    Row {
        name: "calling a lent function value, over a direct call",
        program: "lent_call",
        baseline: "direct",
        bound: Bound::Instructions(6.0),
        allocations: Some(0),
    },
    Row {
        name: "a lambda with one capture created and left, over the loop without it",
        program: "create_1",
        baseline: "loop_baseline",
        bound: Bound::Instructions(5.0),
        allocations: Some(0),
    },
    Row {
        name: "a lambda with three captures created and left, over the loop without it",
        program: "create_3",
        baseline: "loop_baseline",
        bound: Bound::Instructions(7.0),
        allocations: Some(0),
    },
    Row {
        name: "one higher-order call with a capturing lambda, over its body called directly",
        program: "higher_order",
        baseline: "higher_order_baseline",
        bound: Bound::Instructions(14.0),
        allocations: Some(0),
    },
    Row {
        name: "one higher-order call with a lambda without captures, over its body called directly",
        program: "static",
        baseline: "static_baseline",
        bound: Bound::Instructions(11.0),
        allocations: Some(0),
    },
    Row {
        name:
            "a lambda with one capture kept, called and released, over a value holding the capture",
        program: "kept_1",
        baseline: "kept_baseline",
        bound: Bound::Nanoseconds(3.0 + 0.5 + 0.6),
        allocations: None,
    },
    Row {
        name: "a lambda with three captures kept, called and released, over a value holding one",
        program: "kept_3",
        baseline: "kept_baseline",
        bound: Bound::Nanoseconds(3.0 + 1.5 + 0.6),
        allocations: None,
    },
    Row {
        name: "sharing and releasing a heap closure, over the loop without it",
        program: "share_heap",
        baseline: "share_heap_baseline",
        bound: Bound::Nanoseconds(0.6),
        // One allocation before the 10M-iteration loop for the heap closure itself; zero per iteration.
        allocations: Some(1),
    },
    Row {
        name: "a kept lambda with one capture whose capture did not change, over the loop without it",
        program: "memoized_1",
        baseline: "memoized_baseline",
        bound: Bound::Instructions(12.0 + 6.0),
        // 100 initial promotions on the first composition; zero during the 99,999 recompositions.
        allocations: Some(100),
    },
    Row {
        name: "a kept lambda with three captures whose captures did not change, over the loop without it",
        program: "memoized_3",
        baseline: "memoized_baseline",
        bound: Bound::Instructions(12.0 + 18.0),
        // 100 initial promotions on the first composition; zero during the 99,999 recompositions.
        allocations: Some(100),
    },
    Row {
        name: "sharing and releasing a part closure, over the loop without it",
        program: "share_part",
        baseline: "share_part_baseline",
        bound: Bound::Nanoseconds(1.2),
        // Model and its part closure are allocated once before the loop in both programs; zero per iteration.
        allocations: Some(0),
    },
];

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn function_values_meet_their_bounds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let reading = machine_load::ProcessorTime::now();
    machine_load::print_load("before the runs");
    let costs: Vec<Cost> = ROWS
        .iter()
        .map(|row| cost(root, row.program, row.baseline))
        .collect();
    let others =
        reading.and_then(|earlier| machine_load::ProcessorTime::now()?.others_since(&earlier));
    let busy = machine_load::busy(others);
    machine_load::print_load("after the runs");
    println!(
        "{} build, {} interleaved runs each; other processes used {} of the cores",
        build,
        RUNS,
        others.map_or("an unknown share".to_string(), |share| format!(
            "{:.0} %",
            share * 100.0
        ))
    );
    let mut misses = Vec::new();
    for (row, cost) in ROWS.iter().zip(&costs) {
        let (bound, verdict) = match row.bound {
            Bound::Instructions(bound) => (
                format!("bound {:.0} instructions", bound),
                if cost.instructions <= bound {
                    "met"
                } else {
                    misses.push(format!(
                        "{}: {:.1} instructions over {:.0}",
                        row.name, cost.instructions, bound
                    ));
                    "MISSED"
                },
            ),
            Bound::Nanoseconds(bound) => (
                format!("bound {:.1} ns", bound),
                if cost.nanoseconds <= bound {
                    "met"
                } else if busy {
                    "undecided (busy machine)"
                } else {
                    misses.push(format!(
                        "{}: {:.2} ns over {:.1} ns",
                        row.name, cost.nanoseconds, bound
                    ));
                    "MISSED"
                },
            ),
        };
        let made = allocations(root, row.program);
        let base = allocations(root, row.baseline);
        let each = made.saturating_sub(base) as f64 / ITERATIONS as f64;
        if row
            .allocations
            .is_some_and(|most| made.saturating_sub(base) > most)
        {
            misses.push(format!(
                "{}: {} allocations over its baseline's",
                row.name,
                made - base
            ));
        }
        println!(
            "  {}: {:.1} instructions, {:.2} ns, {:.1} allocations ({}): {}",
            row.name, cost.instructions, cost.nanoseconds, each, bound, verdict
        );
    }
    if std::env::var("PRISM_ASSERT_TIMING").is_ok() {
        assert!(
            misses.is_empty(),
            "over their bounds:\n{}",
            misses.join("\n")
        );
    }
}

/// How many functions each compile-cost program holds.
const COPIES: usize = 200;

/// A program of [`COPIES`] functions `f0`, `f1`, ... of `body` (with `{n}` for the function's
/// number) after `prelude`, and a `main` that prints `ok`.
fn copies(prelude: &str, body: &str) -> String {
    let mut source = format!("import /prism/core\n{}\n", prelude);
    for n in 0..COPIES {
        source.push_str(&body.replace("{n}", &n.to_string()));
        source.push('\n');
    }
    source.push_str("fun main() {\n    println(\"ok\")\n}\n");
    source
}

/// The fewest instructions to `main` over five cold runs of `source`: lexing to linking.
fn instructions_to_main(directory: &Path, name: &str, source: &str) -> u64 {
    let file = directory.join(format!("{}.prism", name));
    std::fs::write(&file, source).expect("the program is written");
    (0..5)
        .map(|_| {
            let output = Command::new(prism_binary())
                .env("PRISM_CACHE", "off")
                .env("PRISM_INSTRUCTION_STATS", "1")
                .args(["run", "--timings", "--headless"])
                .arg(&file)
                .output()
                .expect("failed to run prism");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(0), "{}: {}", name, stderr);
            stderr
                .lines()
                .find_map(|line| line.strip_prefix("timing: instructions to main "))
                .and_then(|value| value.trim().parse::<u64>().ok())
                .unwrap_or_else(|| panic!("{}: no instructions to main in\n{}", name, stderr))
        })
        .min()
        .unwrap_or(0)
}

/// What a lambda, a kept lambda and a call of a function value cost to compile, a function
/// that holds one, beside a function of three statements: reported, not bounded.
#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn function_values_cost_to_compile() {
    let directory = std::env::temp_dir().join(format!(
        "prism-function-value-compile-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).expect("a scratch directory");
    let apply = "fun apply(f: () -> Int): Int = f()";
    let holder = "struct Holder { val f: () -> Int }";
    let programs: [(&str, &str, String); 6] = [
        (
            "plain",
            "a function of three statements",
            copies(
                "",
                "fun f{n}(a: Int): Int {\n    var s = 0\n    s += a\n    return s\n}",
            ),
        ),
        (
            "lambda",
            "the same passing a lambda with one capture",
            copies(
                apply,
                "fun f{n}(a: Int): Int {\n    var s = 0\n    s += apply { a + 1 }\n    return s\n}",
            ),
        ),
        (
            "static",
            "the same passing a lambda without captures",
            copies(
                apply,
                "fun f{n}(a: Int): Int {\n    var s = 0\n    s += apply { 1 }\n    return s\n}",
            ),
        ),
        (
            "kept",
            "the same keeping a lambda with one capture in a value",
            copies(
                holder,
                "fun f{n}(a: Int): Int {\n    var s = 0\n    s += Holder({ a + 1 }).f()\n    return s\n}",
            ),
        ),
        (
            "kept_string",
            "the same keeping a lambda that captures a string",
            copies(
                holder,
                "fun f{n}(a: String): Int {\n    var s = 0\n    s += Holder({ a.length }).f()\n    return s\n}",
            ),
        ),
        (
            "call",
            "the same calling a function value it was given",
            copies(
                "",
                "fun f{n}(f: (Int) -> Int): Int {\n    var s = 0\n    s += f(1)\n    return s\n}",
            ),
        ),
    ];
    let empty = instructions_to_main(&directory, "empty", &copies("", "")[..]) as f64;
    let mut plain = 0.0;
    println!(
        "instructions to compile, a function, over an empty program ({} functions a file, the least of 5 cold runs):",
        COPIES
    );
    for (name, what, source) in &programs {
        let each = (instructions_to_main(&directory, name, source) as f64 - empty) / COPIES as f64;
        if *name == "plain" {
            plain = each;
        }
        println!(
            "  {}: {:.2} M, {:+.2} M over the function of three statements",
            what,
            each / 1e6,
            (each - plain) / 1e6
        );
    }
    std::fs::remove_dir_all(&directory).ok();
}
