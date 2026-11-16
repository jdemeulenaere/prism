//! The cold start of `prism run` in instructions (`example-apps`, "Cold Starts Are Bounded in
//! Instructions"; D5 and D14 of `precompiled-library`).
//!
//! Writes into a temporary workspace the todo app of `examples/apps/todo`, the same app whose
//! `main` first builds a `mutableListOf` (reported, not bounded), the same whose `main` builds a
//! list, a map and a set, and a file whose `main` prints one string. Each runs five times as
//! `prism run --timings --headless` without the build cache (`PRISM_CACHE=off`) and with
//! `PRISM_INSTRUCTION_STATS=1`; the benchmark prints each program's fewest instructions to
//! `main` and its time to `main` in that run. Instructions are the compiling thread's, which a
//! loaded machine does not move, so with `PRISM_ASSERT_TIMING=1` it fails above the bounds
//! whatever the load. The todo app's warm start (`todo-warm`: its own build cache, filled by one
//! run first) is reported beside them, not bounded.
//!
//! The figure is read from the line `timing: instructions to main <n>`, which `prism run` prints
//! only with both `--timings` and `PRISM_INSTRUCTION_STATS=1` (`prism help`, ENVIRONMENT): by hand,
//! `PRISM_CACHE=off PRISM_INSTRUCTION_STATS=1 prism run --timings --headless
//! examples/apps/todo/main.prism`.
//!
//! `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test cold_start_timing -- --ignored --nocapture`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The number of runs of each program; its figure is the fewest instructions among them.
const RUNS: usize = 5;

/// A program of the benchmark: its name, its bound in instructions to `main` (`None`:
/// reported only), and the edit of the todo app's `main.prism` that makes it, or the source of
/// a lone file.
struct Program {
    name: &'static str,
    bound: Option<u64>,
    files: Vec<(String, String)>,
    entry: &'static str,
    /// Whether it starts warm, from a build cache of its own that one run filled first.
    warm: bool,
}

/// The bounds in instructions to `main`: what the end of `precompiled-library` measured, the
/// larger of two runs of this benchmark (197.0 M, 238.2 M and 43.0 M, no library file parsed),
/// plus 5%, the owner's rule (its `design.md`, "Measured at the end of group 4"). Two runs
/// differ by 1 to 3%, mostly in the process's start before Rust's `main`, which also moves with
/// the environment: run by hand from a shell, the one-string program counts about 47.6 M.
/// Stopping point 1's bounds were 223 M, 281 M and 47 M; the design's projections for group 4
/// were 230 M, 280 M and 50 M.
const TODO_BOUND: u64 = 207_000_000;
const MAP_SET_BOUND: u64 = 250_000_000;
const PRINTLN_BOUND: u64 = 45_000_000;

fn todo_files(main: &str) -> Vec<(String, String)> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/apps/todo");
    let mut files: Vec<(String, String)> = ["model", "screen"]
        .iter()
        .map(|name| {
            let path = directory.join(format!("{}.prism", name));
            (
                format!("apps/todo/{}.prism", name),
                fs::read_to_string(&path).expect("the todo app's file"),
            )
        })
        .collect();
    files.push(("apps/todo/main.prism".to_string(), main.to_string()));
    files
}

/// The todo app's `main.prism` with `imports` added after its own and `statements` run first
/// in `main`.
fn todo_main(imports: &str, statements: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/apps/todo/main.prism");
    let source = fs::read_to_string(path).expect("the todo app's main");
    source
        .replacen("import screen\n", &format!("import screen\n{}", imports), 1)
        .replacen(
            "fun main() {\n",
            &format!("fun main() {{\n{}", statements),
            1,
        )
}

fn programs() -> Vec<Program> {
    vec![
        Program {
            name: "todo",
            bound: Some(TODO_BOUND),
            files: todo_files(&todo_main("", "")),
            entry: "apps/todo/main.prism",
            warm: false,
        },
        Program {
            name: "todo-warm",
            bound: None,
            files: todo_files(&todo_main("", "")),
            entry: "apps/todo/main.prism",
            warm: true,
        },
        Program {
            name: "list",
            bound: None,
            files: todo_files(&todo_main(
                "import /prism/collections/mutable_list_of\n",
                "    val list = mutableListOf(1, 2, 3)\n",
            )),
            entry: "apps/todo/main.prism",
            warm: false,
        },
        Program {
            name: "map-set",
            bound: Some(MAP_SET_BOUND),
            files: todo_files(&todo_main(
                "import /prism/core/pair\nimport /prism/collections/mutable_list_of\n\
                 import /prism/collections/map_of\nimport /prism/collections/set_of\n\
                 import /prism/collections/maps\nimport /prism/collections/set\nimport /prism/collections/collection\n",
                "    val list = mutableListOf(1, 2, 3)\n\
                 \x20   val map = mutableMapOf(Pair(\"a\", 1))\n    map.put(\"b\", 2)\n\
                 \x20   val set = mutableSetOf(\"x\")\n    set.add(\"y\")\n",
            )),
            entry: "apps/todo/main.prism",
            warm: false,
        },
        Program {
            name: "println",
            bound: Some(PRINTLN_BOUND),
            files: vec![(
                "hello/main.prism".to_string(),
                "package hello\nimport /prism/core\nfun main() { println(\"hello\") }\n"
                    .to_string(),
            )],
            entry: "hello/main.prism",
            warm: false,
        },
    ]
}

/// A temporary workspace holding `files`, removed and written again.
fn workspace(name: &str, files: &[(String, String)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "prism_cold_start_timing_{}_{}",
        std::process::id(),
        name
    ));
    let _ = fs::remove_dir_all(&root);
    for (path, source) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    root
}

/// The number after `label` in `text`.
fn number(text: &str, label: &str) -> Option<f64> {
    let line = text.lines().find(|line| line.starts_with(label))?;
    line[label.len()..].split_whitespace().next()?.parse().ok()
}

/// One run of `entry` in `root`, cold or from the build cache `root/cache` when `warm`: its
/// instructions and its milliseconds to `main`.
fn run(root: &Path, entry: &str, warm: bool) -> (u64, f64) {
    let cache = if warm {
        root.join("cache").into_os_string()
    } else {
        "off".into()
    };
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", cache)
        .env("PRISM_INSTRUCTION_STATS", "1")
        .args(["run", "--timings", "--headless", entry])
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}", stderr);
    let instructions = number(&stderr, "timing: instructions to main ")
        .unwrap_or_else(|| panic!("no instruction count in:\n{}", stderr));
    let milliseconds = number(&stderr, "timing: total to main ").expect("a time to main");
    (instructions as u64, milliseconds)
}

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn cold_starts_are_bounded_in_instructions() {
    let assert = std::env::var("PRISM_ASSERT_TIMING").is_ok_and(|value| value == "1");
    let programs = programs();
    let roots: Vec<PathBuf> = programs
        .iter()
        .map(|program| workspace(program.name, &program.files))
        .collect();
    // A build cache identifies `prism` by its executable only once the file is two seconds
    // old; a younger one is hashed by every run (about 90 M instructions), which the warm
    // figure would count. Wait until it has settled.
    let executable = Path::new(env!("CARGO_BIN_EXE_prism"));
    while fs::metadata(executable)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age < std::time::Duration::from_secs(3))
    {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // A warm program's cache is filled by one run first.
    for (program, root) in programs.iter().zip(&roots) {
        if program.warm {
            run(root, program.entry, true);
        }
    }
    let mut runs: Vec<Vec<(u64, f64)>> = vec![Vec::new(); programs.len()];
    // The programs take turns, so that a busy minute of the machine reaches all of them.
    for _ in 0..RUNS {
        for (index, program) in programs.iter().enumerate() {
            runs[index].push(run(&roots[index], program.entry, program.warm));
        }
    }
    let mut over = Vec::new();
    println!(
        "{:<10} {:>16} {:>14} {:>12}",
        "program", "instructions", "ms to main", "bound"
    );
    for (program, runs) in programs.iter().zip(&runs) {
        let (instructions, milliseconds) = *runs.iter().min_by_key(|(i, _)| *i).unwrap();
        let bound = program.bound.map_or("reported".to_string(), |bound| {
            format!("{:.1} M", bound as f64 / 1e6)
        });
        println!(
            "{:<10} {:>14.1} M {:>14.2} {:>12}",
            program.name,
            instructions as f64 / 1e6,
            milliseconds,
            bound
        );
        if program.bound.is_some_and(|bound| instructions > bound) {
            over.push(program.name);
        }
    }
    for root in roots {
        let _ = fs::remove_dir_all(root);
    }
    if assert {
        assert!(over.is_empty(), "over their bounds: {}", over.join(", "));
    }
}
