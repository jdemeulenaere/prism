//! The property delegation benchmark (D6 of `property-delegation`): what reading a local
//! delegated to a `State<Int>` and declaring delegated locals cost as Cranelift compiles them,
//! each program against a baseline that runs the same loop without `by`.
//!
//! - **A read of a local delegated to a state (`val x by s`) over direct `s.value`**: bound
//!   4 instructions (two constant arguments, one direct call) until `inline` functions are
//!   expanded, and 0 extra allocations.
//! - **A delegated declaration (`var x by ...`)**: 0 allocations beyond its delegate; the
//!   `KProperty<*>` object is static (checked both for `mutableStateOf(i)` and for a custom
//!   delegate that reads `property.name` and widens `property` to `Any`).
//!
//! Ignored by default; run on a release build with
//!
//! ```text
//! PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test delegation_timing -- --ignored --nocapture
//! ```
//!
//! Fails on a bound only under `PRISM_ASSERT_TIMING=1`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

#[path = "support/machine_load.rs"]
mod machine_load;

const RUNS: usize = 9;
const STATE_READ_ITERS: u64 = 10_000_000;
const ALLOC_ITERS: u64 = 10_000;
const STATE_READ_BOUND: f64 = 4.0;

#[derive(Clone, Copy)]
struct Run {
    wall_ms: f64,
    main_instructions: u64,
}

fn prism_binary() -> PathBuf {
    std::env::var_os("PRISM_TIMING_BINARY")
        .map(Into::into)
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_prism").into())
}

fn program_path(program: &str) -> String {
    format!("tests/benchmarks/delegation_{}.prism", program)
}

fn run_once(root: &Path, program: &str, expected_stdout: &str) -> Run {
    let start = Instant::now();
    let output = Command::new(prism_binary())
        .env("PRISM_CACHE", "off")
        .env("PRISM_INSTRUCTION_STATS", "1")
        .args(["run", "--timings", &program_path(program)])
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let wall_ms = start.elapsed().as_secs_f64() * 1000.0;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}: {}", program, stderr);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        expected_stdout,
        "{}",
        program
    );
    let main_instructions = stderr
        .lines()
        .find_map(|line| line.strip_prefix("timing: instructions of main "))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    Run {
        wall_ms,
        main_instructions,
    }
}

fn allocations(root: &Path, program: &str, expected_stdout: &str) -> u64 {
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
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        expected_stdout,
        "{}",
        program
    );
    stderr
        .lines()
        .find_map(|line| line.strip_prefix("timing: allocations of main "))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0)
}

struct Cost {
    instructions_per_iter: f64,
    total_instructions_per_iter: f64,
    baseline_instructions_per_iter: f64,
    nanoseconds_per_iter: f64,
}

fn measure_pair(root: &Path, program: &str, baseline: &str, iterations: u64) -> Cost {
    let expected = format!("{}\n", iterations);
    run_once(root, program, &expected);
    run_once(root, baseline, &expected);
    let (mut measured, mut base) = (Vec::new(), Vec::new());
    for _ in 0..RUNS {
        measured.push(run_once(root, program, &expected));
        base.push(run_once(root, baseline, &expected));
    }
    let least = |runs: &[Run]| runs.iter().map(|r| r.main_instructions).min().unwrap_or(0) as f64;
    let median = |runs: &[Run]| {
        let mut walls: Vec<f64> = runs.iter().map(|r| r.wall_ms).collect();
        walls.sort_by(|a, b| a.partial_cmp(b).unwrap());
        walls[walls.len() / 2]
    };
    let measured_least = least(&measured);
    let base_least = least(&base);
    Cost {
        instructions_per_iter: (measured_least - base_least) / iterations as f64,
        total_instructions_per_iter: measured_least / iterations as f64,
        baseline_instructions_per_iter: base_least / iterations as f64,
        nanoseconds_per_iter: (median(&measured) - median(&base)) * 1_000_000.0 / iterations as f64,
    }
}

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn property_delegation_meets_its_bounds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let reading = machine_load::ProcessorTime::now();
    machine_load::print_load("before the runs");

    let mut failures = Vec::new();

    // 1. Read of a local delegated to a `State<Int>` vs direct `s.value`.
    let state_read_cost = measure_pair(root, "state_read", "state_read_baseline", STATE_READ_ITERS);
    let state_read_expected = format!("{}\n", STATE_READ_ITERS);
    let state_read_allocs = allocations(root, "state_read", &state_read_expected);
    let state_read_base_allocs = allocations(root, "state_read_baseline", &state_read_expected);
    let state_read_extra_allocs = state_read_allocs.saturating_sub(state_read_base_allocs);
    if state_read_cost.instructions_per_iter > STATE_READ_BOUND {
        failures.push(format!(
            "delegated state read: {:+.1} instructions/iter over direct s.value (bound {:.1})",
            state_read_cost.instructions_per_iter, STATE_READ_BOUND
        ));
    }
    if state_read_extra_allocs != 0 {
        failures.push(format!(
            "delegated state read: {} extra allocations over direct s.value (expected 0)",
            state_read_extra_allocs
        ));
    }

    // 2. Delegated declarations allocate nothing beyond their delegate (`mutableStateOf` and
    //    custom delegate reading `property.name` and widening `KProperty<*>` to `Any`).
    let alloc_expected = format!("{}\n", ALLOC_ITERS);
    let state_decl_allocs = allocations(root, "allocs_state", &alloc_expected);
    let state_decl_base_allocs = allocations(root, "allocs_state_baseline", &alloc_expected);
    let state_decl_extra_allocs = state_decl_allocs.saturating_sub(state_decl_base_allocs);
    if state_decl_extra_allocs != 0 {
        failures.push(format!(
            "delegated mutableStateOf declarations: {} allocations vs {} baseline ({} extra, expected 0)",
            state_decl_allocs, state_decl_base_allocs, state_decl_extra_allocs
        ));
    }

    let custom_decl_allocs = allocations(root, "allocs_custom", &alloc_expected);
    let custom_decl_base_allocs = allocations(root, "allocs_custom_baseline", &alloc_expected);
    let custom_decl_extra_allocs = custom_decl_allocs.saturating_sub(custom_decl_base_allocs);
    if custom_decl_extra_allocs != 0 {
        failures.push(format!(
            "delegated custom declarations with KProperty.name: {} allocations vs {} baseline ({} extra, expected 0)",
            custom_decl_allocs, custom_decl_base_allocs, custom_decl_extra_allocs
        ));
    }

    let others =
        reading.and_then(|earlier| machine_load::ProcessorTime::now()?.others_since(&earlier));
    machine_load::print_load("after the runs");

    println!(
        "\nProperty delegation benchmark (D6, {} build, {} runs):",
        build, RUNS
    );
    println!(
        "  delegated state read ({} iters): {:+.1} insns/iter (total {:.1} vs direct {:.1}), {:+.2} ns/iter, +{} allocs (bound: <= {:.1} insns, 0 allocs)",
        STATE_READ_ITERS,
        state_read_cost.instructions_per_iter,
        state_read_cost.total_instructions_per_iter,
        state_read_cost.baseline_instructions_per_iter,
        state_read_cost.nanoseconds_per_iter,
        state_read_extra_allocs,
        STATE_READ_BOUND
    );
    println!(
        "  delegated state decls ({} iters):    {} allocs vs {} baseline (+{} extra, bound: 0 extra)",
        ALLOC_ITERS, state_decl_allocs, state_decl_base_allocs, state_decl_extra_allocs
    );
    println!(
        "  delegated custom + KProperty ({} iters): {} allocs vs {} baseline (+{} extra, bound: 0 extra)",
        ALLOC_ITERS, custom_decl_allocs, custom_decl_base_allocs, custom_decl_extra_allocs
    );
    if let Some(others) = others {
        println!("  other processes CPU share: {:.1}%", others * 100.0);
    }

    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|v| v == "1") {
        assert!(
            failures.is_empty(),
            "property delegation timing bounds missed:\n  {}",
            failures.join("\n  ")
        );
    }
}
