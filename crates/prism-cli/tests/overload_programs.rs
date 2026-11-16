//! The differential generator of `class-constructors-and-overloads` (D12 of its design): each
//! generated program declares an interface `I` and a chain of classes `A`, `B` and `C`, whose
//! member functions overload one name `f` on parameter types drawn from `Int`, `Long`,
//! `String` and `Boolean`; a subclass overrides some inherited overloads and adds others, and
//! an extension `A.f(Boolean)` stands beside them when no member takes a `Boolean`. The classes
//! have secondary constructors: `A` has no primary constructor and two constructors, one
//! delegating to the other; `B` calls one of them with `super(...)` or delegates with
//! `this(...)`; `C` has a primary constructor that calls one of `B`'s. Each constructor body
//! prints a trace line.
//!
//! `main` constructs the objects and calls `f` through every static type with arguments of
//! each parameter type that type's overloads take (and a `Boolean` when only the extension
//! does). Each body returns its class and signature, so the output says which function every
//! call reached. The oracle, written apart from the compiler, gives the expected output:
//! the overload of the static type's member set with the arguments' exact types (members
//! before the extension, as Kotlin applies them), run by the nearest class of the object
//! that declares it, and the constructors' traces in Kotlin's order. Every program runs under
//! `--check-allocations`.
//!
//! The programs are written so that Kotlin reads them unchanged but for the import line:
//! `PRISM_OVERLOAD_KOTLIN=<dir>` writes each program's Kotlin form and expected output there,
//! for a run against a Kotlin compiler. A fixed set of seeds runs in the suite;
//! `PRISM_FUZZ_SECONDS=<n>` runs new seeds for `n` seconds, from `PRISM_FUZZ_SEED`.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A small deterministic generator (xorshift).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

const TYPES: [&str; 4] = ["Int", "Long", "String", "Boolean"];

/// A literal of the type `index` of [`TYPES`].
fn literal(index: usize) -> &'static str {
    ["3", "5L", "\"ab\"", "true"][index]
}

/// A signature: the indices of its parameter types.
type Signature = Vec<usize>;

fn text(signature: &Signature) -> String {
    signature
        .iter()
        .map(|index| TYPES[*index])
        .collect::<Vec<_>>()
        .join(",")
}

/// The signatures the generator draws from: one or two parameters, no `Boolean` alone, which
/// the extension takes.
fn all_signatures() -> Vec<Signature> {
    let mut all = Vec::new();
    for first in 0..3 {
        all.push(vec![first]);
        for second in 0..4 {
            all.push(vec![first, second]);
        }
    }
    all
}

/// One generated program: its Prism source and the output the oracle expects.
struct Program {
    source: String,
    expected: String,
}

fn declare(source: &mut String, class: &str, signature: &Signature, modifier: &str) {
    let parameters: Vec<String> = signature
        .iter()
        .enumerate()
        .map(|(position, ty)| format!("p{}: {}", position, TYPES[*ty]))
        .collect();
    writeln!(
        source,
        "    {}fun f({}): String = \"{}.f({})\"",
        modifier,
        parameters.join(", "),
        class,
        text(signature)
    )
    .unwrap();
}

fn pick(random: &mut Random, from: &[Signature], count: usize) -> Vec<Signature> {
    let mut pool = from.to_vec();
    let mut picked = Vec::new();
    while picked.len() < count && !pool.is_empty() {
        picked.push(pool.remove(random.below(pool.len())));
    }
    picked
}

fn program(seed: u64) -> Program {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let signatures = all_signatures();
    // The interface declares two or three, the class `A` two or three others: each introducer
    // sees several functions of the name, so no two supertypes join one key (D4).
    let count = 2 + random.below(2);
    let interface = pick(&mut random, &signatures, count);
    let others: Vec<Signature> = signatures
        .iter()
        .filter(|signature| !interface.contains(signature))
        .cloned()
        .collect();
    let count = 2 + random.below(2);
    let a = pick(&mut random, &others, count);
    // `B` implements every interface overload, overrides some of `A`'s and adds others.
    let mut b: Vec<Signature> = interface.clone();
    b.extend(a.iter().filter(|_| random.chance(50)).cloned());
    let fresh: Vec<Signature> = signatures
        .iter()
        .filter(|signature| !interface.contains(signature) && !a.contains(signature))
        .cloned()
        .collect();
    let count = random.below(2);
    b.extend(pick(&mut random, &fresh, count));
    // `C` overrides some of what it inherits.
    let inherited: Vec<Signature> =
        a.iter()
            .chain(b.iter())
            .cloned()
            .fold(Vec::new(), |mut all, signature| {
                if !all.contains(&signature) {
                    all.push(signature);
                }
                all
            });
    let c: Vec<Signature> = inherited
        .iter()
        .filter(|_| random.chance(40))
        .cloned()
        .collect();

    let mut source = String::from("import /prism/core\n\n");
    let mut expected = String::new();
    source.push_str("interface I {\n");
    for signature in &interface {
        let parameters: Vec<String> = signature
            .iter()
            .enumerate()
            .map(|(position, ty)| format!("p{}: {}", position, TYPES[*ty]))
            .collect();
        writeln!(source, "    fun f({}): String", parameters.join(", ")).unwrap();
    }
    source.push_str("}\n\n");

    // `A`: no primary constructor; `A(n: Int)` writes the tag, `A(s: String)` delegates.
    source.push_str("open class A {\n    val tag: Int\n\n");
    source.push_str(
        "    constructor(n: Int) {\n        tag = n\n        println(\"A(Int)\")\n    }\n\n",
    );
    source.push_str(
        "    constructor(s: String) : this(s.length) {\n        println(\"A(String)\")\n    }\n\n",
    );
    for signature in &a {
        declare(&mut source, "A", signature, "open ");
    }
    source.push_str("}\n\n");
    let a_by_string = random.chance(50);
    let b_delegates = random.chance(50);
    source.push_str("open class B : A, I {\n");
    // B(k: Int) calls one of A's constructors; B() calls it through this(...) or calls super.
    if a_by_string {
        source.push_str("    constructor(k: Int) : super(if (k > 1) \"xx\" else \"x\") {\n        println(\"B(Int)\")\n    }\n\n");
    } else {
        source.push_str(
            "    constructor(k: Int) : super(k) {\n        println(\"B(Int)\")\n    }\n\n",
        );
    }
    if b_delegates {
        source.push_str("    constructor() : this(2) {\n        println(\"B()\")\n    }\n\n");
    } else {
        source.push_str("    constructor() : super(\"yz\") {\n        println(\"B()\")\n    }\n\n");
    }
    for signature in &b {
        let modifier = if a.contains(signature) || interface.contains(signature) {
            "override "
        } else {
            "open "
        };
        declare(&mut source, "B", signature, modifier);
    }
    source.push_str("}\n\n");
    let c_calls_empty = random.chance(50);
    if c_calls_empty {
        source.push_str("class C : B() {\n");
    } else {
        source.push_str("class C : B(1) {\n");
    }
    source.push_str("    init {\n        println(\"C\")\n    }\n\n");
    for signature in &c {
        declare(&mut source, "C", signature, "override ");
    }
    source.push_str("}\n\n");
    let extension = !a.iter().chain(&b).chain(&c).any(|s| s == &vec![3]);
    if extension {
        source.push_str("fun A.f(p0: Boolean): String = \"ext\"\n\n");
    }

    // The traces of the constructions, in Kotlin's order.
    let b_trace = |empty: bool| -> Vec<&'static str> {
        let mut trace = Vec::new();
        let via_int = !empty || b_delegates;
        if via_int {
            if a_by_string {
                trace.extend(["A(Int)", "A(String)"]);
            } else {
                trace.push("A(Int)");
            }
            trace.push("B(Int)");
            if empty {
                trace.push("B()");
            }
        } else {
            trace.extend(["A(Int)", "A(String)", "B()"]);
        }
        trace
    };
    source.push_str("fun main() {\n");
    source.push_str("    val a = A(\"abc\")\n");
    expected.push_str("A(Int)\nA(String)\n");
    source.push_str("    val b = B()\n");
    for line in b_trace(true) {
        writeln!(expected, "{}", line).unwrap();
    }
    source.push_str("    val c = C()\n");
    for line in b_trace(c_calls_empty) {
        writeln!(expected, "{}", line).unwrap();
    }
    expected.push_str("C\n");
    // Calls through each static type, of each object it may hold.
    let declares = |class: &str, signature: &Signature| match class {
        "A" => a.contains(signature),
        "B" => b.contains(signature),
        _ => c.contains(signature),
    };
    let chain = |class: &str| -> Vec<&'static str> {
        match class {
            "A" => vec!["A"],
            "B" => vec!["B", "A"],
            _ => vec!["C", "B", "A"],
        }
    };
    let views: [(&str, &str, &[&str]); 6] = [
        ("A", "a", &["A"]),
        ("A", "b", &["B"]),
        ("A", "c", &["C"]),
        ("B", "b", &["B"]),
        ("B", "c", &["C"]),
        ("C", "c", &["C"]),
    ];
    for (index, (view, object, runtime)) in views.iter().enumerate() {
        writeln!(source, "    val v{}: {} = {}", index, view, object).unwrap();
        // The static type's member set: its own and its ancestors' signatures, and the
        // interface's for `B` and `C`.
        let mut set: Vec<Signature> = Vec::new();
        for class in chain(view) {
            for signature in signatures.iter() {
                if declares(class, signature) && !set.contains(signature) {
                    set.push(signature.clone());
                }
            }
        }
        if *view != "A" {
            for signature in &interface {
                if !set.contains(signature) {
                    set.push(signature.clone());
                }
            }
        }
        set.sort();
        for signature in &set {
            let arguments: Vec<&str> = signature.iter().map(|ty| literal(*ty)).collect();
            writeln!(
                source,
                "    println(v{}.f({}))",
                index,
                arguments.join(", ")
            )
            .unwrap();
            let owner = chain(runtime[0])
                .into_iter()
                .find(|class| declares(class, signature))
                .expect("a class implements every overload");
            writeln!(expected, "{}.f({})", owner, text(signature)).unwrap();
        }
        // Through `A` only: an extension on a superclass does not reach a subclass's value yet
        // (`ROADMAP.md`).
        if extension && *view == "A" {
            writeln!(source, "    println(v{}.f(false))", index).unwrap();
            expected.push_str("ext\n");
        }
    }
    // Through the interface.
    source.push_str("    val i: I = c\n");
    for signature in &interface {
        let arguments: Vec<&str> = signature.iter().map(|ty| literal(*ty)).collect();
        writeln!(source, "    println(i.f({}))", arguments.join(", ")).unwrap();
        let owner = chain("C")
            .into_iter()
            .find(|class| declares(class, signature))
            .unwrap();
        writeln!(expected, "{}.f({})", owner, text(signature)).unwrap();
    }
    source.push_str("    println(a.tag + b.tag + c.tag)\n}\n");
    // `B()` always reaches `A(Int)` with 2: through `this(2)`, or `A("yz")`.
    let b_tag = 2;
    let c_tag = if c_calls_empty { b_tag } else { 1 };
    writeln!(expected, "{}", 3 + b_tag + c_tag).unwrap();
    Program { source, expected }
}

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("prism_overload_programs_{}_{}", name, nanos));
    fs::create_dir_all(&path).unwrap();
    path
}

fn check_seed(seed: u64, root: &std::path::Path) -> Result<(), String> {
    let program = program(seed);
    if let Ok(kotlin) = std::env::var("PRISM_OVERLOAD_KOTLIN") {
        let directory = PathBuf::from(kotlin);
        fs::create_dir_all(&directory).unwrap();
        let body = program.source.replacen("import /prism/core\n", "", 1);
        fs::write(directory.join(format!("p{}.kt", seed)), body).unwrap();
        fs::write(
            directory.join(format!("p{}.expected", seed)),
            &program.expected,
        )
        .unwrap();
    }
    let directory = root.join(format!("seed{}", seed));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("main.prism"), &program.source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(&directory)
        .env("PRISM_CACHE", root.join("cache"))
        .args(["run", "--check-allocations", "main.prism"])
        .output()
        .expect("failed to execute prism CLI");
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.code() != Some(0) || stdout != program.expected {
        return Err(format!(
            "seed {}: status {:?}\n--- source\n{}\n--- expected\n{}\n--- stdout\n{}\n--- stderr\n{}",
            seed,
            output.status.code(),
            program.source,
            program.expected,
            stdout,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

/// The overloads and constructors of every generated program behave as the oracle says.
#[test]
fn overloaded_members_and_constructors_behave_as_the_oracle_says() {
    let root = temp_dir("suite");
    let (seeds, deadline): (Vec<u64>, Option<Instant>) = match std::env::var("PRISM_FUZZ_SECONDS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        Some(seconds) => {
            let first = std::env::var("PRISM_FUZZ_SEED")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or_else(|| {
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_secs()
                });
            (
                (first..first + 1_000_000).collect(),
                Some(Instant::now() + Duration::from_secs(seconds)),
            )
        }
        None => ((1..=12).collect(), None),
    };
    let mut ran = 0;
    let mut failures = Vec::new();
    for seed in seeds {
        if deadline.is_some_and(|deadline| Instant::now() > deadline) {
            break;
        }
        if let Err(failure) = check_seed(seed, &root) {
            failures.push(failure);
        }
        ran += 1;
    }
    if deadline.is_some() {
        println!("ran {} programs", ran);
    }
    fs::remove_dir_all(&root).ok();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
