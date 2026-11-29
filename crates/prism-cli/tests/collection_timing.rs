//! The collections benchmark (D20 of `kotlin-collections`): what the operations of Kotlin's
//! collections cost as Cranelift compiles them, each program against a baseline that runs the
//! same loops without the operation.
//!
//! - `add` of an `Int`, amortized (target 3 ns); `xs[i]` on an `ArrayList` reached as a
//!   `List<Int>` and `MutableList<Int>` (1.2 ns, the inline `get` of D7); a `for` over an
//!   `ArrayList` reached as `List`, `MutableList`, `Collection`, `Iterable` and `ArrayList`
//!   (1.0 ns an element, the index form of D6), over a list of the program's (10 ns, the
//!   protocol) and over a `LinkedHashSet` (10 ns);
//! - `map` and `filter` over 1,000 `Int`s (6 ns an element each);
//! - map `get` of 8-byte `String` keys equal but not identical to the stored ones (25 ns) and
//!   of `Int` keys (5 ns), with Rust's `HashMap::get` measured in this process; `put` of a new
//!   key, 1,000 into each new map, growth included, at most twice Rust's `HashMap` insert
//!   measured in this process (the yardstick);
//! - a `Comparable<Int>` `compareTo` call through the interface (1.5 ns);
//! - a million `add`s to a `mutableListOf` and their sum, `list_timing`'s program on Kotlin's
//!   list (12 ms, startup included);
//! - the loops' allocations, under the allocation check: none for a loop over an `ArrayList`
//!   through any type, one iterator per loop over the program's list and over a `LinkedHashSet`
//!   (the `collections` scenario "A loop over a list allocates nothing").
//!
//! Each cost is read two ways: by **instructions**, the instructions of `main`'s thread
//! (`--timings` with `PRISM_INSTRUCTION_STATS`), the least of the runs, which a loaded machine
//! does not move; and by **wall time**, the difference of the medians of interleaved runs, with
//! the machine's load beside it. The targets are in nanoseconds on the reference machine (M4
//! Pro): a wall-clock figure over its target on a busy machine is undecided, not missed.
//!
//! It is ignored by default. Run it on a release build, on an idle machine, with
//!
//! ```text
//! cargo test --release -p prism-cli --test collection_timing -- --ignored --nocapture
//! ```
//!
//! It fails on a target only under `PRISM_ASSERT_TIMING=1`, on the medians, and never on an
//! undecided figure.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

#[path = "support/machine_load.rs"]
mod machine_load;

const RUNS: usize = 11;

/// One run of a program: its wall time in milliseconds, the instructions of `main`'s thread,
/// and the time to `main` in milliseconds.
#[derive(Clone, Copy)]
struct Run {
    wall: f64,
    instructions: u64,
    to_main: f64,
}

fn run_once(root: &Path, program: &str, expected: u64) -> Run {
    let start = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .env("PRISM_INSTRUCTION_STATS", "1")
        .args(["run", "--timings", program])
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let wall = start.elapsed().as_secs_f64() * 1000.0;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}: {}", program, stderr);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{}\n", expected),
        "{}",
        program
    );
    let field = |prefix: &str| {
        stderr
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .map(|value| value.trim().trim_end_matches(" ms").to_string())
    };
    Run {
        wall,
        instructions: field("timing: instructions of main ")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        to_main: field("timing: total to main ")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0.0),
    }
}

/// The allocations `main` made, under the allocation check.
fn allocations(root: &Path, program: &str) -> u64 {
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .env("PRISM_INSTRUCTION_STATS", "1")
        .args(["run", "--timings", "--check-allocations", program])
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

/// The figures of a program over the runs: the median wall time, the least instructions, the
/// median time to `main`.
#[derive(Clone, Copy)]
struct Figures {
    wall: f64,
    instructions: u64,
    to_main: f64,
}

/// The figures of each of `programs` (names under `tests/benchmarks/`), run in turn [`RUNS`]
/// times after a warming run each, each printing `expected`.
fn measure(root: &Path, programs: &[&str], expected: u64) -> Vec<Figures> {
    let paths: Vec<String> = programs
        .iter()
        .map(|program| format!("tests/benchmarks/{}.prism", program))
        .collect();
    for path in &paths {
        run_once(root, path, expected);
    }
    let mut runs = vec![Vec::with_capacity(RUNS); paths.len()];
    for _ in 0..RUNS {
        for (index, path) in paths.iter().enumerate() {
            runs[index].push(run_once(root, path, expected));
        }
    }
    runs.into_iter()
        .map(|runs| {
            let mut walls: Vec<f64> = runs.iter().map(|run| run.wall).collect();
            walls.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let mut to_main: Vec<f64> = runs.iter().map(|run| run.to_main).collect();
            to_main.sort_by(|a, b| a.partial_cmp(b).unwrap());
            Figures {
                wall: walls[RUNS / 2],
                instructions: runs.iter().map(|run| run.instructions).min().unwrap_or(0),
                to_main: to_main[RUNS / 2],
            }
        })
        .collect()
}

/// A cost per operation over a baseline: nanoseconds of wall time, and instructions.
struct Cost {
    nanoseconds: f64,
    instructions: f64,
}

fn cost(program: Figures, baseline: Figures, operations: u64) -> Cost {
    Cost {
        nanoseconds: (program.wall - baseline.wall) * 1_000_000.0 / operations as f64,
        instructions: (program.instructions as f64 - baseline.instructions as f64)
            / operations as f64,
    }
}

/// Rust's `HashMap` insert of a new key, 1,000 into each new map, growth included: the
/// yardstick of `put`, in nanoseconds, the best of five.
fn yardstick<K: std::hash::Hash + Eq + Clone>(keys: &[K]) -> f64 {
    let rounds = 1000;
    (0..5)
        .map(|_| {
            let start = Instant::now();
            let mut total = 0;
            for _ in 0..rounds {
                let mut map: HashMap<K, usize> = HashMap::new();
                for (index, key) in keys.iter().enumerate() {
                    map.insert(key.clone(), index);
                }
                total += std::hint::black_box(map.len());
            }
            assert_eq!(total, rounds * keys.len());
            start.elapsed().as_secs_f64() * 1e9 / (rounds * keys.len()) as f64
        })
        .fold(f64::INFINITY, f64::min)
}

/// Rust's `HashMap` lookup of 1,000 present keys using distinct query values: the yardstick
/// beside `get`, in nanoseconds, the best of five.
fn yardstick_get<K: std::hash::Hash + Eq + Clone>(stored: &[K], queries: &[K]) -> f64 {
    let mut map: HashMap<K, usize> = HashMap::new();
    for (index, key) in stored.iter().enumerate() {
        map.insert(key.clone(), index);
    }
    let rounds = 1000;
    (0..5)
        .map(|_| {
            let start = Instant::now();
            let mut total = 0usize;
            let map = std::hint::black_box(&map);
            let queries = std::hint::black_box(queries);
            for _ in 0..rounds {
                for key in queries {
                    if let Some(&value) = map.get(key) {
                        total += value;
                    }
                }
            }
            std::hint::black_box(total);
            start.elapsed().as_secs_f64() * 1e9 / (rounds * queries.len()) as f64
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn collection_operations_meet_their_targets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let reading = machine_load::ProcessorTime::now();
    machine_load::print_load("before the runs");
    let mut rows: Vec<(String, Cost, f64)> = Vec::new();

    let adds = measure(
        root,
        &["collection_adds", "collection_adds_baseline"],
        10_000_000,
    );
    rows.push((
        "add of an Int, amortized".into(),
        cost(adds[0], adds[1], 10_000_000),
        3.0,
    ));

    let gets = measure(
        root,
        &[
            "collection_get_list",
            "collection_get",
            "collection_get_baseline",
        ],
        10_000_000,
    );
    rows.push((
        "xs[i] on an ArrayList through List<Int>".into(),
        cost(gets[0], gets[2], 10_000_000),
        1.2,
    ));
    rows.push((
        "xs[i] on an ArrayList through MutableList<Int>".into(),
        cost(gets[1], gets[2], 10_000_000),
        1.2,
    ));

    let loops = measure(
        root,
        &[
            "collection_for_baseline",
            "collection_for_read_only_list",
            "collection_for_list",
            "collection_for_collection",
            "collection_for_iterable",
            "collection_for_array_list",
            "collection_for_other",
        ],
        10_000_000,
    );
    for (index, through) in ["List", "MutableList", "Collection", "Iterable", "ArrayList"]
        .iter()
        .enumerate()
    {
        rows.push((
            format!("for over an ArrayList through {}, an element", through),
            cost(loops[index + 1], loops[0], 10_000_000),
            1.0,
        ));
    }
    rows.push((
        "for over a list of the program's (the protocol), an element".into(),
        cost(loops[6], loops[0], 10_000_000),
        10.0,
    ));

    let set_loops = measure(
        root,
        &["collection_for_set", "collection_for_set_baseline"],
        10_000_000,
    );
    rows.push((
        "for over a LinkedHashSet, an element".into(),
        cost(set_loops[0], set_loops[1], 10_000_000),
        10.0,
    ));

    let map_ops = measure(
        root,
        &["collection_map", "collection_map_baseline"],
        5_000_000,
    );
    rows.push((
        "map over 1,000 Ints, an element".into(),
        cost(map_ops[0], map_ops[1], 5_000_000),
        6.0,
    ));

    let filter_ops = measure(
        root,
        &["collection_filter", "collection_filter_baseline"],
        5_000_000,
    );
    rows.push((
        "filter over 1,000 Ints, an element".into(),
        cost(filter_ops[0], filter_ops[1], 5_000_000),
        6.0,
    ));

    let string_keys: Vec<String> = (0..1000).map(|i| format!("k{}", 1_000_000 + i)).collect();
    let string_queries: Vec<String> = (0..1000).map(|i| format!("k{}", 1_000_000 + i)).collect();
    let int_keys: Vec<i32> = (0..1000).map(|i| i * 7).collect();
    let string_get_yardstick = yardstick_get(&string_keys, &string_queries);
    let int_get_yardstick = yardstick_get(&int_keys, &int_keys);
    let string_gets = measure(
        root,
        &[
            "collection_map_get_strings",
            "collection_map_get_strings_baseline",
        ],
        1_000_000,
    );
    rows.push((
        format!(
            "map get, 8-byte String keys (Rust's HashMap {:.1} ns)",
            string_get_yardstick
        ),
        cost(string_gets[0], string_gets[1], 1_000_000),
        25.0,
    ));
    let int_gets = measure(
        root,
        &[
            "collection_map_get_ints",
            "collection_map_get_ints_baseline",
        ],
        10_000_000,
    );
    rows.push((
        format!(
            "map get, Int keys (Rust's HashMap {:.1} ns)",
            int_get_yardstick
        ),
        cost(int_gets[0], int_gets[1], 10_000_000),
        5.0,
    ));

    let string_yardstick = yardstick(&string_keys);
    let int_yardstick = yardstick(&int_keys);
    let string_puts = measure(
        root,
        &[
            "collection_map_put_strings",
            "collection_map_put_strings_baseline",
        ],
        1_000_000,
    );
    rows.push((
        format!(
            "map put of a new String key (Rust's HashMap {:.1} ns)",
            string_yardstick
        ),
        cost(string_puts[0], string_puts[1], 1_000_000),
        2.0 * string_yardstick,
    ));
    let int_puts = measure(
        root,
        &[
            "collection_map_put_ints",
            "collection_map_put_ints_baseline",
        ],
        1_000_000,
    );
    rows.push((
        format!(
            "map put of a new Int key (Rust's HashMap {:.1} ns)",
            int_yardstick
        ),
        cost(int_puts[0], int_puts[1], 1_000_000),
        2.0 * int_yardstick,
    ));

    let comparable = measure(
        root,
        &["collection_comparable", "collection_comparable_baseline"],
        10_000_000,
    );
    rows.push((
        "Comparable<Int> compareTo call".into(),
        cost(comparable[0], comparable[1], 10_000_000),
        1.5,
    ));

    let million = measure(root, &["collection_million"], 1_000_000)[0];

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
    for (name, cost, target) in &rows {
        let verdict = if cost.nanoseconds <= *target {
            "met"
        } else if busy {
            "undecided (busy machine)"
        } else {
            misses.push(format!(
                "{}: {:.2} ns over {:.1} ns",
                name, cost.nanoseconds, target
            ));
            "MISSED"
        };
        println!(
            "  {}: {:.1} instructions, {:.2} ns (target {:.1} ns): {}",
            name, cost.instructions, cost.nanoseconds, target, verdict
        );
    }
    let million_verdict = if million.wall <= 12.0 {
        "met"
    } else if busy {
        "undecided (busy machine)"
    } else {
        misses.push(format!(
            "a million adds and a sum: {:.1} ms over 12 ms",
            million.wall
        ));
        "MISSED"
    };
    println!(
        "  a million adds and a sum: {:.1} ms, startup included ({:.1} ms to main, {} instructions of main; target 12 ms): {}",
        million.wall, million.to_main, million.instructions, million_verdict
    );

    // The scenario "A loop over a list allocates nothing": a loop over an `ArrayList` through
    // any type allocates what the range loop does, the protocol and a `LinkedHashSet` one
    // iterator per loop.
    let baseline = allocations(root, "tests/benchmarks/collection_for_baseline.prism");
    for program in [
        "collection_for_read_only_list",
        "collection_for_list",
        "collection_for_collection",
        "collection_for_iterable",
        "collection_for_array_list",
    ] {
        let made = allocations(root, &format!("tests/benchmarks/{}.prism", program));
        assert_eq!(made, baseline, "{} allocates in its loops", program);
    }
    let other = allocations(root, "tests/benchmarks/collection_for_other.prism");
    let set_baseline = allocations(root, "tests/benchmarks/collection_for_set_baseline.prism");
    let set_made = allocations(root, "tests/benchmarks/collection_for_set.prism");
    println!(
        "  allocations: {} for each loop over an ArrayList and for the range loop, {} more for the program's list and its 10,000 loops, {} more for LinkedHashSet's 10,000 loops",
        baseline,
        other - baseline,
        set_made - set_baseline,
    );
    // The program's list itself, and one iterator per loop.
    assert_eq!(other - baseline, 10_001, "one iterator per protocol loop");
    assert_eq!(
        set_made - set_baseline,
        10_000,
        "one iterator per LinkedHashSet loop"
    );

    if std::env::var("PRISM_ASSERT_TIMING").is_ok_and(|value| value == "1") {
        assert!(misses.is_empty(), "missed: {}", misses.join("; "));
    }
}
