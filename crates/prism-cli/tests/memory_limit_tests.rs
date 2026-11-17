//! The memory ceiling of a `prism` process (`crates/prism-cli/src/memory_limit.rs`): a program
//! that grows without bound is ended with a message, so that a runaway run cannot take the
//! machine's memory. The first of these tests is the incident of 2026-11-16 in small.

use std::path::PathBuf;
use std::process::Command;

/// A program whose list grows until something stops it.
const RUNAWAY: &str = "package grow\n\nimport /prism/collections/mutable_list_of\nimport /prism/core\n\nfun main() {\n    val items = mutableListOf<Int>()\n    var i = 0\n    while (true) {\n        items.add(i)\n        i += 1\n    }\n}\n";

/// A program that ends on its own.
const SMALL: &str =
    "package grow\n\nimport /prism/core\n\nfun main() {\n    println(\"done\")\n}\n";

fn program(name: &str, source: &str) -> PathBuf {
    let directory = std::env::temp_dir()
        .join(format!(
            "prism_memory_limit_{}_{}",
            std::process::id(),
            name
        ))
        .join("grow");
    std::fs::create_dir_all(&directory).expect("a directory for the program");
    let path = directory.join("main.prism");
    std::fs::write(&path, source).expect("the program's source");
    path
}

fn run(path: &PathBuf, limit: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_prism"))
        .arg("run")
        .arg(path)
        .env("PRISM_MEMORY_LIMIT_MB", limit)
        .env("PRISM_CACHE", "off")
        .output()
        .expect("prism runs")
}

#[test]
fn a_program_that_grows_without_bound_is_stopped_at_the_limit() {
    let output = run(&program("runaway", RUNAWAY), "64");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(137), "{}", stderr);
    assert!(
        stderr.contains("used more than 64 MB of memory and was stopped"),
        "{}",
        stderr
    );
    assert!(stderr.contains("PRISM_MEMORY_LIMIT_MB"), "{}", stderr);
}

#[test]
fn a_program_within_the_limit_is_not_touched() {
    let output = run(&program("small", SMALL), "64");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "done\n");
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
}

#[test]
fn a_limit_that_is_not_a_number_keeps_the_default_and_says_so() {
    let output = run(&program("unparsed", SMALL), "plenty");
    assert_eq!(output.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("is not a number of megabytes"),
        "{}",
        stderr
    );
}
