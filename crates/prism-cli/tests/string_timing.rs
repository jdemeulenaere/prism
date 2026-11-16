//! The string benchmark (D24 of `strings-as-objects`): the cost of `s[i]`, sequential and at
//! random positions, over ASCII, Latin, CJK and emoji texts of 2,000 and 200,000 units; of a
//! share of a string against a share of an object; and, reported without a target, of a
//! `for` loop over a string's units, `substring`, a template, `==` on one object and on two
//! equal ones, and `Int.toString()`.
//!
//! Each figure is the wall time of `prism run` on a program doing the operation 20 million
//! times, less that of the same program without it, divided by the count: compilation and
//! startup cancel. The programs are generated into a temporary directory. The targets are the
//! models' (strings, "Positions Are Found in Bounded Time"): sequential `s[i]` at most 3 ns on
//! ASCII text and 20 ns on the others, random `s[i]` at most 45 ns on any text, and a share of
//! a string within 0.2 ns of a share of an object. The benchmark reports them; it fails nothing
//! on time alone.
//!
//! It is ignored by default, since a debug build or a busy machine says nothing about the cost.
//! Run it on a release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test string_timing -- --ignored --nocapture
//! ```

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const RUNS: usize = 5;
const OPERATIONS: u64 = 20_000_000;

const IMPORTS: &str = "import /prism/core\nimport /prism/text/pad\nimport /prism/text/substring\n";

/// The wall time of one `prism run` of `program`, in milliseconds, and its output.
fn run_once(directory: &Path, program: &str) -> (f64, String) {
    let start = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .args(["run", program])
        .current_dir(directory)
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
    (elapsed, String::from_utf8_lossy(&output.stdout).to_string())
}

/// The median wall time of the program `source`, in milliseconds, after a warming run.
fn median(directory: &Path, name: &str, source: &str) -> f64 {
    let file = format!("{}.prism", name);
    fs::write(directory.join(&file), source).unwrap();
    run_once(directory, &file);
    let mut times: Vec<f64> = (0..RUNS).map(|_| run_once(directory, &file).0).collect();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times[RUNS / 2]
}

/// Nanoseconds per operation of `measured` over `baseline`, each run `operations` times.
fn per_operation(
    directory: &Path,
    name: &str,
    measured: &str,
    baseline: &str,
    operations: u64,
) -> f64 {
    let with = median(directory, name, measured);
    let without = median(directory, &format!("{}_baseline", name), baseline);
    (with - without) * 1_000_000.0 / operations as f64
}

/// A program building the text `unit` repeated to `length` units, then running `body` `rounds`
/// times over `i` in the text's positions, sequential or by a linear congruential walk.
fn indexing(unit: &str, length: usize, random: bool, index: bool) -> String {
    let units = unit.encode_utf16().count();
    let rounds = OPERATIONS / length as u64;
    let step = if random {
        "        seed = (seed * 1103515245 + 12345) % 2147483648\n        val i = (seed % n.toLong()).toInt()\n"
    } else {
        "        val i = k\n"
    };
    let read = if index { "s[i].code" } else { "i" };
    let mut source = String::from(IMPORTS);
    let _ = write!(
        source,
        "fun main() {{\n    val s = \"{unit}\".repeat({repeat})\n    val n = s.length\n    var total = 0\n    var seed = 7L\n    var round = 0\n    while (round < {rounds}) {{\n        var k = 0\n        while (k < n) {{\n{step}            total += {read}\n            k += 1\n        }}\n        round += 1\n    }}\n    println(total)\n}}\n",
        repeat = length / units,
        step = step.replace("        ", "            "),
    );
    source
}

/// A program running `body` (with `i` the iteration and `total` an `Int` to add to)
/// `OPERATIONS` times after `setup`.
fn looped(setup: &str, body: &str) -> String {
    format!(
        "{IMPORTS}class Box(val n: Int)\nfun main() {{\n{setup}    var total = 0\n    var i = 0\n    while (i < {OPERATIONS}) {{\n{body}        i += 1\n    }}\n    println(total)\n}}\n"
    )
}

fn load() -> String {
    Command::new("sysctl")
        .args(["-n", "vm.loadavg"])
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default()
}

fn temporary_directory() -> PathBuf {
    let path = std::env::temp_dir().join(format!("prism_string_timing_{}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn string_operations() {
    let directory = temporary_directory();
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "string benchmark ({} build), load {} at the start",
        build,
        load()
    );
    let texts = [
        ("ASCII", "a"),
        ("Latin", "é"),
        ("CJK", "日"),
        ("emoji", "🚀"),
    ];
    let mut misses = Vec::new();
    for length in [2_000usize, 200_000] {
        for (kind, unit) in texts {
            for random in [false, true] {
                let name = format!(
                    "index_{}_{}_{}",
                    kind.to_lowercase(),
                    length,
                    if random { "random" } else { "sequential" }
                );
                let cost = per_operation(
                    &directory,
                    &name,
                    &indexing(unit, length, random, true),
                    &indexing(unit, length, random, false),
                    OPERATIONS / length as u64 * length as u64,
                );
                let target = match (random, kind) {
                    (true, _) => 45.0,
                    (false, "ASCII") => 3.0,
                    (false, _) => 20.0,
                };
                let verdict = if cost <= target { "met" } else { "missed" };
                if cost > target {
                    misses.push(name.clone());
                }
                println!(
                    "  s[i], {:<5} text of {:>7} units, {:<10}: {:>6.2} ns (target {} ns): {}",
                    kind,
                    length,
                    if random { "random" } else { "sequential" },
                    cost,
                    target,
                    verdict
                );
            }
        }
    }
    // A share of a string against a share of an object, each taken and released per
    // iteration, over the same loop reading through the place.
    let string_share = per_operation(
        &directory,
        "share_string",
        &looped(
            "    val s = 12345.toString()\n",
            "        val t = s\n        total += t.length\n",
        ),
        &looped(
            "    val s = 12345.toString()\n",
            "        total += s.length\n",
        ),
        OPERATIONS,
    );
    let object_share = per_operation(
        &directory,
        "share_object",
        &looped(
            "    val b = Box(5)\n",
            "        val t = b\n        total += t.n\n",
        ),
        &looped("    val b = Box(5)\n", "        total += b.n\n"),
        OPERATIONS,
    );
    let difference = string_share - object_share;
    println!(
        "  a share of a string {:.2} ns, of an object {:.2} ns: {:+.2} ns (target within 0.2 ns): {}",
        string_share,
        object_share,
        difference,
        if difference.abs() <= 0.2 { "met" } else { "missed" }
    );
    // Reported without a target.
    let base = looped(
        "    val s = \"0123456789abcdef\".repeat(4)\n",
        "        total += i % 7\n",
    );
    for (name, body) in [
        (
            "for_loop",
            "        for (c in s) {\n            total += c.code\n        }\n",
        ),
        (
            "substring",
            "        total += s.substring(i % 8, 40).length\n",
        ),
        ("template", "        total += \"n=$i, s=$s\".length\n"),
        (
            "equals_same",
            "        if (s == s) {\n            total += 1\n        }\n",
        ),
        ("int_to_string", "        total += i.toString().length\n"),
    ] {
        let measured = looped(
            "    val s = \"0123456789abcdef\".repeat(4)\n",
            &format!("{}        total += i % 7\n", body),
        );
        let cost = per_operation(&directory, name, &measured, &base, OPERATIONS);
        println!("  {:<14}: {:>7.2} ns", name, cost);
    }
    let equal = per_operation(
        &directory,
        "equals_equal",
        &looped(
            "    val s = \"0123456789abcdef\".repeat(4)\n    val t = \"0123456789abcdef\".repeat(4)\n",
            "        if (s == t) {\n            total += 1\n        }\n",
        ),
        &looped(
            "    val s = \"0123456789abcdef\".repeat(4)\n    val t = \"0123456789abcdef\".repeat(4)\n",
            "        total += 1\n",
        ),
        OPERATIONS,
    );
    println!(
        "  {:<14}: {:>7.2} ns (64 bytes, two objects)",
        "equals_equal", equal
    );
    println!("load {} at the end", load());
    if !misses.is_empty() {
        println!("missed: {}", misses.join(", "));
    }
    let _ = fs::remove_dir_all(&directory);
}
