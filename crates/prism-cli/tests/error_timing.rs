//! The error benchmark (D17 of `error-unwinding`): what raised errors cost a program that never
//! raises, and what a raised error costs.
//!
//! - **Programs that never raise**: the instructions of `prism run` on naive `fib(40)`, a loop
//!   of 500 million small calls, a loop of 20 million iterations that allocate and call, and a
//!   loop of 300 million calls of a function value, the fewest of 16 runs (`/usr/bin/time -l`),
//!   against the figures [`PROGRAMS`] recorded with errors fatal, before they were raised
//!   (D16 of `error-unwinding`): targets of 2%, 2%, 6% and 2%. The fastest time is printed
//!   beside them. Where the system does not count a process's instructions, nothing is judged.
//! - **The protected call**: the instructions of a call of a compiled function of one word
//!   through the protected call's register form, over a direct call of it, from the thread's
//!   counters over ten million calls. Target: 50.
//! - **A raised error**: a Rust function calling generated code through the protected call, a
//!   million times, with an index out of range 2 and 22 frames below it, each frame holding a
//!   string, and releasing the error it gets; against the same calls returning normally.
//!   Targets: 20 ns to raise and release, 2.5 ns per frame left.
//!
//! Ignored by default; run it on a release build of an idle machine with
//!
//! ```text
//! cargo test --release -p prism-cli --test error_timing -- --ignored --nocapture
//! ```
//!
//! It fails on a figure over its target only with `PRISM_ASSERT_TIMING=1`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const RUNS: usize = 16;

/// The programs whose run time raised errors may change, with their output, their target growth
/// and the instructions of their `prism run` with errors fatal: the fewest of five runs of the
/// release binary of `0ae4db99` with `PRISM_ERROR_RETURNS=0`, before the switch went (D16 of
/// `error-unwinding`), on an Apple M-series machine (the figures count the compilation of the
/// program too).
const PROGRAMS: [(&str, &str, &str, f64, u64); 4] = [
    (
        "fib",
        "import /prism/core\nfun fib(n: Int): Int = if (n < 2) n else fib(n - 1) + fib(n - 2)\nfun main() { println(fib(40)) }\n",
        "102334155\n",
        0.02,
        8_505_315_451,
    ),
    (
        "calls",
        "import /prism/core\nfun step(x: Int, i: Int): Int = if (i < x) x - i else x + i\nfun main() {\n    var x = 0\n    for (i in 0..<500000000) x = step(x, i)\n    println(x)\n}\n",
        "",
        0.02,
        14_813_201_728,
    ),
    (
        "allocating-calls",
        "import /prism/collections/list_of\nimport /prism/core\nstruct Item { val title: String\n val tags: List<Int> }\nfun score(item: &Item): Int = item.title.length + item.tags.size\nfun first(item: &Item): Int = item.tags[0]\nfun weigh(item: &Item, bias: Int): Int = score(item) + first(item) + bias\nfun main() {\n    var total = 0\n    for (i in 0..<20000000) {\n        val item = Item(\"item\".clone(), listOf(i, 2, 3))\n        total = (total + weigh(item, i)) % 1000003\n    }\n    println(total)\n}\n",
        "",
        // A droppable value kept across calls is set and cleared each iteration: D17 and D19
        // of `error-unwinding` bound it at 6%.
        0.06,
        6_504_816_124,
    ),
    (
        "function-values",
        "import /prism/core\nfun apply(f: &(Int) -> Int, n: Int): Int {\n    var x = 0\n    for (i in 0..<n) x = f(x)\n    return x\n}\nfun main() {\n    val base = 3\n    println(apply({ x -> if (x > 1000000) x - 999983 else x + base }, 300000000))\n}\n",
        "",
        0.02,
        10_562_762_561,
    ),
];

/// A directory of its own for this run's programs.
fn directory() -> PathBuf {
    let root = std::env::temp_dir().join(format!("prism_error_timing_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// The wall time of one `prism run` of `file`, in milliseconds, and the instructions the process
/// ran, where `/usr/bin/time -l` counts them.
fn run_once(root: &Path, file: &str, expected: &str) -> (f64, Option<u64>) {
    let counted = Path::new("/usr/bin/time").exists() && cfg!(target_os = "macos");
    let mut command = match counted {
        true => {
            let mut command = Command::new("/usr/bin/time");
            command.arg("-l").arg(env!("CARGO_BIN_EXE_prism"));
            command
        }
        false => Command::new(env!("CARGO_BIN_EXE_prism")),
    };
    let start = Instant::now();
    let output = command
        .env("PRISM_CACHE", "off")
        .args(["run", file])
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(output.status.code(), Some(0), "{}", file);
    if !expected.is_empty() {
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{}",
            file
        );
    }
    let instructions = String::from_utf8_lossy(&output.stderr)
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_suffix("instructions retired")?
                .trim()
                .parse::<u64>()
                .ok()
        });
    (elapsed, instructions)
}

/// The raise rows run in a child, which calls generated code itself.
const CHILD: &str = "PRISM_ERROR_TIMING_CHILD";

/// The program whose `once` the boundary calls: `down` recurses `depth` frames, each holding a
/// string, to an element read of index `i % 3 + fail`.
const RAISING: &str = "import /prism/collections/list_of\nimport /prism/core\nfun pick(xs: &List<Int>, i: Int): Int = xs[i]\nfun down(xs: &List<Int>, i: Int, depth: Int): Int {\n    val label = \"frame\".clone()\n    val below = if (depth == 0) pick(xs, i) else down(xs, i, depth - 1)\n    return below + label.length\n}\nfun once(xs: &List<Int>, i: Int, depth: Int, fail: Int): Int = down(xs, i % 3 + fail, depth)\nfun ident(x: Int): Int = x\nfun main() {\n    val xs = listOf(1, 2, 3)\n    println(once(xs, 1, 0, 0) + ident(0))\n}\n";

/// In the child: the nanoseconds per call of `once` through `depth` frames, raising when
/// `fail`, the fastest of `RUNS` rounds of a million calls.
fn raise_rounds(root: &Path) {
    let compiled =
        prism_cli::compile_program(&root.join("raising.prism")).expect("the program compiles");
    let once = compiled
        .program
        .function_address("raising::once")
        .expect("once is linked");
    // `once` takes a list's address and three `Int`s and returns an `Int`, with the host's C
    // calling convention; it is called through the protected call, which gives the error it
    // raised (D7 of `error-unwinding`).
    let once = once as usize;
    let _role = prism_runtime::unwind::take_role();
    prism_runtime::start(Vec::new(), false);
    prism_runtime::unwind::reset();
    // A list of three elements, laid out as generated code lays it out.
    let elements: Box<[i64; 3]> = Box::new([1, 2, 3]);
    let list: [usize; 3] = [Box::into_raw(elements) as usize, 3, 3];
    // The protected call against a direct call of `ident`, in the instructions this thread
    // ran: the fewest of `RUNS` rounds of ten million calls each.
    let ident = compiled
        .program
        .function_address("raising::ident")
        .expect("ident is linked") as usize;
    // SAFETY: `ident` takes an `Int` and returns it.
    let direct: extern "C" fn(i32) -> i32 = unsafe { std::mem::transmute(ident) };
    let clock = prism_ui::thread_clock::ThreadClock::new();
    if clock.capabilities().instructions {
        const CALLS: u64 = 10_000_000;
        let counted = |protected: bool| -> u64 {
            let mut fewest = u64::MAX;
            for _ in 0..RUNS {
                let before = clock.now().expect("the thread's counters").instructions;
                for i in 0..CALLS {
                    if protected {
                        // SAFETY: `ident` takes one word.
                        let (error, result) =
                            unsafe { prism_runtime::unwind::protected_call1(ident, i) };
                        std::hint::black_box((error.is_error(), result));
                    } else {
                        std::hint::black_box(direct(std::hint::black_box(i as i32)));
                    }
                }
                let after = clock.now().expect("the thread's counters").instructions;
                fewest = fewest.min(after - before);
            }
            fewest
        };
        let (direct, protected) = (counted(false), counted(true));
        println!(
            "PROTECTED {:.1}",
            (protected as f64 - direct as f64) / CALLS as f64
        );
    }
    for (depth, label) in [(0, "2 frames"), (20, "22 frames")] {
        for fail in [0, 3] {
            let mut best = f64::MAX;
            for _ in 0..RUNS {
                let start = Instant::now();
                for i in 0..1_000_000i64 {
                    let mut arguments = [
                        list.as_ptr() as u64,
                        i as u64,
                        depth as u64,
                        fail as u64,
                        0,
                        0,
                        0,
                        0,
                    ];
                    // SAFETY: `once` takes four words.
                    let error =
                        unsafe { prism_runtime::unwind::protected_call(once, &mut arguments) };
                    if error.is_error() {
                        // SAFETY: the error word is the reference of a live error object.
                        unsafe { prism_runtime::prism_rt_object_release(error.0 as *mut u8) };
                    }
                }
                best = best.min(start.elapsed().as_secs_f64() * 1000.0);
            }
            println!("RAISE {} {} {:.3}", label, fail, best);
        }
    }
}

#[test]
#[ignore]
fn error_timing() {
    if std::env::var_os(CHILD).is_some() {
        raise_rounds(Path::new(&std::env::var(CHILD).unwrap()));
        return;
    }
    let assert = std::env::var_os("PRISM_ASSERT_TIMING").is_some();
    let root = directory();
    let mut failures = Vec::new();
    for (name, source, expected, target, recorded) in PROGRAMS {
        let file = format!("{}.prism", name.replace('-', "_"));
        std::fs::write(root.join(&file), source).unwrap();
        let (mut fastest, mut fewest) = (f64::MAX, None::<u64>);
        for _ in 0..RUNS {
            let (time, instructions) = run_once(&root, &file, expected);
            fastest = fastest.min(time);
            if let Some(instructions) = instructions {
                fewest = Some(fewest.map_or(instructions, |fewest| fewest.min(instructions)));
            }
        }
        match fewest {
            Some(fewest) => {
                let growth = fewest as f64 / recorded as f64 - 1.0;
                println!(
                    "{:<18} {:>8.1} ms  {:>14} instructions, {:+6.2}% of the recorded {} (target {:+.0}%)",
                    name,
                    fastest,
                    fewest,
                    growth * 100.0,
                    recorded,
                    target * 100.0
                );
                if growth > target {
                    failures.push(format!("{}: {:+.2}%", name, growth * 100.0));
                }
            }
            None => println!(
                "{:<18} {:>8.1} ms  (no instruction count: not judged)",
                name, fastest
            ),
        }
    }
    std::fs::write(root.join("raising.prism"), RAISING).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "error_timing", "--ignored", "--nocapture"])
        .env(CHILD, &root)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    let figure = |label: &str, fail: u32| -> f64 {
        text.lines()
            .find_map(|line| {
                let rest = line.strip_prefix("RAISE ")?.strip_prefix(label)?;
                let mut parts = rest.split_whitespace();
                (parts.next()? == fail.to_string()).then(|| parts.next()?.parse().ok())?
            })
            .unwrap_or_else(|| panic!("no figure {} {} in\n{}", label, fail, text))
    };
    // Milliseconds for a million calls are nanoseconds per call.
    let near = figure("2 frames", 3) - figure("2 frames", 0);
    let far = figure("22 frames", 3) - figure("22 frames", 0);
    let per_frame = (far - near) / 20.0;
    println!(
        "raise and release   {:>6.1} ns through 2 frames (target 20), {:>5.2} ns per frame left (target 2.5)",
        near, per_frame
    );
    if near > 20.0 {
        failures.push(format!("raise and release: {:.1} ns", near));
    }
    if per_frame > 2.5 {
        failures.push(format!("per frame: {:.2} ns", per_frame));
    }
    // The protected call over a direct call, in instructions (none where the platform does not
    // count them).
    if let Some(protected) = text.lines().find_map(|line| {
        line.strip_prefix("PROTECTED ")
            .and_then(|value| value.parse::<f64>().ok())
    }) {
        println!(
            "protected call      {:>6.1} instructions over a direct call (target 50)",
            protected
        );
        if protected > 50.0 {
            failures.push(format!("protected call: {:.1} instructions", protected));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    if assert {
        assert!(failures.is_empty(), "over target: {:?}", failures);
    }
}
