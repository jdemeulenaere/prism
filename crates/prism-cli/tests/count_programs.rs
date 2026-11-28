//! The aliasing generator of `count-optimizer` (D9, "The aliasing generator"): programs whose
//! arguments and reads are overwritten exactly where a wrong count removal would free them.
//!
//! Each program declares classes with `val` and `var` properties of class type, then runs
//! hazards drawn from a seed: a callee that assigns the property its argument was read from,
//! one that clears the list its argument is an element of, a lambda the callee calls that
//! assigns the captured `var` its argument was read from, a write of an argument's root in a
//! later argument, a `val` path through a `var` property replaced during the call, a property
//! read into a local and then overwritten, a property written and read at once in a loop, and
//! a release whose drop changes what is read next. Each prints what it read after the
//! overwrite. The generator computes what each line must be (its oracle), and every program
//! runs under `--check-allocations`, whose quarantine fills freed memory, in the default mode
//! and with `PRISM_COUNTS=naive`: both must print the oracle's lines, exit with 0 and report
//! nothing.
//!
//! A fixed set of seeds runs in the suite (`PRISM_FUZZ_PROGRAMS`, default 200, five hazards
//! of a seed each, several seeds in a program). `PRISM_FUZZ_SECONDS=<n>` runs new seeds for
//! `n` seconds from `PRISM_FUZZ_SEED` (default: the time); `PRISM_FUZZ_ONE_COUNTS=<seed>`
//! prints one seed's program and its runs. A failure names its seed and keeps its program
//! under the test's temporary directory.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A deterministic generator (xorshift), so that a failure names the seed that reproduces it.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    /// A small positive id, distinct enough to tell objects apart in the output.
    fn id(&mut self) -> i64 {
        1 + self.below(90) as i64
    }
}

const CLASSES: &str = "import /prism/collections/mutable_list_of
import /prism/core

class Child(val id: Int)

class Holder(var child: Child, val fixed: Child)

class Chain(var holder: Holder, val stable: Holder)

class Hook(val id: Int, val holder: Holder)

class Named(var name: String)

class Dropper(owner: Holder) {
    val tag: Int = owner.fixed.id + 1
}

fun peekFixed(h: &Holder): &Child = &h.fixed

fun two(a: Child, b: Int): Int = a.id * 100 + b

fun callThen(f: () -> Unit, c: Child): Int {
    f()
    return c.id
}
";

/// The hazards of one seed: the declarations they add, the statements they add to `main`, and
/// the lines those print.
#[derive(Default)]
struct Program {
    declarations: String,
    main: String,
    expected: Vec<i64>,
}

/// Adds the hazards of `seed` to `program`, its names suffixed with `seed`.
fn hazards(seed: u64, program: &mut Program) {
    let mut rng = Rng::new(seed);
    let s = seed;
    for k in 0..5 {
        let (a, b, c) = (rng.id(), rng.id(), rng.id());
        let n = format!("{}_{}", s, k);
        let declarations = &mut program.declarations;
        let main = &mut program.main;
        let expected = &mut program.expected;
        match rng.below(17) {
            // A callee assigns the property its argument was read from.
            0 => {
                writeln!(
                    declarations,
                    "fun replace{n}(h: Holder, c: Child): Int {{\n    h.child = Child({c})\n    return c.id\n}}"
                )
                .unwrap();
                writeln!(
                    main,
                    "    val h{n} = Holder(Child({a}), Child({b}))\n    println(replace{n}(h{n}, h{n}.child))\n    println(h{n}.child.id)"
                )
                .unwrap();
                expected.extend([a, c]);
            }
            // A callee clears the list its argument is an element of.
            1 => {
                writeln!(
                    declarations,
                    "fun clearing{n}(xs: MutableList<Child>, c: Child): Int {{\n    xs.clear()\n    return c.id\n}}"
                )
                .unwrap();
                let index = rng.below(2);
                writeln!(
                    main,
                    "    val xs{n} = mutableListOf(Child({a}), Child({b}))\n    println(clearing{n}(xs{n}, xs{n}[{index}]))\n    println(xs{n}.size)"
                )
                .unwrap();
                expected.extend([if index == 0 { a } else { b }, 0]);
            }
            // A lambda the callee calls assigns the property of a captured object the argument
            // was read from (the borrow checker rejects a captured `var` local used beside the
            // lambda that assigns it, E5003).
            2 => {
                writeln!(
                    main,
                    "    val cell{n} = Holder(Child({a}), Child({c}))\n    println(callThen({{ cell{n}.child = Child({b}) }}, cell{n}.child))\n    println(cell{n}.child.id)"
                )
                .unwrap();
                expected.extend([a, b]);
            }
            // A later argument writes the root of an earlier one.
            3 => {
                let taken = rng.below(2) == 0;
                writeln!(
                    main,
                    "    var w{n} = Child({a})\n    val flag{n} = {}\n    println(two(w{n}, if (flag{n}) {{\n        w{n} = Child({b})\n        1\n    }} else 0))\n    println(w{n}.id)",
                    if taken { "true" } else { "false" }
                )
                .unwrap();
                expected.extend([a * 100 + i64::from(taken), if taken { b } else { a }]);
            }
            // A `val` path through a `var` property replaced during the call.
            4 => {
                writeln!(
                    declarations,
                    "fun deep{n}(ch: Chain, c: Child): Int {{\n    ch.holder = Holder(Child({c}), Child({c}))\n    return c.id\n}}"
                )
                .unwrap();
                writeln!(
                    main,
                    "    val ch{n} = Chain(Holder(Child({a}), Child({b})), Holder(Child({c}), Child({c})))\n    println(deep{n}(ch{n}, ch{n}.holder.fixed))\n    println(ch{n}.holder.fixed.id + ch{n}.stable.child.id)"
                )
                .unwrap();
                expected.extend([b, c + c]);
            }
            // A property read into a local, then overwritten.
            5 => {
                writeln!(
                    main,
                    "    val k{n} = Holder(Child({a}), Child({b}))\n    val old{n} = k{n}.child\n    k{n}.child = Child({c})\n    println(old{n}.id * 100 + k{n}.child.id)"
                )
                .unwrap();
                expected.push(a * 100 + c);
            }
            // A property written and read at once in a loop.
            6 => {
                let times = 1 + rng.below(5) as i64;
                writeln!(
                    main,
                    "    val l{n} = Holder(Child(0), Child({b}))\n    var total{n} = 0\n    for (i in 0..<{times}) {{\n        l{n}.child = Child(i + {a})\n        total{n} += l{n}.child.id + l{n}.fixed.id\n    }}\n    println(total{n})"
                )
                .unwrap();
                expected.push((0..times).map(|i| i + a + b).sum());
            }
            // A share of a property given to a callee that replaces the holder's property
            // through another reference, then reads its own argument.
            7 => {
                writeln!(
                    declarations,
                    "fun aliased{n}(first: Holder, second: Holder, c: Child): Int {{\n    second.child = Child({c})\n    return c.id * 100 + first.child.id\n}}"
                )
                .unwrap();
                writeln!(
                    main,
                    "    val p{n} = Holder(Child({a}), Child({b}))\n    println(aliased{n}(p{n}, p{n}, p{n}.child))"
                )
                .unwrap();
                expected.push(a * 100 + c);
            }
            // A string property lent to a callee beside an argument whose call replaces it: the
            // share must outlive that call (a fusion across it would free the string first).
            9 => {
                let (old, new) = (1 + rng.below(6) as i64, 1 + rng.below(6) as i64);
                writeln!(
                    declarations,
                    "fun show{n}(s: &String, k: Int): Int = s.length * 10 + k\nfun change{n}(h: Named): Int {{\n    h.name = \"x\" + \"{}\"\n    return 1\n}}",
                    "y".repeat(new as usize)
                )
                .unwrap();
                writeln!(
                    main,
                    "    val nm{n} = Named(\"a\" + \"{}\")\n    println(show{n}(nm{n}.name, change{n}(nm{n})))\n    println(nm{n}.name.length)",
                    "b".repeat(old as usize)
                )
                .unwrap();
                expected.extend([(1 + old) * 10 + 1, 1 + new]);
            }
            // Elements read at once after a write of the list, and by a loop.
            10 => {
                writeln!(
                    main,
                    "    val ys{n} = mutableListOf(Child({a}), Child({b}))\n    ys{n}[0] = Child({c})\n    var sum{n} = 0\n    for (y in ys{n}) {{\n        sum{n} += y.id\n    }}\n    println(sum{n} + ys{n}[1].id + ys{n}[0].id)"
                )
                .unwrap();
                expected.push(c + b + b + c);
            }
            // A local given to a constructor that drops it, a lent part of it read before and
            // lent to the call after (R3 may not hand it on).
            11 => {
                writeln!(
                    declarations,
                    "class Unwrap{n}(holder: Holder) {{\n    val id: Int = holder.fixed.id + 1\n}}\nfun take{n}(c: Child, u: Unwrap{n}): Int = c.id * 100 + u.id"
                )
                .unwrap();
                writeln!(
                    main,
                    "    val l{n} = Holder(Child({a}), Child({b}))\n    println(take{n}(l{n}.fixed, Unwrap{n}(l{n})))"
                )
                .unwrap();
                expected.push(b * 100 + b + 1);
            }
            // A local handed on at its last use in each iteration, read back through what keeps
            // it (R3 moves it, and the drop at the iteration's end goes).
            12 => {
                writeln!(
                    main,
                    "    var kept{n} = 0\n    for (i in 0..<3) {{\n        val l{n} = Holder(Child({a}), Child({b}))\n        val k{n} = Hook(i, l{n})\n        kept{n} += k{n}.holder.fixed.id + k{n}.holder.child.id + k{n}.id\n    }}\n    println(kept{n})"
                )
                .unwrap();
                expected.push(3 * (a + b) + 3);
            }
            // R3 borrow-alias hazard (Case A): a copied shared borrow of `l` outlives `Dropper(l)`.
            13 => {
                writeln!(
                    main,
                    "    val oa{n} = Holder(Child({a}), Child({b}))\n    val ra{n}: &Child = &oa{n}.fixed\n    val ra2{n}: &Child = ra{n}\n    val da{n} = Dropper(oa{n})\n    println(ra2{n}.id * 100 + da{n}.tag)"
                )
                .unwrap();
                expected.push(b * 100 + b + 1);
            }
            // R3 borrow-alias hazard (Case B): a branch-merged borrow of `l1`/`l2` outlives `Dropper(l1)`.
            14 => {
                let taken = rng.below(2) == 0;
                writeln!(
                    main,
                    "    val ob1{n} = Holder(Child({a}), Child({b}))\n    val ob2{n} = Holder(Child({b}), Child({c}))\n    val rb{n}: &Child = if ({}) &ob1{n}.fixed else &ob2{n}.fixed\n    val db{n} = Dropper(ob1{n})\n    println(rb{n}.id * 100 + db{n}.tag)",
                    if taken { "true" } else { "false" }
                )
                .unwrap();
                expected.push((if taken { b } else { c }) * 100 + b + 1);
            }
            // R3 borrow-alias hazard (Case C): a closure capturing a borrow of `l` outlives `Dropper(l)`.
            15 => {
                writeln!(
                    main,
                    "    val oc{n} = Holder(Child({a}), Child({b}))\n    val rc{n}: &Child = &oc{n}.fixed\n    val fc{n} = {{ rc{n}.id }}\n    val dc{n} = Dropper(oc{n})\n    println(fc{n}() * 100 + dc{n}.tag)"
                )
                .unwrap();
                expected.push(b * 100 + b + 1);
            }
            // R3 borrow-alias hazard (Case D): a borrow returned by a call over `&l` outlives `Dropper(l)`.
            16 => {
                writeln!(
                    main,
                    "    val od{n} = Holder(Child({a}), Child({b}))\n    val rd{n} = peekFixed(&od{n})\n    val dd{n} = Dropper(od{n})\n    println(rd{n}.id * 100 + dd{n}.tag)"
                )
                .unwrap();
                expected.push(b * 100 + b + 1);
            }
            // A release that frees an object holding the next read's holder.
            _ => {
                writeln!(
                    main,
                    "    val inner{n} = Holder(Child({a}), Child({b}))\n    var hook{n} = Hook({c}, inner{n})\n    val seen{n} = hook{n}.holder.child.id\n    hook{n} = Hook({b}, Holder(Child({c}), Child({c})))\n    println(seen{n} + hook{n}.holder.child.id + inner{n}.child.id)"
                )
                .unwrap();
                expected.push(a + c + a);
            }
        }
    }
}

/// The program of the seeds `seeds`.
fn program(seeds: &[u64]) -> Program {
    let mut program = Program::default();
    for seed in seeds {
        hazards(*seed, &mut program);
    }
    program
}

fn source(program: &Program) -> String {
    format!(
        "{}\n{}\nfun main() {{\n{}}}\n",
        CLASSES, program.declarations, program.main
    )
}

/// What one run printed and how it ended.
#[derive(Debug, PartialEq)]
struct Outcome {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(file: &Path, counts: &str) -> Outcome {
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .env("PRISM_COUNTS", counts)
        .args(["run", "--check-allocations"])
        .arg(file)
        .output()
        .expect("failed to run prism");
    Outcome {
        status: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    }
}

/// Checks the program of `seeds` in both modes against its oracle; the failure's text when it
/// differs.
fn check(seeds: &[u64], directory: &Path) -> Result<(), String> {
    let program = program(seeds);
    let file = directory.join(format!("seed_{}.prism", seeds[0]));
    fs::write(&file, source(&program)).unwrap();
    let expected: String = program
        .expected
        .iter()
        .map(|line| format!("{}\n", line))
        .collect();
    for counts in ["all", "naive"] {
        let outcome = run(&file, counts);
        if outcome.status != Some(0) || outcome.stdout != expected || !outcome.stderr.is_empty() {
            return Err(format!(
                "seeds {:?} ({}), PRISM_COUNTS={}: status {:?}\n--- stdout\n{}--- expected\n{}--- stderr\n{}",
                seeds,
                file.display(),
                counts,
                outcome.status,
                outcome.stdout,
                expected,
                outcome.stderr
            ));
        }
    }
    let _ = fs::remove_file(&file);
    Ok(())
}

fn temporary_directory() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "prism_count_programs_{}_{}",
        std::process::id(),
        nanos
    ));
    fs::create_dir_all(&directory).unwrap();
    directory
}

/// The seeds a run checks, in programs of [`SEEDS_PER_PROGRAM`], and when it stops.
fn seeds_and_deadline() -> (Vec<u64>, Option<Instant>) {
    match std::env::var("PRISM_FUZZ_SECONDS")
        .ok()
        .and_then(|seconds| seconds.parse::<u64>().ok())
    {
        Some(seconds) => {
            let first = std::env::var("PRISM_FUZZ_SEED")
                .ok()
                .and_then(|seed| seed.parse::<u64>().ok())
                .unwrap_or_else(|| {
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_secs()
                });
            println!("count programs: seeds from {} for {} s", first, seconds);
            (
                (first..first + 10_000_000).collect(),
                Some(Instant::now() + Duration::from_secs(seconds)),
            )
        }
        None => {
            let count = std::env::var("PRISM_FUZZ_PROGRAMS")
                .ok()
                .and_then(|count| count.parse::<u64>().ok())
                .unwrap_or(200);
            ((1..=count).collect(), None)
        }
    }
}

/// Seeds whose hazards share one program, so that a run's start is paid once for them.
const SEEDS_PER_PROGRAM: usize = 5;

/// count-optimizer: the aliasing generator. Every program prints its oracle's lines and
/// balances in the default mode and in the naive one.
#[test]
fn count_programs_behave_alike_in_every_mode() {
    let (seeds, deadline) = seeds_and_deadline();
    let directory = temporary_directory();
    let mut failures = Vec::new();
    let mut checked = 0;
    for chunk in seeds.chunks(SEEDS_PER_PROGRAM) {
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            break;
        }
        checked += chunk.len();
        if let Err(failure) = check(chunk, &directory) {
            failures.push(failure);
            if failures.len() >= 5 {
                break;
            }
        }
    }
    println!("count programs: {} seeds checked in both modes", checked);
    if failures.is_empty() {
        let _ = fs::remove_dir_all(&directory);
    }
    assert!(
        failures.is_empty(),
        "{} programs differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// One seed, for reproducing a failure: `PRISM_FUZZ_ONE_COUNTS=<seed>` prints its program and
/// checks it.
#[test]
fn one_count_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE_COUNTS")
        .ok()
        .and_then(|seed| seed.parse::<u64>().ok())
    else {
        return;
    };
    println!("{}", source(&program(&[seed])));
    let directory = temporary_directory();
    println!("{:?}", check(&[seed], &directory));
}
