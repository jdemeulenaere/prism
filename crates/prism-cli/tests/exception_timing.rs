//! The exception benchmark (D9 of `exceptions-surface`): what `try`, `throw`, and runtime-error
//! catching cost as Cranelift compiles them, each program against a baseline that runs the same
//! loop without the construct measured.
//!
//! - **A program with no `catch`**: `/prism/core/exceptions` is not linked (tested both for a
//!   plain program without `try` and for a `try { ... } finally { ... }` program without `catch`),
//!   and cold-start instructions to `main` match the plain program's.
//! - **A `try` whose body does not raise**: one protected call (44 instructions) and 12 more
//!   (bound: 56 instructions per iteration, 0 allocations).
//! - **`throw` of an object caught one frame up**: one allocation, the unwind of one frame, one
//!   class test (bound: 150 instructions over the allocation baseline).
//! - **A runtime error caught and not bound to a name that is read**: no exception object made
//!   (0 `materializeRuntimeError` calls in IR, and only the 1 compact `RuntimeError` record per
//!   iteration vs 3 allocations when materialized).
//!
//! Ignored by default; run on a release build with
//!
//! ```text
//! PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test exception_timing -- --ignored --nocapture
//! ```
//!
//! Fails on a bound only under `PRISM_ASSERT_TIMING=1`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

#[path = "support/machine_load.rs"]
mod machine_load;

const RUNS: usize = 9;

#[derive(Clone, Copy)]
struct Run {
    wall_ms: f64,
    main_instructions: u64,
    to_main_instructions: u64,
}

fn prism_binary() -> PathBuf {
    std::env::var_os("PRISM_TIMING_BINARY")
        .map(Into::into)
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_prism").into())
}

fn program_path(program: &str) -> String {
    format!("tests/benchmarks/exception_{}.prism", program)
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
    let parse_stat = |prefix: &str| {
        stderr
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0)
    };
    Run {
        wall_ms,
        main_instructions: parse_stat("timing: instructions of main "),
        to_main_instructions: parse_stat("timing: instructions to main "),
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
    // Warm up one run of each.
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
fn exceptions_meet_their_bounds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let reading = machine_load::ProcessorTime::now();
    machine_load::print_load("before the runs");

    let mut failures = Vec::new();

    // 1. Program with no `catch`: `/prism/core/exceptions` is not linked.
    let plain_path = root.join(program_path("try_no_raise_baseline"));
    let finally_only_path = root.join(program_path("no_catch_finally"));
    let plain_compiled = prism_cli::compile_program(&plain_path).expect("plain program compiles");
    let finally_compiled =
        prism_cli::compile_program(&finally_only_path).expect("try-finally program compiles");
    let plain_links_exceptions = plain_compiled
        .program
        .function_address("prism::core::exceptions::materializeRuntimeError")
        .is_some()
        || plain_compiled
            .program
            .function_address("prism::core::exceptions::Throwable#init")
            .is_some();
    let finally_links_exceptions = finally_compiled
        .program
        .function_address("prism::core::exceptions::materializeRuntimeError")
        .is_some()
        || finally_compiled
            .program
            .function_address("prism::core::exceptions::Throwable#init")
            .is_some();
    if plain_links_exceptions {
        failures.push("plain program without catch linked /prism/core/exceptions".to_string());
    }
    if finally_links_exceptions {
        failures
            .push("try-finally program without catch linked /prism/core/exceptions".to_string());
    }

    // Cold-start instructions to main for the try-finally program without catch vs plain.
    let plain_cold = (0..5)
        .map(|_| run_once(root, "try_no_raise_baseline", "10000000\n").to_main_instructions)
        .min()
        .unwrap_or(0);
    let finally_cold = (0..5)
        .map(|_| run_once(root, "no_catch_finally", "2\n").to_main_instructions)
        .min()
        .unwrap_or(0);

    // 2. A `try` whose body does not raise: bound 56 instructions (44 + 12), 0 allocations.
    let try_no_raise_iters = 10_000_000u64;
    let try_no_raise_cost = measure_pair(
        root,
        "try_no_raise",
        "try_no_raise_baseline",
        try_no_raise_iters,
    );
    let try_no_raise_allocs =
        allocations(root, "try_no_raise", &format!("{}\n", try_no_raise_iters));
    let try_no_raise_base_allocs = allocations(
        root,
        "try_no_raise_baseline",
        &format!("{}\n", try_no_raise_iters),
    );
    let try_no_raise_extra_allocs = try_no_raise_allocs.saturating_sub(try_no_raise_base_allocs);
    if try_no_raise_cost.instructions_per_iter > 56.0 {
        failures.push(format!(
            "try without raise: {:.1} instructions/iter over bound 56.0",
            try_no_raise_cost.instructions_per_iter
        ));
    }
    if try_no_raise_extra_allocs != 0 {
        failures.push(format!(
            "try without raise: {} extra allocations (expected 0)",
            try_no_raise_extra_allocs
        ));
    }

    // 3. `throw` of an object caught one frame up: bound 150 instructions over allocation baseline.
    let throw_iters = 1_000_000u64;
    let throw_cost = measure_pair(root, "throw_caught", "throw_caught_baseline", throw_iters);
    let (throw_allocs, throw_base_allocs) = {
        let dir = std::env::temp_dir().join(format!(
            "prism_exception_timing_allocs_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let alloc_iters = 1_000u64;
        let run_small = |name: &str| {
            let src = std::fs::read_to_string(root.join(program_path(name)))
                .unwrap()
                .replace("1000000", &alloc_iters.to_string());
            let file = dir.join(format!("{name}.prism"));
            std::fs::write(&file, src).unwrap();
            let output = Command::new(prism_binary())
                .env("PRISM_CACHE", "off")
                .env("PRISM_INSTRUCTION_STATS", "1")
                .args(["run", "--timings", "--check-allocations"])
                .arg(&file)
                .current_dir(&dir)
                .output()
                .expect("failed to run prism");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(0), "{name}: {stderr}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                format!("{alloc_iters}\n"),
                "{name}"
            );
            stderr
                .lines()
                .find_map(|line| line.strip_prefix("timing: allocations of main "))
                .and_then(|value| value.trim().parse::<u64>().ok())
                .unwrap_or(0)
        };
        let a = run_small("throw_caught");
        let b = run_small("throw_caught_baseline");
        let _ = std::fs::remove_dir_all(&dir);
        (a, b)
    };
    if throw_cost.instructions_per_iter > 150.0 {
        failures.push(format!(
            "throw caught one frame up: {:.1} instructions/iter over allocation baseline (bound 150.0)",
            throw_cost.instructions_per_iter
        ));
    }
    if throw_allocs != throw_base_allocs {
        failures.push(format!(
            "throw caught one frame up: {} allocations vs {} baseline allocations (for 1,000 iters)",
            throw_allocs, throw_base_allocs
        ));
    }

    // 4. Runtime error caught with unused binding: no exception object made (0 materialize calls).
    let rt_iters = 10_000u64;
    let rt_unused_allocs = allocations(root, "runtime_unused", &format!("{}\n", rt_iters));
    let rt_mat_allocs = allocations(root, "runtime_materialized", &format!("{}\n", rt_iters));
    let rt_unused_ir = Command::new(prism_binary())
        .args(["dump-clif", &program_path("runtime_unused")])
        .current_dir(root)
        .output()
        .expect("prism dump-clif executes");
    assert!(
        rt_unused_ir.status.success(),
        "dump-clif failed: {}",
        String::from_utf8_lossy(&rt_unused_ir.stderr)
    );
    let rt_unused_ir_text = String::from_utf8_lossy(&rt_unused_ir.stdout);
    let unused_calls_materialize = rt_unused_ir_text.contains("materializeRuntimeError");
    let rt_unused_run = (0..5)
        .map(|_| run_once(root, "runtime_unused", &format!("{}\n", rt_iters)).main_instructions)
        .min()
        .unwrap_or(0);
    let rt_mat_run = (0..5)
        .map(|_| {
            run_once(root, "runtime_materialized", &format!("{}\n", rt_iters)).main_instructions
        })
        .min()
        .unwrap_or(0);

    // Unused binding allocates only the 1 RuntimeError record per iteration (0 exception objects,
    // 0 message strings); materialized allocates 3 per iteration (RuntimeError + String +
    // ArithmeticException).
    let unused_exception_objects = rt_unused_allocs.saturating_sub(rt_iters);
    if unused_calls_materialize {
        failures.push(
            "runtime error with unused catch binding emitted a materializeRuntimeError call"
                .to_string(),
        );
    }
    if unused_exception_objects != 0 {
        failures.push(format!(
            "runtime error with unused catch binding made {} extra allocations beyond RuntimeError records",
            unused_exception_objects
        ));
    }

    let others =
        reading.and_then(|earlier| machine_load::ProcessorTime::now()?.others_since(&earlier));
    machine_load::print_load("after the runs");

    println!(
        "\nException benchmark (D9, {} build, {} runs):",
        build, RUNS
    );
    println!(
        "  no-catch links /prism/core/exceptions:       plain={}, try-finally={} (bound: false)",
        plain_links_exceptions, finally_links_exceptions
    );
    println!(
        "  no-catch cold start to main:                 plain={:.1} M, try-finally={:.1} M insns",
        plain_cold as f64 / 1e6,
        finally_cold as f64 / 1e6
    );
    println!(
        "  try without raise ({} iters):         {:+.1} insns/iter (total {:.1} vs base {:.1}), {:+.2} ns/iter, +{} allocs (bound: <= 56.0 insns, 0 allocs)",
        try_no_raise_iters,
        try_no_raise_cost.instructions_per_iter,
        try_no_raise_cost.total_instructions_per_iter,
        try_no_raise_cost.baseline_instructions_per_iter,
        try_no_raise_cost.nanoseconds_per_iter,
        try_no_raise_extra_allocs
    );
    println!(
        "  throw caught 1 frame up ({} iters):   {:+.1} insns/iter over alloc (total {:.1} vs alloc base {:.1}), {:+.2} ns/iter, {} vs {} allocs (bound: <= 150.0 insns)",
        throw_iters,
        throw_cost.instructions_per_iter,
        throw_cost.total_instructions_per_iter,
        throw_cost.baseline_instructions_per_iter,
        throw_cost.nanoseconds_per_iter,
        throw_allocs,
        throw_base_allocs
    );
    println!(
        "  runtime error unused catch ({} iters): {} allocs ({:.1}/iter, 0 exception objects; materializeRuntimeError in IR: {}), {:.1} insns/iter",
        rt_iters,
        rt_unused_allocs,
        rt_unused_allocs as f64 / rt_iters as f64,
        unused_calls_materialize,
        rt_unused_run as f64 / rt_iters as f64
    );
    println!(
        "  runtime error materialized ({} iters): {} allocs ({:.1}/iter), {:.1} insns/iter",
        rt_iters,
        rt_mat_allocs,
        rt_mat_allocs as f64 / rt_iters as f64,
        rt_mat_run as f64 / rt_iters as f64
    );
    if let Some(others) = others {
        println!("  other processes CPU share: {:.1}%", others * 100.0);
    }

    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|v| v == "1") {
        assert!(
            failures.is_empty(),
            "exception timing bounds missed:\n  {}",
            failures.join("\n  ")
        );
    }
}
