//! The compile-time benchmark of the whole pipeline: how long each stage spends on generated
//! programs of growing size, so that a super-linear step shows up as a growth factor well above
//! the size factor.
//!
//! Each shape is generated at three sizes four times apart (256, 1024 and 4096 of the thing it
//! repeats; nesting shapes at depths 30, 60 and 120, since the parser rejects nesting deeper
//! than 256 with `E2002`), and the shapes nesting calls through their trailing lambdas at four
//! depths each twice the one before (16 to 128, each program holding [`NESTS`] such nests). One
//! file is compiled stage by stage, as `prism run` compiles it:
//!
//! - `lex` and `parse`: the lexer's tokens, then the parser's AST;
//! - `abi`: Phase 1, the file's ABI;
//! - `type`: Phase 2's type checker, which builds the typed tree;
//! - `mir`: MIR lowering;
//! - `borrow`: the borrow checker, with drop elaboration and capture inference;
//! - `compose`: the compose transform (`compose-transform`);
//! - `inst`: the collection of the instances of generics the file needs, from its generic
//!   records, with the cross-file recursion check and the support check of every instance;
//! - `lower`: the backend's support check and lowering to Cranelift IR, of the file's unit and
//!   of every instance unit;
//! - `clif`: Cranelift's compilation of every function and glue function.
//!
//! Each shape is measured in a child process of its own (the test binary, run for that shape
//! alone), so that no shape is slowed by the heap an earlier one left, and the four benchmarks
//! of this file take turns. Each program is compiled at least five times (fifteen for a shape
//! whose growth is asserted on average, three for one taking over a second), and a small one
//! more often within a time budget, keeping each stage's fastest time and, apart,
//! its fewest instructions: those the measuring thread ran in the stage, user and kernel mode,
//! from the kernel's per-thread counters (`prism_ui::thread_clock`, macOS outside a virtual
//! machine). The table prints both, the instructions in millions under each program's times.
//!
//! Every growth below is judged on both measures (D-014's method, as the frame benchmark does):
//!
//! - **Instructions first**: the compiler's work, which the machine's load hardly moves: over
//!   three runs at load averages of 13 to 90, the average factors of the compiler's stages
//!   agreed within 0.03, those of the programs of many files, which count the kernel's
//!   file-system work, within 0.5 (x4.57 against x4.6 at the highest load). A growth over its
//!   bound in instructions fails at any load, for a stage running at least
//!   [`JUDGED_INSTRUCTIONS`] at the larger size (what 5 ms runs).
//! - **Time second**: instructions do not see cache misses or the allocator's waits, which are
//!   compile time too. A growth over its bound in time alone, for a stage of at least 5 ms,
//!   fails only when other processes used at most a third of the cores' time while the shape
//!   was measured (`support/machine_load.rs`, the frame benchmark's test); on a busier machine
//!   it is printed as `UNDECIDED`, which means rerun it on a quieter one, not that it passed.
//!   The stages of [`WORKING_SET_STAGES`], whose instructions are linear and whose time grows
//!   with their working set, are held to [`WORKING_SET_GROWTH`] in time.
//!
//! Where the platform counts no instructions, growth is judged on time alone, and a machine
//! that does not say how busy it is counts as quiet.
//!
//! It is ignored by default, since timings of a debug build or a busy machine vary. Run it with
//!
//! ```text
//! cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture
//! ```
//!
//! `PRISM_TIMING_SHAPES=<name>,<name>` runs only the shapes whose names contain one of the
//! names; `PRISM_TIMING_CRANELIFT=<name>=<value>,...` overrides Cranelift settings for the
//! `clif` column (`opt_level=speed`, `regalloc_algorithm=single_pass`). It reports each stage's time
//! and instructions, the growth of the stage that grew most in each from one size to the next,
//! and each average growth it judges in both, skips the larger sizes of a shape once one size takes over 20 s,
//! and fails when any stage of at least 5 ms grows more than twice as fast as the size, or when
//! the `borrow` stage of a shape of [`LINEAR_BORROW`] grows on average faster than x4.6 per x4
//! (`n^1.1`), or one of [`LINEAR_BORROW_HEAVY`] faster than x4.8 per x4, or when a stage of at
//! least 5 ms of a shape of [`LINEAR_DEPTH`] grows on average faster than x2.5 per doubling of
//! the depth (`n^1.3`), or when the `lower` or `clif` stage of a shape of [`LINEAR_BACKEND`]
//! grows on average faster than x4.6 per x4, only when `PRISM_ASSERT_TIMING=1` is set.
//!
//! `instances_are_collected_in_linear_time` times the `inst` stage alone, warm, on the shapes of
//! [`LINEAR_INSTANCES`], and fails when one grows on average faster than x4.6 per x4 under
//! `PRISM_ASSERT_TIMING=1`, judged in instructions and in time whatever its size.
//! `library_imports_cost_per_file` holds the cost per file of a library import flat, within
//! x1.2 from 256 files to 4,096, in instructions and in time. Both run on a thread of the test
//! process, whose own processor time the thread's clock gives, and count the rest of the
//! cores' busy time, the other benchmarks of the process included, as other work.
//!
//! `programs_of_many_files_compile_in_linear_time` times the programs of several files of
//! [`FILES_SHAPES`] through the driver (`many-imports`, a file with `n` import lines,
//! `grouped-imports`, the same lines as one group, and `small-files`, a program of `n` small
//! files): their resolution, their check and their check
//! with every verdict cached, each held to x4.6 per x4 under `PRISM_ASSERT_TIMING=1`.
//!
//! `the_precompiled_library_loads_in_linear_time` times `library-reach`, an entry importing 6,
//! 24 and 96 library files with an empty `main`, compiled whole with the precompiled library
//! (stage `load`: the image's lookups, source comparisons, decoding and the units' definition),
//! held to x4.6 per x4 in instructions at any count, and in time from 5 ms.
//!
//! `constructs_compile_at_their_recorded_cost` holds what one construct costs to compile to its
//! record, as the frames of `app_frame_timing` are held to theirs: for each of [`constructs`]
//! (a function of three statements, a function with each form of loop, a class with members, a
//! skippable composable, a lambda), the instructions of the stages from `lex` to `clif` at 64
//! and at 256 items, fewest of five runs, their difference over 192, printed by stage, and under
//! `PRISM_ASSERT_TIMING=1` failed when more than 2 % from its record, heavier or lighter. Growth
//! alone does not see a constant: a change that made every loop 7 to 15 % heavier to compile
//! passed every bound above.
//!
//! The test binary allocates with the `prism` binary's allocator, the runtime's pool, so that
//! the stages run what they run in `prism`.

use cranelift_codegen::settings::{self, Configurable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, Module};
use prism_ui::thread_clock::{ThreadClock, ThreadUsage};
use std::fmt::Write;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[path = "support/machine_load.rs"]
mod machine_load;
use machine_load::ProcessorTime;

/// The `prism` binary's allocator, the runtime's pool, so that each stage allocates as it does
/// in `prism` (the system's allocator ran a fifth more instructions over a loop's compilation).
#[global_allocator]
static ALLOCATOR: prism_runtime::allocation_counter::CountingAllocator =
    prism_runtime::allocation_counter::CountingAllocator;

/// A generated program: its shape, the size it repeats something to, and its source.
struct Generated {
    size: usize,
    source: String,
}

/// A family of programs: its name, whether the backend compiles it, and its generator.
struct Shape {
    name: &'static str,
    compiled: bool,
    sizes: &'static [usize],
    generate: fn(usize) -> String,
}

const SIZES: &[usize] = &[256, 1024, 4096];

/// The shapes whose borrow check is held to near-linear growth: many loans live at once, or
/// made one after the other over a body, each held by a local (the loan flow's states, and the
/// conflict check's search among them). Their `borrow` time may grow at most `BORROW_GROWTH`
/// per x4 on average from the smallest size to the largest, which leaves room for the slower
/// memory accesses of larger programs, while a quadratic step grows x16.
const LINEAR_BORROW: [&str; 9] = [
    "handlers-kept-to-end",
    "live-handlers",
    "many-closures",
    "closures-kept-past-blocks",
    "live-borrows",
    "template-computed-parts",
    "library-state-uses",
    "durable-arguments",
    "kept-callbacks",
];
const BORROW_GROWTH: f64 = 4.6;
/// The shapes whose borrow check is held to near-linear growth with heavier items, so that the
/// largest size works far beyond the caches. A shape of plain borrows of that weight (a list
/// borrowed and kept, a size printed, a list changed and a string written per item) grows about
/// x4.8 per x4, the bound here, while a quadratic step still grows x16. `when-patterns` is one
/// body of
/// `10n` blocks and `6n` locals for `n` variants, whose initialization states have a bit per
/// payload path: profiled in fresh processes at 16,384 and 65,536 variants, every function of
/// its borrow check keeps its share (x3.8 to x4.6 per x4, the stage x3.9), with allocation a
/// quarter of the time, so its growth of x4.6 to x4.8 per x4 from 256 to 4,096 variants is the
/// working set leaving the caches, as for the shape of plain borrows above; the chunk copies
/// at its merges (`n^2 / 1024`, a `ROADMAP.md` follow-up) are under 1% of it at 4,096.
const LINEAR_BORROW_HEAVY: [&str; 1] = ["when-patterns"];
const HEAVY_BORROW_GROWTH: f64 = 4.8;
/// The shapes nesting calls through their trailing lambdas, every stage of which is held to
/// near-linear growth in the depth: each stage taking at least 5 ms at the deepest nest may
/// grow at most `DEPTH_GROWTH` per doubling of the depth on average, from the shallowest to
/// the deepest. A step quadratic in the depth grows x4; the closures' symbols, which name every
/// enclosing closure (`main::f#closure0#closure0`), leave the backend's growth slightly above
/// x2.
const LINEAR_DEPTH: [&str; 10] = [
    "hierarchy-depth",
    "nested-receivers",
    "smart-cast-nesting",
    "nested-path-captures",
    "nested-trailing-lambdas",
    "nested-receiver-lambdas",
    "nested-lambdas-with-parameters",
    "nested-generic-lambdas",
    "nested-generic-implicit-lambdas",
    "nested-compose-ui",
];
const DEPTH_GROWTH: f64 = 2.5;
/// The growth per doubling of the depth that `hierarchy-depth`'s `lower` may reach: a chain of
/// depth `d` that adds a member per level has `d^2 / 2` table positions in all (D10 of
/// `interfaces-and-inheritance`), which the backend lays out, so its stage is quadratic in the
/// depth by design and held to x4.4 rather than [`DEPTH_GROWTH`].
const TABLE_DEPTH_GROWTH: f64 = 4.4;
/// The depths of `hierarchy-depth`'s one chain of classes.
const HIERARCHY_DEPTHS: &[usize] = &[8, 16, 32, 64];
/// The shapes whose backend stages are held to near-linear growth (`object-headers`): type
/// descriptors, drop glue and trace glue per constructed type, and one trace function over many
/// fields; and since `strings-as-objects` made a string one counted word, many string locals
/// live to the end of a body over many branches (`moves-and-drops`) and many string arguments
/// released at a body's end and moved by one call (`arguments-clone`), each of which grew
/// quadratically in the `lower` stage; and since `generic-classes` shared a word where it is
/// read, many word locals read from properties live over many branches (`word-locals`). Their
/// `lower` and `clif` times may each grow at most `BACKEND_GROWTH` per x4 on average from the
/// smallest size to the largest.
const LINEAR_BACKEND: [&str; 5] = [
    "object-descriptors",
    "traced-fields",
    "moves-and-drops",
    "arguments-clone",
    "word-locals",
];
const BACKEND_GROWTH: f64 = 4.6;
/// The shapes whose front-end stages too are held to near-linear growth (`uniform-words`):
/// conversions to `Any`, type tests, casts and comparisons of words cost a constant in every
/// stage. Their `type`, `mir`, `borrow`, `lower` and `clif` times may each grow at most
/// `BACKEND_GROWTH` per x4 on average from the smallest size to the largest.
const LINEAR_STAGES: [&str; 28] = [
    "enum-entries",
    "enum-classes",
    "objects",
    "sealed-whens",
    "sealed-subtypes",
    "collection-literals",
    "collection-classes",
    "collection-operators",
    "data-classes",
    "data-class-twins",
    "data-class-properties",
    "word-coercions",
    "index-calls",
    "iterable-loops",
    "generic-classes",
    "generic-uses",
    "generic-hierarchies",
    "variance-checks",
    "generic-overrides",
    "class-objects",
    "class-members",
    "overloaded-members",
    "deep-hierarchies",
    "wide-interfaces",
    "many-overrides",
    "interface-calls",
    "object-expressions",
    "try-blocks",
];
/// The shapes whose type check is held to near-linear growth (`overloads`): a call of an
/// overloaded name checks each of its arguments once, whatever the number of candidates, and
/// costs its candidates besides. Their `type` time may grow at most `BACKEND_GROWTH` per x4
/// on average from the smallest size to the largest: with the calls for `overload-sets` and
/// `overload-lambdas`, with the overloads for `overload-widths`.
const LINEAR_TYPE: [&str; 3] = ["overload-sets", "overload-lambdas", "overload-widths"];
/// The numbers of overloads of the `overload-widths` shape, whose calls stay 1,024.
const WIDTHS: &[usize] = &[16, 64, 256];
const DEPTHS: &[usize] = &[30, 60, 120];
/// The depths of the shapes nesting calls through their trailing lambdas, as a compose UI does
/// (`Column { Row { Button(onClick = { ... }) { Text("...") } } }`): each doubles the one
/// before, up to the parser's limit of 256 nesting levels, which a call through its lambda
/// takes two of (its closure and the closure's body).
const CALL_DEPTHS: &[usize] = &[16, 32, 64, 128];
/// How many nests a program of a depth shape holds, one per function.
const NESTS: usize = 32;

fn join(count: usize, separator: &str, item: impl Fn(usize) -> String) -> String {
    (0..count).map(item).collect::<Vec<_>>().join(separator)
}

/// A call with `n` `Int` arguments.
fn arguments_plain(n: usize) -> String {
    format!(
        "fun f({}): Int = a0\nfun main() {{ println(f({})) }}\n",
        join(n, ", ", |i| format!("a{i}: Int")),
        join(n, ", ", |i| i.to_string()),
    )
}

/// A call with `n` arguments `x.clone()`.
fn arguments_clone(n: usize) -> String {
    format!(
        "fun f({}): Int = a0.length\nfun main() {{ val x = 1.toString(); println(f({})) }}\n",
        join(n, ", ", |i| format!("a{i}: String")),
        join(n, ", ", |_| "x.clone()".to_string()),
    )
}

/// A call lending one string to `n` borrowed parameters.
fn arguments_borrow(n: usize) -> String {
    format!(
        "fun f({}): Int = a0.length\nfun main() {{ val x = 1.toString(); println(f({})) }}\n",
        join(n, ", ", |i| format!("a{i}: &String")),
        join(n, ", ", |_| "x".to_string()),
    )
}

/// `n` `val`s, each computed from the one before.
fn many_values(n: usize) -> String {
    let mut body = String::from("    val v0 = 1\n");
    for i in 1..n {
        writeln!(body, "    val v{i} = v{} + {i}", i - 1).unwrap();
    }
    format!("fun main() {{\n{body}    println(v{})\n}}\n", n - 1)
}

/// `n` statements, alternating assignments and calls.
fn many_statements(n: usize) -> String {
    let mut body = String::from("    var x = 0\n");
    for i in 0..n {
        if i % 2 == 0 {
            writeln!(body, "    x += {i}").unwrap();
        } else {
            body.push_str("    println(x)\n");
        }
    }
    format!("fun main() {{\n{body}}}\n")
}

/// `n` sequential `if`s.
fn sequential_ifs(n: usize) -> String {
    let mut body = String::from("    var r = 0\n");
    for i in 0..n {
        writeln!(body, "    if (x == {i}) r += {i} else r -= 1").unwrap();
    }
    format!("fun f(x: Int): Int {{\n{body}    return r\n}}\nfun main() {{ println(f(3)) }}\n")
}

/// A `when` with `n` branches over an `Int`.
fn when_branches(n: usize) -> String {
    format!(
        "fun f(x: Int): Int = when (x) {{\n{}    else -> -1\n}}\nfun main() {{ println(f(3)) }}\n",
        join(n, "", |i| format!("    {i} -> {}\n", i * 2)),
    )
}

/// `if`s nested `n` deep, each in its own block.
fn nested_blocks(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        writeln!(body, "{}if (x > {i}) {{ val y{i} = {i}", " ".repeat(i)).unwrap();
    }
    body.push_str("println(x)");
    body.push_str(&" }".repeat(n));
    format!("fun f(x: Int) {{\n{body}\n}}\nfun main() {{ f(3) }}\n")
}

/// Closures nested `n` deep, each returning the next, which captures its local.
fn nested_closures(n: usize) -> String {
    let mut body = String::from("val c0 = 0; val k = ");
    for i in 1..n {
        write!(body, "{{ val c{i} = c{} + 1; ", i - 1).unwrap();
    }
    write!(body, "c{}", n - 1).unwrap();
    body.push_str(&" }".repeat(n - 1));
    format!("fun main() {{ {body} }}\n")
}

/// `n` closures in one body, each capturing a local and the closure before it is called.
fn many_closures(n: usize) -> String {
    let mut body = String::from("var total = 0\n");
    for i in 0..n {
        writeln!(body, "val v{i} = {i}; run {{ total += v{i} }}").unwrap();
    }
    format!("fun run(f: () -> Unit) {{ f() }}\nfun main() {{\n{body}println(total)\n}}\n")
}

/// `n` lambdas with a receiver in sequence, each reading a field and calling an extension
/// through its `this` and calling a context extension (D13 of `receiver-lambdas`).
fn receiver_lambdas(n: usize) -> String {
    let mut body = String::from("var total = 0\n");
    for i in 0..n {
        writeln!(body, "total += nest {{ depth + twice() + {i}.weight() }}").unwrap();
    }
    format!(
        "struct Scope : Copy {{ val depth: Int }}\nfun Scope.twice(): Int = depth * 2\ncontext(scope: Scope)\nfun Int.weight(): Int = this + scope.depth\nfun nest(f: Scope.() -> Int): Int = f(Scope(1))\nfun main() {{\n{body}println(total)\n}}\n"
    )
}

/// `n` scope types, a context extension of one name and receiver per scope, and `n` calls,
/// each in a lambda with its own scope's receiver (D13 of `receiver-lambdas`).
fn context_overloads(n: usize) -> String {
    let mut source = String::new();
    for i in 0..n {
        writeln!(
            source,
            "struct S{i} : Copy {{}}\nfun s{i}(f: S{i}.() -> Int): Int = f(S{i}())\ncontext(s: S{i})\nfun Int.tag(): Int = this + {i}"
        )
        .unwrap();
    }
    let mut body = String::from("var total = 0\n");
    for i in 0..n {
        writeln!(body, "total += s{i} {{ {i}.tag() }}").unwrap();
    }
    write!(source, "fun main() {{\n{body}println(total)\n}}\n").unwrap();
    source
}

/// `n` header-less closures in one body, each using its implicit `it` (D8 of `implicit-it`).
fn implicit_parameter_closures(n: usize) -> String {
    let mut body = String::from("var total = 0\n");
    for i in 0..n {
        writeln!(body, "each {{ total += it + {i} }}").unwrap();
    }
    format!("fun each(f: (Int) -> Unit) {{ f(1) }}\nfun main() {{\n{body}println(total)\n}}\n")
}

/// Header-less closures nested `n` deep, each with its own `it`, reading the enclosing one
/// through a `val` it captures (D8 of `implicit-it`).
fn nested_implicit_parameter_closures(n: usize) -> String {
    let mut body = String::from("apply { val v0 = it; ");
    for i in 1..n {
        write!(body, "apply {{ val v{i} = it + v{}; ", i - 1).unwrap();
    }
    write!(body, "v{}", n - 1).unwrap();
    body.push_str(&" }".repeat(n));
    format!("fun apply(f: (Int) -> Int): Int = f(1)\nfun main() {{ println({body}) }}\n")
}

/// `NESTS` functions, each holding the nest `nest(n, k)` for its index `k`: enough copies that
/// the stages of the depth shapes take measurable time.
fn nests(
    declarations: &str,
    main: &str,
    n: usize,
    nest: impl Fn(usize, usize) -> String,
) -> String {
    let mut source = String::from(declarations);
    for k in 0..NESTS {
        source.push_str(&nest(n, k));
    }
    source.push_str(main);
    source
}

/// Calls nested `n` deep through their trailing lambdas, which take no parameter, as a compose
/// UI nests its layouts.
fn nested_trailing_lambdas(n: usize) -> String {
    nests(
        "fun column(content: () -> Unit) { content() }\n",
        "fun main() { f0() }\n",
        n,
        |n, k| {
            let mut body = String::new();
            for i in 0..n {
                write!(body, "column {{ val v{i} = {i}; ").unwrap();
            }
            body.push_str("println(1)");
            body.push_str(&" }".repeat(n));
            format!("fun f{k}() {{ {body} }}\n")
        },
    )
}

/// Lambdas with a receiver nested `n` deep, alternating two scope types, each level calling a
/// context extension of its scope and the innermost reading a captured local of the outermost
/// (D13 of `receiver-lambdas`).
fn nested_receiver_lambdas(n: usize) -> String {
    nests(
        "struct A : Copy { val depth: Int }\nstruct B : Copy { val depth: Int }\nfun a(f: A.() -> Unit) { f(A(1)) }\nfun b(f: B.() -> Unit) { f(B(2)) }\ncontext(s: A)\nfun Int.ma(): Int = this + s.depth\ncontext(s: B)\nfun Int.mb(): Int = this + s.depth\n",
        "fun main() { f0() }\n",
        n,
        |n, k| {
            let mut body = format!("val outer = {k}; ");
            for i in 0..n {
                let (scope, extension) = if i % 2 == 0 { ("a", "ma") } else { ("b", "mb") };
                write!(body, "{scope} {{ val v{i} = {i}.{extension}(); ").unwrap();
            }
            body.push_str("println(outer)");
            body.push_str(&" }".repeat(n));
            format!("fun f{k}() {{ {body} }}\n")
        },
    )
}

/// Lambdas with a receiver nested `n` deep in a member of a class, a property and a member
/// function of the class read at the innermost one (D10 of `classes`): a bare name is tried
/// at each enclosing receiver, innermost first, one member probe and one extension probe
/// each.
fn nested_receivers(n: usize) -> String {
    nests(
        "import /prism/core\nstruct A : Copy { val depth: Int }\nstruct B : Copy { val depth: Int }\nfun a(f: A.() -> Unit) { f(A(1)) }\nfun b(f: B.() -> Unit) { f(B(2)) }\n",
        "fun main() { Screen0(1).show() }\n",
        n,
        |n, k| {
            let mut body = String::new();
            for i in 0..n {
                let scope = if i % 2 == 0 { "a" } else { "b" };
                write!(body, "{scope} {{ ").unwrap();
            }
            body.push_str("shown = title + step() + depth");
            body.push_str(&" }".repeat(n));
            format!(
                "class Screen{k}(val title: Int) {{\n    var shown: Int = 0\n    fun step(): Int = {k}\n    fun show() {{ {body} }}\n}}\n"
            )
        },
    )
}

/// `n` classes, each with a constructor property, an initializer, an `init` block, a member
/// function, a computed property and a function that constructs and uses it (D24 of
/// `classes`): a constructor, two members and a descriptor per class, and the
/// initialization pass over each.
fn class_objects(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..n {
        writeln!(
            source,
            "class C{i}(val id: Int, var name: String) {{\n    var count: Int = id + {i}\n    val label: String\n    init {{\n        label = name + \"!\"\n    }}\n    val twice: Int\n        get() = count * 2\n    fun bump(by: Int): Int {{\n        count += by\n        return count\n    }}\n}}\nfun use{i}(seed: Int): Int {{\n    val c = C{i}(seed, \"n\")\n    val d = c\n    d.name = \"m\"\n    return c.bump(1) + d.twice + c.label.length + c.name.length\n}}"
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    println(use0(1))\n}\n");
    source
}

/// One class with `n` properties and `n` member functions, each used once from a function
/// outside the class (D9 of `classes`): a member is found by one probe of the class's table,
/// whatever the number of members.
fn class_members(n: usize) -> String {
    let mut source = String::from("import /prism/core\nclass Wide(val seed: Int) {\n");
    for i in 0..n {
        writeln!(source, "    var p{i}: Int = seed + {i}").unwrap();
    }
    for i in 0..n {
        writeln!(source, "    fun f{i}(by: Int): Int = p{i} + by").unwrap();
    }
    source.push_str("}\nfun total(w: Wide): Int {\n    var sum = 0\n");
    for i in 0..n {
        writeln!(source, "    w.p{i} += 1\n    sum += w.f{i}({i}) + w.p{i}").unwrap();
    }
    source.push_str("    return sum\n}\nfun main() {\n    println(total(Wide(1)))\n}\n");
    source
}

/// `n / 8` data classes of eight properties, each constructed, copied with one argument,
/// compared, hashed, printed and destructured (D19 of `data-enum-sealed`).
fn data_classes(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..(n / 8).max(1) {
        writeln!(
            source,
            "data class D{i}(val a: Int, val b: String, val c: Boolean, val d: Long, val e: Double, val f: Int?, val g: String, val h: Int)\nfun use{i}(seed: Int): Int {{\n    val x = D{i}(seed, \"b\", true, 2L, 1.5, null, \"g\", {i})\n    val y = x.copy(a = seed + 1)\n    val (a, b) = y\n    return a + b.length + (if (x == y) 1 else 0) + x.hashCode() + x.toString().length\n}}"
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    println(use0(1))\n}\n");
    source
}

/// The plain classes of [`data_classes`], doing by hand what its data classes are asked: a
/// second construction from the first's properties for `copy`, two property reads for the
/// destructuring, and `Any`'s `==`, `hashCode()` and `toString()`. The difference between the
/// two shapes is what a data class costs over a plain class (D19 of `data-enum-sealed`).
fn data_class_twins(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..(n / 8).max(1) {
        writeln!(
            source,
            "class D{i}(val a: Int, val b: String, val c: Boolean, val d: Long, val e: Double, val f: Int?, val g: String, val h: Int)\nfun use{i}(seed: Int): Int {{\n    val x = D{i}(seed, \"b\", true, 2L, 1.5, null, \"g\", {i})\n    val y = D{i}(seed + 1, x.b, x.c, x.d, x.e, x.f, x.g, x.h)\n    val a = y.a\n    val b = y.b\n    return a + b.length + (if (x == y) 1 else 0) + x.hashCode() + x.toString().length\n}}"
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    println(use0(1))\n}\n");
    source
}

/// One data class of `n` properties, one `copy` naming one argument and one `==` (D19 of
/// `data-enum-sealed`): its generated members are linear in its properties.
fn data_class_properties(n: usize) -> String {
    let mut source = String::from("import /prism/core\ndata class Wide(");
    for i in 0..n {
        write!(source, "{}val p{i}: Int", if i == 0 { "" } else { ", " }).unwrap();
    }
    source.push_str(")\nfun main() {\n    val w = Wide(");
    for i in 0..n {
        write!(source, "{}{i}", if i == 0 { "" } else { ", " }).unwrap();
    }
    source.push_str(")\n    println(w == w.copy(p0 = 1))\n}\n");
    source
}

/// One enum class of `n` entries with a property, a member function whose `when` names every
/// entry, a loop over `entries` and a `valueOf` (D19 of `data-enum-sealed`): the static table
/// and the exhaustiveness over entries are linear in the entries.
fn enum_entries(n: usize) -> String {
    format!(
        "import /prism/core
         enum class E(val weight: Int) {{
    {};
    fun next(): Int = when (this) {{
{}    }}
}}
         fun main() {{
    var total = 0
    for (e in E.entries) {{ total += e.weight + e.next() }}
    println(total + E.valueOf(\"V0\").ordinal)
}}
",
        join(
            n,
            ",
    ",
            |i| format!("V{i}({i})")
        ),
        join(n, "", |i| format!(
            "        V{i} -> {}
",
            i + 1
        )),
    )
}

/// `n / 8` enum classes of eight entries with a property and a member, each used through its
/// name, `entries`, a `when`, a property read and an `Any` (D19 of `data-enum-sealed`): an
/// enum class costs its static table, its entry table and its members, and nothing per use.
fn enum_classes(n: usize) -> String {
    let count = (n / 8).max(1);
    let mut source = String::from(
        "import /prism/core
",
    );
    for c in 0..count {
        write!(
            source,
            "enum class E{c}(val w: Int) {{
    A(1), B(2), C(3), D(4), F(5), G(6), H(7), I(8);
    fun twice(): Int = w * 2
}}
             fun use{c}(): Int {{
    val word: Any = E{c}.C
    var total = if (word is E{c}) 1 else 0
    for (e in E{c}.entries) {{ total += e.twice() }}
    return total + when (E{c}.B) {{
        E{c}.A -> 1
        else -> E{c}.D.w
    }}
}}
"
        )
        .unwrap();
    }
    source.push_str(
        "fun main() {
    var total = 0
",
    );
    for c in 0..count {
        writeln!(source, "    total += use{c}()").unwrap();
    }
    source.push_str(
        "    println(total)
}
",
    );
    source
}

/// `n` objects with a property and a member each, each read through its name (D19 of
/// `data-enum-sealed`): an object costs its class and its hidden instance, and a read the
/// storage's test.
fn objects(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core
",
    );
    for i in 0..n {
        writeln!(
            source,
            "object O{i} {{ var count: Int = {i}; fun next(): Int = count + 1 }}"
        )
        .unwrap();
    }
    source.push_str(
        "fun main() {
    var total = 0
",
    );
    for i in 0..n {
        writeln!(source, "    O{i}.count += 1; total += O{i}.next()").unwrap();
    }
    source.push_str(
        "    println(total)
}
",
    );
    source
}

/// One sealed interface of `n` subtypes, data classes and data objects in turn, and a `when`
/// with an `is` branch (or the object's value) per subtype reading its property, without
/// `else` (D19 of `data-enum-sealed`): exhaustiveness is one walk of the subtypes per branch.
fn sealed_whens(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core
sealed interface S {
",
    );
    for i in 0..n {
        if i % 2 == 0 {
            writeln!(source, "    data class C{i}(val v: Int) : S").unwrap();
        } else {
            writeln!(source, "    data object D{i} : S").unwrap();
        }
    }
    source.push_str(
        "}
fun value(s: S): Int = when (s) {
",
    );
    for i in 0..n {
        if i % 2 == 0 {
            writeln!(source, "    is S.C{i} -> s.v + {i}").unwrap();
        } else {
            writeln!(source, "    S.D{i} -> {i}").unwrap();
        }
    }
    source.push_str(
        "}
fun main() {
    println(value(S.C0(1)))
}
",
    );
    source
}

/// `n / 8` sealed interfaces of eight subtypes each, and for each a `when` statement and a
/// `when` expression over it (D19 of `data-enum-sealed`): many small hierarchies and many
/// `when`s cost what their classes and branches cost.
fn sealed_subtypes(n: usize) -> String {
    let count = (n / 8).max(1);
    let mut source = String::from(
        "import /prism/core
",
    );
    for c in 0..count {
        writeln!(source, "sealed interface S{c} {{").unwrap();
        for i in 0..7 {
            writeln!(source, "    data class A{i}(val v: Int) : S{c}").unwrap();
        }
        writeln!(source, "    data object Z : S{c}\n}}").unwrap();
        writeln!(source, "fun use{c}(s: S{c}): Int {{\n    when (s) {{").unwrap();
        for i in 0..7 {
            writeln!(source, "        is S{c}.A{i} -> println(s.v)").unwrap();
        }
        writeln!(source, "        S{c}.Z -> println(0)\n    }}").unwrap();
        writeln!(
            source,
            "    return when (s) {{ is S{c}.A0 -> s.v; S{c}.Z -> 0; else -> 1 }}\n}}"
        )
        .unwrap();
    }
    source.push_str(
        "fun main() {
    var total = 0
",
    );
    for c in 0..count {
        writeln!(source, "    total += use{c}(S{c}.A3({c}))").unwrap();
    }
    source.push_str(
        "    println(total)
}
",
    );
    source
}

/// `n / 8` open classes of eight overloaded members (four names, an `Int` and a `String`
/// overload each), each extended by a class that overrides one overload and adds a `Long`
/// one, and `n` call sites choosing among them through both types (D3 and D12 of
/// `class-constructors-and-overloads`).
fn overloaded_members(n: usize) -> String {
    let classes = (n / 8).max(1);
    let names = ["a", "b", "c", "d"];
    let mut source = String::from("import /prism/core\n");
    for class in 0..classes {
        writeln!(source, "open class O{class}(val seed: Int) {{").unwrap();
        for name in names {
            writeln!(source, "    open fun {name}(x: Int): Int = seed + x").unwrap();
            writeln!(
                source,
                "    open fun {name}(x: String): Int = seed + x.length"
            )
            .unwrap();
        }
        writeln!(source, "}}\nclass P{class} : O{class}(1) {{").unwrap();
        writeln!(source, "    override fun a(x: Int): Int = 2 + x").unwrap();
        writeln!(source, "    fun a(x: Long): Int = 3").unwrap();
        source.push_str("}\n");
    }
    source.push_str("fun main() {\n    var sum = 0\n");
    for site in 0..n {
        let class = site % classes;
        let name = names[site % 4];
        let argument = match site % 3 {
            0 => "1".to_string(),
            1 => "\"ab\"".to_string(),
            _ => site.to_string(),
        };
        if site % 2 == 0 {
            writeln!(source, "    sum += P{class}().{name}({argument})").unwrap();
        } else {
            writeln!(
                source,
                "    val o{site}: O{class} = P{class}()\n    sum += o{site}.{name}({argument})"
            )
            .unwrap();
        }
    }
    source.push_str("    println(sum)\n}\n");
    source
}

/// `n` classes in chains of depth 8, each level overriding the member the level above added and
/// adding one, each leaf constructed and its members called through the root (D10 and D24 of
/// `interfaces-and-inheritance`): a table per class, with a prefix per ancestor.
fn deep_hierarchies(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for chain in 0..n / 8 {
        writeln!(
            source,
            "public open class H{chain}x0 {{\n    public open fun m0(): Int = 0\n}}"
        )
        .unwrap();
        for level in 1..8 {
            let above = level - 1;
            let open = if level == 7 { "" } else { "open " };
            writeln!(
                source,
                "public {open}class H{chain}x{level} : H{chain}x{above}() {{\n    override fun m{above}(): Int = {level}\n    public open fun m{level}(): Int = {level}\n}}"
            )
            .unwrap();
        }
        writeln!(
            source,
            "fun use{chain}(): Int {{\n    val x: H{chain}x0 = H{chain}x7()\n    val y = H{chain}x7()\n    return x.m0() + y.m6() + y.m7()\n}}"
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    println(use0())\n}\n");
    source
}

/// An interface of `n` members, four classes implementing it, and each member called once
/// through the interface (D10 of `interfaces-and-inheritance`): an interface table of `n`
/// positions per class.
fn wide_interfaces(n: usize) -> String {
    let mut source = String::from("import /prism/core\npublic interface Wide {\n");
    for i in 0..n {
        writeln!(source, "    public fun f{i}(): Int").unwrap();
    }
    source.push_str("}\n");
    for class in 0..4 {
        writeln!(source, "public class W{class} : Wide {{").unwrap();
        for i in 0..n {
            writeln!(source, "    override fun f{i}(): Int = {class}").unwrap();
        }
        source.push_str("}\n");
    }
    source.push_str("fun total(w: Wide): Int {\n    var sum = 0\n");
    for i in 0..n {
        writeln!(source, "    sum += w.f{i}()").unwrap();
    }
    source.push_str("    return sum\n}\nfun main() {\n    println(total(W0()))\n}\n");
    source
}

/// One open class of 16 members and `n / 16` subclasses overriding all of them, `n`
/// overrides in all, each subclass constructed and called through the base (D5 and D10 of
/// `interfaces-and-inheritance`).
fn many_overrides(n: usize) -> String {
    let mut source = String::from("import /prism/core\npublic open class Base {\n");
    for i in 0..16 {
        writeln!(source, "    public open fun m{i}(): Int = {i}").unwrap();
    }
    source.push_str("}\n");
    for class in 0..n / 16 {
        writeln!(source, "public class S{class} : Base() {{").unwrap();
        for i in 0..16 {
            writeln!(source, "    override fun m{i}(): Int = {class}").unwrap();
        }
        writeln!(
            source,
            "}}\nfun use{class}(): Int {{\n    val b: Base = S{class}()\n    return b.m{}()\n}}",
            class % 16
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    println(use0())\n}\n");
    source
}

/// `n` interfaces of one member, `n` classes each implementing four of them, and `n` calls
/// through an interface (D8 and D9 of `interfaces-and-inheritance`): a directory of four
/// entries per class, searched for a size and a shift.
fn interface_calls(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..n {
        writeln!(
            source,
            "public interface I{i} {{\n    public fun g{i}(): Int\n}}"
        )
        .unwrap();
    }
    for i in 0..n {
        let listed: Vec<usize> = (0..4).map(|k| (i + k) % n).collect();
        writeln!(
            source,
            "public class K{i} : {} {{",
            listed
                .iter()
                .map(|j| format!("I{j}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
        .unwrap();
        for j in &listed {
            writeln!(source, "    override fun g{j}(): Int = {i}").unwrap();
        }
        writeln!(source, "}}\nfun c{i}(x: I{i}): Int = x.g{i}()").unwrap();
    }
    source.push_str("fun main() {\n    println(c0(K0()))\n}\n");
    source
}

/// `n` functions reading and writing by index through operator members (D7 of
/// `kotlin-collections`): `get` and `set` of an interface and of a class implementing it, a
/// compound assignment evaluating the receiver and the index once.
fn index_calls(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core\n\
         public interface Cells {\n    public operator fun get(index: Int): Int\n\n    \
         public operator fun set(index: Int, value: Int): Unit\n}\n\
         public class Row(public var a: Int, public var b: Int) : Cells {\n    \
         override fun get(index: Int): Int = if (index == 0) a else b\n\n    \
         override fun set(index: Int, value: Int) {\n        \
         if (index == 0) a = value else b = value\n    }\n}\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun c{i}(cells: Cells, row: Row): Int {{\n    cells[{k}] = cells[{j}] + {i}\n    \
             cells[{k}] += 1\n    row[{j}] = row[{k}]\n    return cells[{j}] + row[{k}]\n}}",
            k = i % 2,
            j = (i + 1) % 2
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    val r = Row(1, 2)\n    println(c0(r, r))\n}\n");
    source
}

/// `n` `for` loops over Kotlin's iteration protocol (D6 of `kotlin-collections`): over an
/// interface whose `iterator()` returns the library's `Iterator`, and over a class.
fn iterable_loops(n: usize) -> String {
    let mut source = String::from(
        "\
         import /prism/core\n\
         public interface Source {\n    public operator fun iterator(): Iterator<Int>\n}\n\
         public class Down(public var n: Int) : Iterator<Int> {\n    \
         override fun hasNext(): Boolean = n > 0\n\n    \
         override fun next(): Int {\n        n -= 1\n        return n\n    }\n}\n\
         public class Count(public val from: Int) : Source {\n    \
         override fun iterator(): Iterator<Int> = Down(from)\n}\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun l{i}(s: Source, c: Count): Int {{\n    var total = {i}\n    \
             for (x in s) total += x\n    for (y in c) {{\n        \
             if (y == {i}) break\n        total += y\n    }}\n    return total\n}}"
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    val c = Count(3)\n    println(l0(c, c))\n}\n");
    source
}

/// `n` functions each building a list, a map and a set of eight elements with the library's
/// constructors (D19 of `kotlin-collections`): calls of generic functions over one instance
/// each, and the classes of the collections compiled once.
fn collection_literals(n: usize) -> String {
    let mut source = String::from(
        "\
         import /prism/collections/map_of\n\
         import /prism/collections/mutable_list_of\n\
         import /prism/collections/set_of\n\
         import /prism/core\n\
         import /prism/core/pair\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun c{i}(): Int {{\n    val xs = mutableListOf({i}, 1, 2, 3, 4, 5, 6, 7)\n    \
             val m = mutableMapOf(\"a\" to {i}, \"b\" to 1, \"c\" to 2, \"d\" to 3, \"e\" to 4, \
             \"f\" to 5, \"g\" to 6, \"h\" to 7)\n    \
             val s = setOf({i}, 1, 2, 3, 4, 5, 6, 7)\n    return xs.size + m.size + s.size\n}}"
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    println(c0())\n}\n");
    source
}

/// `n` generic classes implementing `Iterable<E>`, each with its iterator class implementing
/// `Iterator<E>` (D19 of `kotlin-collections`): tables, thunks and the protocol's calls.
fn collection_classes(n: usize) -> String {
    let mut source = String::from(
        "\
         import /prism/core\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "public class S{i}<E>(public val first: E, public val second: E) : Iterable<E> {{\n    \
             override fun iterator(): Iterator<E> = W{i}(this)\n}}\n\
             public class W{i}<E>(private val source: S{i}<E>) : Iterator<E> {{\n    \
             private var at: Int = 0\n\n    \
             override fun hasNext(): Boolean = at < 2\n\n    \
             override fun next(): E {{\n        at += 1\n        \
             return if (at == 1) source.first else source.second\n    }}\n}}\n\
             fun t{i}(): Int {{\n    var n = 0\n    for (x in S{i}({i}, 1)) n += x\n    return n\n}}"
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    println(t0())\n}\n");
    source
}

/// `n` chains of Kotlin collection operators (`filter`, `map`, `sortedBy`, `sorted`, `groupBy`,
/// `associate`, `flatMap`, `joinToString`) at `n` distinct element classes (D19 of
/// `kotlin-collections`): generic extension calls and closure lambdas over distinct element types.
fn collection_operators(n: usize) -> String {
    let mut source = String::from(
        "\
         import /prism/collections/associate\n\
         import /prism/collections/filter\n\
         import /prism/collections/flat_map\n\
         import /prism/collections/group_by\n\
         import /prism/collections/join_to_string\n\
         import /prism/collections/list_of\n\
         import /prism/collections/map\n\
         import /prism/collections/sorted\n\
         import /prism/core\n\
         import /prism/core/pair\n",
    );
    for i in 0..n {
        if i % 2 == 0 {
            writeln!(
                source,
                "class E{i}(val key: Int, val label: String)\n\
                 fun op{i}(): Int {{\n    \
                 val xs = listOf(E{i}({i}, \"a\"), E{i}(1, \"b\"))\n    \
                 val ys = xs.filter {{ it.key > 0 }}.sortedBy {{ it.key }}.map {{ it.key }}.sorted()\n    \
                 return ys.size\n}}"
            )
            .unwrap();
        } else {
            writeln!(
                source,
                "class E{i}(val key: Int, val label: String)\n\
                 fun op{i}(): Int {{\n    \
                 val xs = listOf(E{i}({i}, \"a\"), E{i}(1, \"b\"))\n    \
                 val g = xs.groupBy {{ it.key }}\n    \
                 val m = xs.associate {{ it.label to it.key }}\n    \
                 val text = xs.flatMap {{ listOf(it.label) }}.joinToString(\",\")\n    \
                 return g.size + m.size + text.length\n}}"
            )
            .unwrap();
        }
    }
    source.push_str("fun main() {\n    println(op0() + op1())\n}\n");
    source
}

/// `n` object expressions and `n` lambdas converted to a `fun interface`, each in a function of
/// its own and capturing what the function is given (D18 of `interfaces-and-inheritance`): a
/// class per expression, registered where the expression is checked, its captures found by one
/// walk of its members.
fn object_expressions(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core\n\
         public class Model(public var count: Int)\n\
         public interface Listener {\n    public fun fire(x: Int): Int\n\n    \
         public fun twice(x: Int): Int = fire(fire(x))\n}\n\
         public fun interface Transform {\n    public fun apply(x: Int): Int\n}\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun make{i}(m: Model, step: Int): Listener = object : Listener {{\n    \
             override fun fire(x: Int): Int {{\n        m.count += step\n        \
             return x + m.count + {i}\n    }}\n}}\n\
             fun sam{i}(k: Int): Transform = Transform {{ it * k + {i} }}"
        )
        .unwrap();
    }
    source.push_str(
        "fun main() {\n    val m = Model(0)\n    println(make0(m, 1).twice(2) + sam0(3).apply(1))\n}\n",
    );
    source
}

/// `n` functions each with a `try` / `catch` / `finally` expression, capturing a `var`,
/// containing an early `return`, one catch reading its bound exception and one catch ignoring its
/// parameter (D9 of `exceptions-surface`): every stage must grow linearly in `n`.
fn try_blocks(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core\nimport /prism/core/exceptions\n\
         fun step(x: Int): Int {\n    if (x < 0) throw IllegalArgumentException(\"neg\")\n    return x + 1\n}\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun t{i}(x: Int): Int {{\n\
             \x20   var acc = {i}\n\
             \x20   val v = try {{\n\
             \x20       if (x == 0) return acc\n\
             \x20       acc += step(x)\n\
             \x20       acc\n\
             \x20   }} catch (e: IllegalArgumentException) {{\n\
             \x20       (e.message ?: \"\").length\n\
             \x20   }} catch (e: ArithmeticException) {{\n\
             \x20       -1\n\
             \x20   }} finally {{\n\
             \x20       acc += 1\n\
             \x20   }}\n\
             \x20   return v + acc\n\
             }}"
        )
        .unwrap();
    }
    source.push_str("fun main() {\n    println(t0(1))\n}\n");
    source
}

/// One chain of classes `d` deep, each level overriding the member the level above added and
/// adding one, the leaf called through the root (D10 of `interfaces-and-inheritance`): the
/// tables hold `d^2 / 2` positions in all.
fn hierarchy_depth(d: usize) -> String {
    let mut source = String::from(
        "import /prism/core\npublic open class L0 {\n    public open fun m0(): Int = 0\n}\n",
    );
    for level in 1..d {
        let above = level - 1;
        writeln!(
            source,
            "public open class L{level} : L{above}() {{\n    override fun m{above}(): Int = {level}\n    public open fun m{level}(): Int = {level}\n}}"
        )
        .unwrap();
    }
    writeln!(
        source,
        "fun main() {{\n    val x: L0 = L{}()\n    println(x.m0())\n}}",
        d - 1
    )
    .unwrap();
    source
}

/// Calls nested `n` deep through their trailing lambdas, each declaring its parameter.
fn nested_lambdas_with_parameters(n: usize) -> String {
    nests(
        "fun apply(x: Int, f: (Int) -> Int): Int = f(x)\n",
        "fun main() { println(f0()) }\n",
        n,
        |n, k| {
            let mut body = String::from("apply(0) { a0 -> ");
            for i in 1..n {
                write!(body, "apply(a{} + 1) {{ a{i} -> ", i - 1).unwrap();
            }
            write!(body, "a{}", n - 1).unwrap();
            body.push_str(&" }".repeat(n));
            format!("fun f{k}(): Int = {body}\n")
        },
    )
}

/// Generic calls nested `n` deep through their trailing lambdas, each declaring its parameter,
/// whose type the call infers from its first argument.
fn nested_generic_lambdas(n: usize) -> String {
    nests(
        "fun <T> applyTo(x: T, f: (T) -> T): T = f(x)\n",
        "fun main() { println(f0()) }\n",
        n,
        |n, k| {
            let mut body = String::from("applyTo(0) { a0 -> ");
            for i in 1..n {
                write!(body, "applyTo(a{} + 1) {{ a{i} -> ", i - 1).unwrap();
            }
            write!(body, "a{}", n - 1).unwrap();
            body.push_str(&" }".repeat(n));
            format!("fun f{k}(): Int = {body}\n")
        },
    )
}

/// Generic calls nested `n` deep through their trailing lambdas, each using its implicit `it`
/// and returning a type the call infers from the lambda's body, so each lambda is checked
/// after the call's other arguments (D17 of `generics`).
fn nested_generic_implicit_lambdas(n: usize) -> String {
    nests(
        "fun <T, R> map(x: T, f: (T) -> R): R = f(x)\n",
        "fun main() { println(f0()) }\n",
        n,
        |n, k| {
            let mut body = String::from("map(0) { ");
            for _ in 1..n {
                body.push_str("map(it + 1) { ");
            }
            body.push_str("it");
            body.push_str(&" }".repeat(n));
            format!("fun f{k}(): Int = {body}\n")
        },
    )
}

/// A compose UI nested `n` deep: layouts and buttons with a click handler, a text in each.
/// The backend does not compile composables yet, so only the front end is timed.
fn nested_compose_ui(n: usize) -> String {
    nests(
        "compose fun Column(content: compose () -> Unit) { content() }\n\
         compose fun Button(onClick: () -> Unit, content: compose () -> Unit) { content() }\n\
         compose fun Text(text: String) {}\n",
        "",
        n,
        |n, k| {
            let mut body = String::new();
            for i in 0..n {
                if i % 2 == 0 {
                    write!(body, "Column {{ Text(\"{i}\"); ").unwrap();
                } else {
                    write!(body, "Button({{ println({i}) }}) {{ ").unwrap();
                }
            }
            body.push_str("Text(\"end\")");
            body.push_str(&" }".repeat(n));
            format!("compose fun Screen{k}() {{ {body} }}\n")
        },
    )
}

/// One composable calling `n` skippable composables (D24 of `compose-transform`).
fn composable_calls(n: usize) -> String {
    format!(
        "compose fun Badge(n: Int) {{ }}\n\
         compose fun Screen(k: Int) {{\n{}\n}}\n\
         fun main() {{ val c = composition {{ Screen(1) }} }}\n",
        join(n, "\n", |i| format!(
            "Badge({})",
            if i % 2 == 0 { "k" } else { "1" }
        )),
    )
}

/// `n` sequential `if`s, each calling a composable in its branch.
fn composable_branches(n: usize) -> String {
    format!(
        "compose fun Badge(n: Int) {{ }}\n\
         compose fun Screen(k: Int) {{\n{}\n}}\n\
         fun main() {{ val c = composition {{ Screen(1) }} }}\n",
        join(n, "\n", |i| format!(
            "if (k > {i}) {{ Badge({i}) }} else {{ Badge(k) }}"
        )),
    )
}

/// `if`s nested `n` deep, each branch calling a composable.
fn nested_composable_branches(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        write!(body, "if (k > {i}) {{ Badge({i}); ").unwrap();
    }
    body.push_str(&" }".repeat(n));
    format!(
        "compose fun Badge(n: Int) {{ }}\n\
         compose fun Screen(k: Int) {{ {body} }}\n\
         fun main() {{ val c = composition {{ Screen(1) }} }}\n",
    )
}

/// `n` skippable composables of four stable parameters, each calling the previous one.
fn many_composables(n: usize) -> String {
    let mut source = String::from("struct Point : Copy { val x: Int }\n");
    for i in 0..n {
        let call = if i == 0 {
            String::new()
        } else {
            format!("Item{}(a, b, c, p)", i - 1)
        };
        writeln!(
            source,
            "compose fun Item{i}(a: Int, b: Bool, c: Double, p: Point) {{ {call} }}"
        )
        .unwrap();
    }
    writeln!(
        source,
        "fun main() {{ val c = composition {{ Item{}(1, true, 1.0, Point(2)) }} }}",
        n - 1
    )
    .unwrap();
    source
}

/// `n` content lambdas passed to a composable.
fn composable_lambdas(n: usize) -> String {
    format!(
        "compose fun Column(content: compose () -> Unit) {{ content() }}\n\
         compose fun Text(n: Int) {{ }}\n\
         compose fun Screen(k: Int) {{\n{}\n}}\n\
         fun main() {{ val c = composition {{ Screen(1) }} }}\n",
        join(n, "\n", |i| format!("Column {{ Text({i}); Text(k) }}")),
    )
}

/// `n` uses of the state library (D12 of `library-state`), which the compiler checks and
/// lowers as calls of library functions and properties: one composable reading `n` times a
/// state of `Int`, a state of `String` it gives a composable without a copy, and a state list,
/// and one handler of `n` compound assignments, writes and state list changes.
fn library_state_uses(n: usize) -> String {
    let reads = join(n, "\n", |_| {
        "println(count.value)\nLabel(name.value)\nprintln(items.size)".to_string()
    });
    let writes = join(n, "\n", |i| {
        format!("count.value += 1\nname.value = \"x\"\nitems.add({i})")
    });
    format!(
        "compose fun Label(s: &String) {{ }}\n\
         compose fun Reads(count: State<Int>, name: State<String>, items: SnapshotStateList<Int>) {{\n{reads}\n}}\n\
         fun main() {{\n\
         val count = mutableStateOf(0)\n\
         val name = mutableStateOf(\"a\")\n\
         val items = mutableStateListOf(0)\n\
         val onClick = {{\n{writes}\n}}\n\
         onClick()\n\
         val c = composition {{ Reads(count, name, items) }}\n\
         }}\n"
    )
}

/// `n` composables each passing borrows to skippable callees (D1 to D4 of
/// `composable-arguments-outlive`): shared items of a state's list through a `for` loop and a
/// `key` lambda (shares), a field of a borrowed parameter (durable), and a local (moved), so the
/// type checker classifies each argument and the transform keeps it.
fn durable_arguments(n: usize) -> String {
    let mut source = String::from(
        "struct Item { val id: Int, val title: String }\n\
         compose fun Show(s: &String) { }\n\
         compose fun Row(item: &Item) { Show(item.title) }\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "compose fun Screen{i}(items: State<List<Rc<Item>>>, item: &Item) {{\n\
             for (it in items.value) {{ key(it.id) {{ Row(it) }} }}\n\
             Show(item.title)\n\
             val local = \"a\" + \"{i}\"\n\
             Show(local)\n\
             }}"
        )
        .unwrap();
    }
    writeln!(
        source,
        "fun main() {{ val items = mutableStateOf(listOf(Rc(Item(1, \"a\")))); val item = Item(2, \"b\"); \
         val c = composition {{ Screen{}(items, item) }} }}",
        n - 1
    )
    .unwrap();
    source
}

/// `n` composables each forwarding a function reference from inside a content lambda, sharing
/// it among three callbacks made in a loop, and giving a callback that writes a field of a
/// borrowed item (D7 and D12 of `composable-arguments-outlive`): kept closures with copied,
/// pointer and forwarded captures, and the kept values of their calls.
fn kept_callbacks(n: usize) -> String {
    let mut source = String::from(
        "struct Todo { val id: Int, var done: Bool }\n\
         compose fun Row(content: compose () -> Unit) { content() }\n\
         compose fun Button(onClick: &() -> Unit) { }\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "compose fun Item{i}(todo: &Todo, onSelect: &(Int) -> Unit) {{\n\
             Row {{ Button(onClick = {{ onSelect({i}) }}) }}\n\
             for (k in 1..3) {{ Button(onClick = {{ onSelect(k) }}) }}\n\
             Button(onClick = {{ todo.done = true; onSelect(todo.id) }})\n\
             }}"
        )
        .unwrap();
    }
    let calls = join(n, "\n", |i| {
        format!("Item{i}(todo, onSelect = {{ println(it) }})")
    });
    writeln!(
        source,
        "compose fun Screen(todo: &Todo) {{\n{calls}\n}}\n\
         fun main() {{ val t = Todo(1, false); val c = composition {{ Screen(t) }} }}"
    )
    .unwrap();
    source
}

/// One closure kept for a composable call, capturing `n` locals and `n` places reached through
/// a borrowed parameter (D7 of `composable-arguments-outlive`): the width of one kept closure's
/// environment and of its equality entry. The locals are computed in one block: a kept closure
/// copies its `Copy` captures, and reading `n` values defined in `n` blocks of a chain costs
/// Cranelift's SSA construction `n` steps each, as it does for any owning closure.
fn lambda_captures(n: usize) -> String {
    let mut source = String::from("compose fun Count(n: &() -> Int) { }\n");
    writeln!(
        source,
        "struct Wide {{ {} }}",
        join(n, ", ", |i| format!("val s{i}: String"))
    )
    .unwrap();
    writeln!(
        source,
        "compose fun Screen(wide: &Wide, tick: State<Int>) {{\nval base = tick.value\n{}\nCount(n = {{ var t = 0\n{}\n{}\nt }})\n}}",
        join(n, "\n", |i| format!("val v{i} = base + {i}")),
        join(n, "\n", |i| format!("t += v{i}")),
        join(n, "\n", |i| format!("t += wide.s{i}.length")),
    )
    .unwrap();
    source
}

/// One closure capturing `n` locals.
fn many_captures(n: usize) -> String {
    format!(
        "fun run(f: () -> Int): Int = f()\n\
         fun main() {{\n{}\nprintln(run {{ var t = 0\n{}\nt }})\n}}\n",
        join(n, "\n", |i| format!("val v{i} = {i}")),
        join(n, "\n", |i| format!("t += v{i}")),
    )
}

/// One closure borrowing `n` distinct nested fields of a struct binding, and one escaping
/// closure copying `n` of them through a reference (`path-captures`): the width of a closure's
/// paths of one binding, which the capture pass sorts and merges.
fn field_path_captures(n: usize) -> String {
    format!(
        "struct Inner {{ val a: Int, val b: Int }}\n\
         struct S {{ {} }}\n\
         struct Button {{ val onClick: () -> Int }}\n\
         fun run(f: () -> Int): Int = f()\n\
         fun make(r: &S): Button = Button({{ var t = 0\n{}\nt }})\n\
         fun main() {{\nval s = S({})\nprintln(run {{ var t = 0\n{}\nt }})\nprintln(make(s).onClick())\n}}\n",
        join(n, ", ", |i| format!("val f{i}: Inner")),
        join(n, "\n", |i| format!("t += r.f{i}.{}", if i % 2 == 0 { "a" } else { "b" })),
        join(n, ", ", |i| format!("Inner({i}, 1)")),
        join(n, "\n", |i| format!("t += s.f{i}.a + s.f{}.b", (i + 1) % n)),
    )
}

/// Closures nested `n` deep, each reading the same paths of two outer bindings, one through a
/// reference, the innermost escaping and copying them (`path-captures`): the propagation of a
/// closure's paths to its parents.
fn nested_path_captures(n: usize) -> String {
    let mut body = String::new();
    for _ in 1..n {
        body.push_str("run { val v = p.x.a + q.y; ");
    }
    body.push_str("store { p.x.a + q.y + p.y }");
    body.push_str(&" }".repeat(n - 1));
    format!(
        "struct Inner {{ val a: Int }}\n\
         struct P {{ val x: Inner, val y: Int }}\n\
         fun run(f: () -> Int): Int = f()\n\
         fun store(f: escaping () -> Int): Int = f()\n\
         fun f(p: &P, q: P): Int = {body}\n\
         fun main() {{ println(f(P(Inner(1), 2), P(Inner(3), 4))) }}\n"
    )
}

/// `n` uses of functions as values, each an adapter closure.
fn many_adapters(n: usize) -> String {
    format!(
        "fun show(n: Int?): Int = n ?: 0\nfun apply(f: (Int) -> Int): Int = f(1)\n\
         fun main() {{\nvar total = 0\n{}\nprintln(total)\n}}\n",
        join(n, "\n", |_| "total += apply(show)".to_string()),
    )
}

/// The toolkit files a UI program imports (`ui-toolkit`): every file of the toolkit's four
/// directories, which the UI shapes import one by one.
fn toolkit() -> Vec<&'static str> {
    prism_library::MODULES
        .iter()
        .map(|(path, _)| *path)
        .filter(|path| {
            ["ui", "foundation", "layout", "material3"]
                .iter()
                .any(|directory| path.starts_with(&format!("prism/compose/{}/", directory)))
        })
        .collect()
}

/// The import lines of every toolkit file.
fn toolkit_imports() -> String {
    let files = toolkit();
    join(files.len(), "\n", |i| format!("import /{}", files[i]))
}

/// One composable calling `n` toolkit composables with modifier chains inside a `Column`
/// (D19 of `ui-toolkit`): texts with a padded, filling chain, and buttons with a size and a
/// click handler capturing nothing.
fn ui_calls(n: usize) -> String {
    let imports = toolkit_imports();
    format!(
        "{imports}\n\
         compose fun Screen(k: Int) {{\n\
         Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {{\n{}\n}}\n}}\n\
         fun main() {{ runApp {{ Screen(1) }} }}\n",
        join(n, "\n", |i| if i % 2 == 0 {
            format!("Text(\"item {i}\", modifier = Modifier.padding(4.dp).fillMaxWidth())")
        } else {
            "Button(onClick = { }, modifier = Modifier.size(40.dp)) { Text(\"b\") }".to_string()
        }),
    )
}

/// `n` composables each calling `Layout` with a measure policy that measures its children,
/// sums their sizes and places them in its placement block (`layout-primitive` D18): a lambda
/// with a receiver checked against the policy's function type, a nested lambda with the
/// placement scope's receiver, and context calls of `place`.
fn layout_policies(n: usize) -> String {
    let imports = toolkit_imports();
    let mut source = format!("{imports}\n");
    for i in 0..n {
        writeln!(
            source,
            "compose fun Layout{i}(content: compose () -> Unit) {{\n\
             Layout(content = content) {{ measurables, constraints ->\n\
             val placeables = measurables.map {{ it.measure(constraints) }}\n\
             var width = 0\n\
             var height = 0\n\
             for (placeable in placeables) {{\n\
             width += placeable.width\n\
             height += placeable.height + {i}\n\
             }}\n\
             layout(width, height) {{\n\
             var y = 0\n\
             for (placeable in placeables) {{\n\
             placeable.place(0, y)\n\
             y += placeable.height\n\
             }}\n\
             }}\n\
             }}\n\
             }}"
        )
        .unwrap();
    }
    writeln!(
        source,
        "fun main() {{ runApp {{ Layout0 {{ Text(\"a\") }} }} }}"
    )
    .unwrap();
    source
}

/// `n` instances of a generic whose body builds a closure.
fn generic_closures(n: usize) -> String {
    let mut source = String::from(
        "fun run(f: () -> Int): Int = f()\n\
         fun <T : Copy> count(x: T, f: (T) -> Int): Int = run { f(x) + 1 }\n",
    );
    for i in 0..n {
        writeln!(source, "struct S{i} : Copy {{ val v: Int }}").unwrap();
    }
    writeln!(
        source,
        "fun main() {{\n{}\n}}",
        join(n, "\n", |i| format!(
            "println(count(S{i}({i})) {{ s -> s.v }})"
        ))
    )
    .unwrap();
    source
}

/// `n` handlers stored in structs, each capturing a string by move, built in one body and
/// called through a borrow (`escaping-closures`): the capture decision, owned environments
/// and their drop functions.
fn escaping_handlers(n: usize) -> String {
    let mut body = String::from("    var total = 0\n");
    for i in 0..n {
        writeln!(body, "    val s{i} = {i}.toString()").unwrap();
        writeln!(body, "    val b{i} = Button({{ s{i}.length }})").unwrap();
        writeln!(body, "    total += fire(b{i})").unwrap();
    }
    format!(
        "struct Button {{ val onClick: () -> Int }}\nfun fire(b: &Button): Int = b.onClick()\nfun main() {{\n{body}    println(total)\n}}\n"
    )
}

/// `n` functions, each returning a closure that owns a string and copies a handle, passed on
/// to an `escaping` parameter (`escaping-closures`).
fn returned_closures(n: usize) -> String {
    let mut source = String::from(
        "struct Handle : Copy { val id: Int }\nfun keep(f: escaping () -> Int): () -> Int = f\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun make{i}(s: String, h: Handle): () -> Int = keep {{ s.length + h.id + {i} }}"
        )
        .unwrap();
    }
    writeln!(
        source,
        "fun main() {{\n    var total = 0\n{}\n    println(total)\n}}",
        join(n, "\n", |i| format!(
            "    total += make{i}({i}.toString(), Handle({i}))()"
        ))
    )
    .unwrap();
    source
}

/// `n` closures, each stored in a `var` declared outside the block of what it captures, so
/// each owns that capture and borrows a counter (`escaping-closures`, D1 case 2). Each `var`
/// is declared in a block of its own: `n` function-typed `var`s live to the end of one body,
/// each holding a capture loan, are super-linear in the borrow checker's loan flow whether the
/// closures own anything or not (ROADMAP).
fn closures_kept_past_blocks(n: usize) -> String {
    let mut body = String::from("    val c = 1 > 0\n    var count = 0\n    var total = 0\n");
    for i in 0..n {
        writeln!(
            body,
            "    if (c) {{\n        var h: () -> Int = {{ 0 }}\n        if (c) {{ val s = {i}.toString(); h = {{ count += 1; s.length }} }}\n        total += h()\n    }}"
        )
        .unwrap();
    }
    format!("fun main() {{\n{body}    println(total + count)\n}}\n")
}

/// `n` function-typed `var`s that stay in scope to the end of one body, each re-pointed at a
/// closure that borrows a counter mutably, then called: `n` capture loans of one place, each
/// held to the end by a dead local (the loan flow's **Priority** follow-up of
/// `escaping-closures` in ROADMAP).
fn handlers_kept_to_end(n: usize) -> String {
    let mut body = String::from("    var count = 0\n    var total = 0\n");
    for i in 0..n {
        writeln!(
            body,
            "    var h{i}: () -> Int = {{ 0 }}\n    h{i} = {{ count += 1; 1 }}\n    total += h{i}()"
        )
        .unwrap();
    }
    format!("fun main() {{\n{body}    println(total + count)\n}}\n")
}

/// `n` handlers in `val`s, each borrowing a shared counter and a value of its own, all live
/// until they are called at the end of the body, with a read of the counter after each: `n`
/// live capture loans of one place, as a composable declaring many handlers holds them.
fn live_handlers(n: usize) -> String {
    let mut body = String::from("    var count = 0\n    var total = 0\n");
    for i in 0..n {
        writeln!(
            body,
            "    val v{i} = {i}\n    val h{i} = {{ count + v{i} }}\n    total += count"
        )
        .unwrap();
    }
    for i in 0..n {
        writeln!(body, "    total += h{i}()").unwrap();
    }
    format!("fun main() {{\n{body}    println(total)\n}}\n")
}

/// `n` calls of one name with 16 overloads, over 12 struct types and 4 counts, with defaults
/// (D18 of `overloads`): each call has an argument every candidate agrees on, an argument
/// typed alone that selects the overload, and a named argument.
fn overload_sets(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..12 {
        writeln!(
            source,
            "struct S{i} : Copy {{ val v: Int }}\nfun draw(tag: &String, s: S{i}, scale: Int = 1): Int = s.v * scale + {i}"
        )
        .unwrap();
    }
    source.push_str(
        "fun draw(tag: &String): Int = 0\n\
         fun draw(tag: &String, a: Int, b: Int, scale: Int = 1): Int = (a + b) * scale\n\
         fun draw(tag: &String, a: Int, b: Int, c: Int, scale: Int = 1): Int = (a + b + c) * scale\n\
         fun draw(tag: &String, a: Int, b: Int, c: Int, d: Int, scale: Int = 1): Int = (a + b + c + d) * scale\n",
    );
    let mut body = String::from("var total = 0\nval tag = \"t\"\n");
    for i in 0..n {
        if i % 8 == 7 {
            writeln!(body, "total += draw(tag, {i}, {i}, scale = 2)").unwrap();
        } else {
            writeln!(body, "total += draw(tag, S{}({i}), scale = 2)", i % 12).unwrap();
        }
    }
    write!(source, "fun main() {{\n{body}println(total)\n}}\n").unwrap();
    source
}

/// `n` calls of an extension with 16 overloads, each taking a trailing lambda, in chains of
/// eight, each call in the lambda of the one before (D18 of `overloads`). A quarter of the
/// calls choose between two candidates by their lambda's result, so a lambda checked once
/// per candidate would cost twice as much per level of nesting.
fn overload_lambdas(n: usize) -> String {
    const CHAIN: usize = 8;
    let mut source = String::from("import /prism/core\nstruct Box : Copy { val v: Int }\n");
    for i in 0..14 {
        writeln!(
            source,
            "struct K{i} : Copy {{ val v: Int }}\nfun Box.each(k: K{i}, body: (Int) -> Int): Int = body(v + k.v + {i})"
        )
        .unwrap();
    }
    source.push_str(
        "fun Box.each(body: () -> Int): Int = body()\n\
         fun Box.each(body: () -> Double): Double = body()\n",
    );
    let mut body = String::from("var total = 0\nval b = Box(1)\n");
    for chain in 0..n / CHAIN {
        let mut call = String::from("1");
        for level in (0..CHAIN).rev() {
            let index = chain * CHAIN + level;
            call = if level % 4 == 3 {
                format!("b.each {{ {call} }}")
            } else {
                format!(
                    "b.each(K{}({index})) {{ x{level} -> x{level} + {call} }}",
                    index % 14
                )
            };
        }
        writeln!(body, "total += {call}").unwrap();
    }
    write!(source, "fun main() {{\n{body}println(total)\n}}\n").unwrap();
    source
}

/// 1,024 calls of one name with `k` overloads over `k` struct types (D18 of `overloads`):
/// what a call costs in the number of its candidates.
fn overload_widths(k: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..k {
        writeln!(
            source,
            "struct W{i} : Copy {{ val v: Int }}\nfun draw(tag: &String, s: W{i}, scale: Int = 1): Int = s.v * scale + {i}"
        )
        .unwrap();
    }
    let mut body = String::from("var total = 0\nval tag = \"t\"\n");
    for i in 0..1024 {
        writeln!(body, "total += draw(tag, W{}({i}), scale = 2)", (i * 7) % k).unwrap();
    }
    write!(source, "fun main() {{\n{body}println(total)\n}}\n").unwrap();
    source
}

/// `n` functions, each calling the one before.
fn many_functions(n: usize) -> String {
    let mut source = String::from("fun f0(x: Int): Int = x\n");
    for i in 1..n {
        writeln!(source, "fun f{i}(x: Int): Int = f{}(x) + 1", i - 1).unwrap();
    }
    writeln!(source, "fun main() {{ println(f{}(0)) }}", n - 1).unwrap();
    source
}

/// `n` public functions, which Phase 1 puts in the ABI.
fn public_functions(n: usize) -> String {
    let mut source = String::from("package bench\npublic fun f0(x: Int): Int = x\n");
    for i in 1..n {
        writeln!(source, "public fun f{i}(x: Int): Int = f{}(x) + 1", i - 1).unwrap();
    }
    writeln!(source, "fun main() {{ println(f{}(0)) }}", n - 1).unwrap();
    source
}

/// A struct of `n` `String` fields, built, cloned, compared and dropped.
fn struct_fields(n: usize) -> String {
    format!(
        "struct S : Clone {{ {} }}\n\
         fun make(): S = S({})\n\
         fun main() {{ val s = make(); val t = s.clone(); println(s == t); println(t.f{}) }}\n",
        join(n, ", ", |i| format!("val f{i}: String")),
        join(n, ", ", |i| format!("{i}.toString()")),
        n - 1,
    )
}

/// An enum of `n` variants, matched by a `when` naming each one.
fn enum_variants(n: usize) -> String {
    format!(
        "enum E : Copy {{ {} }}\n\
         fun f(e: E): Int = when (e) {{\n{}}}\n\
         fun main() {{ println(f(E.V3(3))) }}\n",
        join(n, ", ", |i| format!("V{i}(Int)")),
        join(n, "", |i| format!("    E.V{i}(val x) -> x + {i}\n")),
    )
}

/// An enum of `n` variants holding a `Bool`, matched by a `when` with two patterns per variant,
/// whose exhaustiveness the checker works out.
fn when_patterns(n: usize) -> String {
    format!(
        "enum E : Copy {{ {} }}\n\
         fun f(e: E): Int = when (e) {{\n{}}}\n\
         fun main() {{ println(f(E.V3(true))) }}\n",
        join(n, ", ", |i| format!("V{i}(Bool)")),
        join(n, "", |i| format!(
            "    E.V{i}(true) -> {i}\n    E.V{i}(false) -> -{i}\n"
        )),
    )
}

/// `n` concatenations, in chains of eight.
fn string_concatenation(n: usize) -> String {
    let mut body = String::from("    var s = \"\"\n");
    for i in 0..n / 8 {
        writeln!(
            body,
            "    s = s + {}",
            join(8, " + ", |j| format!("\"{}\"", i * 8 + j))
        )
        .unwrap();
    }
    format!("fun main() {{\n{body}    println(s.length)\n}}\n")
}

/// `n` distinct string literals in one unit, half of them over 64 units of text that is not
/// ASCII, which carry an index (D7 of `strings-as-objects`): one static object each.
fn string_literals(n: usize) -> String {
    let mut body = String::from("    var total = 0\n");
    for i in 0..n {
        let text = if i % 2 == 0 {
            format!("literal {i}")
        } else {
            format!("{}{i}", "é".repeat(70))
        };
        writeln!(body, "    total += \"{text}\".length").unwrap();
    }
    format!("fun main() {{\n{body}    println(total)\n}}\n")
}

/// `n` consuming uses of string places (D10 of `strings-as-objects`): locals, a parameter and
/// a field shared into calls, bindings and constructions, each a share where it was a move or
/// an error.
fn string_shares(n: usize) -> String {
    let mut body = String::from("    val s = 1.toString()\n    val box = Holder(s)\n");
    for i in 0..n {
        match i % 4 {
            0 => writeln!(body, "    val a{i} = s").unwrap(),
            1 => writeln!(body, "    val a{i} = take(s, box.text)").unwrap(),
            2 => writeln!(body, "    val a{i} = Holder(box.text)").unwrap(),
            _ => writeln!(body, "    val a{i} = take(p, s)").unwrap(),
        }
    }
    format!(
        "struct Holder {{ val text: String }}\nfun take(a: String, b: String): Int = a.length + b.length\n\
         fun f(p: String) {{\n{body}}}\nfun main() {{ f(\"x\") }}\n"
    )
}

/// `n` `var` string fields of one struct, each read, lent (a share taken where it is lent)
/// and written in one body (D11 of `strings-as-objects`): no field access is taken.
fn string_fields(n: usize) -> String {
    let fields = join(n, ", ", |i| format!("var f{i}: String"));
    let arguments = join(n, ", ", |i| format!("\"{i}\""));
    let mut body = String::from("    var total = 0\n");
    for i in 0..n {
        writeln!(body, "    total += show(h.f{i}) + h.f{i}.length").unwrap();
        writeln!(body, "    h.f{i} = h.f{i} + \"!\"").unwrap();
    }
    format!(
        "struct Holder {{ {fields} }}\nfun show(s: &String): Int = s.length\n\
         fun f(h: &Holder): Int {{\n{body}    return total\n}}\n\
         fun main() {{ println(f(Holder({arguments}))) }}\n"
    )
}

/// `n` calls of the string library's functions (D20 of `strings-as-objects`), rotating over
/// six of its files: each call resolves among the imported extensions and their overloads.
fn string_members(n: usize) -> String {
    let calls = [
        "s.substring(1, 3).length",
        "s.indexOf(\"b\", 0)",
        "s.trim().length",
        "if (s.startsWith('a')) 1 else 0",
        "s.replace(\"a\", \"bb\").length",
        "s.padStart(9, '0').length",
    ];
    let mut body = String::from("    val s = \" abcd \" + n.toString()\n    var total = 0\n");
    for i in 0..n {
        writeln!(body, "    total += {}", calls[i % calls.len()]).unwrap();
    }
    format!(
        "import /prism/core\nimport /prism/text/index_of\nimport /prism/text/pad\n\
         import /prism/text/replace\nimport /prism/text/starts_with\n\
         import /prism/text/substring\nimport /prism/text/trim\n\
         fun f(n: Int): Int {{\n{body}    return total\n}}\n\
         fun main() {{ println(f(1)) }}\n"
    )
}

/// `n` strings, each borrowed, with every borrow live until the end.
fn live_borrows(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        writeln!(body, "    val s{i} = {i}.toString()").unwrap();
        writeln!(body, "    val r{i} = &s{i}").unwrap();
    }
    for i in 0..n {
        writeln!(body, "    println(r{i})").unwrap();
    }
    format!("fun main() {{\n{body}}}\n")
}

/// `n` strings live across `n` calls that can raise, moved away in creation order between
/// them: D8's hole pattern of `error-returns`, whose error paths must hold at most one drop per
/// string, with flags rather than a chain per call.
fn error_edges(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        writeln!(body, "    val s{i} = {i}.toString()").unwrap();
    }
    for i in 0..n {
        writeln!(body, "    g()").unwrap();
        writeln!(body, "    take(s{i})").unwrap();
    }
    format!("fun take(s: String) {{}}\nfun g() {{}}\nfun f() {{\n{body}}}\nfun main() {{ f() }}\n")
}

/// `n` run-time checks (a division, an element read) among `n` live strings (`error-returns`).
fn raise_sites(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        writeln!(body, "    val s{i} = {i}.toString()").unwrap();
        writeln!(body, "    total = total + xs[{i} % 3] / (d + {i})").unwrap();
    }
    for i in 0..n {
        writeln!(body, "    println(s{i})").unwrap();
    }
    format!(
        "import /prism/collections/list_of\nfun f(d: Int): Int {{\n    val xs = listOf(1, 2, 3)\n    var total = 0\n{body}    return total\n}}\nfun main() {{ println(f(1)) }}\n"
    )
}

/// `n` strings, half of them moved on one path only, so that their drops need flags.
fn moves_and_drops(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        writeln!(body, "    val s{i} = {i}.toString()").unwrap();
        if i % 2 == 0 {
            writeln!(body, "    if (c) take(s{i})").unwrap();
        }
    }
    format!(
        "fun take(s: String) {{}}\nfun f(c: Bool) {{\n{body}}}\nfun main() {{ f(true); f(false) }}\n"
    )
}

/// `n` word locals, each a share of a word read from a property (an `Any` property, and a
/// type-parameter property of a `Box<Any>`), live to the end of a body over many branches
/// (`generic-classes`: a word is shared where it is read), as `moves-and-drops` is for strings.
fn word_locals(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        if i % 2 == 0 {
            writeln!(body, "    val w{i} = h.item").unwrap();
        } else {
            writeln!(body, "    val w{i} = b.value").unwrap();
        }
        if i % 3 == 0 {
            writeln!(body, "    if (c) take(w{i})").unwrap();
        }
    }
    format!(
        "class Box<T>(var value: T)\nclass Holder(var item: Any)\nfun take(x: Any) {{}}\n\
         fun f(c: Bool, b: Box<Any>, h: Holder) {{\n{body}}}\n\
         fun main() {{ val h = Holder(1); val b = Box<Any>(\"x\"); f(true, b, h); f(false, b, h) }}\n"
    )
}

/// `n` generic classes of two type parameters, each with a property, two members and a
/// constructor, each used at four arguments: `Int`, `Long`, a class and an interface (D22 of
/// `generic-classes`).
fn generic_classes(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core\ninterface Named {\n    fun name(): Int\n}\nclass Pet(val id: Int) : Named {\n    override fun name(): Int = id\n}\n",
    );
    let mut body = String::new();
    for i in 0..n {
        writeln!(
            source,
            "class G{i}<A, B>(var first: A, val second: B) {{\n    fun get(): A = first\n    fun swap(x: A): A {{\n        val old = first\n        first = x\n        return old\n    }}\n}}"
        )
        .unwrap();
        writeln!(
            body,
            "    val a{i} = G{i}(1, 2L)\n    val b{i} = G{i}(2L, Pet({i}))\n    val c{i}: G{i}<Named, Int> = G{i}(Pet(1), 3)\n    total += a{i}.get() + a{i}.swap(4) + b{i}.get().toInt() + b{i}.second.id + c{i}.get().name() + c{i}.second"
        )
        .unwrap();
    }
    format!("{source}fun main() {{\n    var total = 0\n{body}    println(total)\n}}\n")
}

/// One `Box<T>` used at `n` distinct classes: no instance is made of it, so the `inst` stage
/// must not grow (D22 of `generic-classes`).
fn generic_uses(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core\nclass Box<T>(var value: T) {\n    fun get(): T = value\n}\n",
    );
    let mut body = String::new();
    for i in 0..n {
        writeln!(source, "class C{i}(val id: Int)").unwrap();
        writeln!(body, "    total += Box(C{i}({i})).get().id").unwrap();
    }
    format!("{source}fun main() {{\n    var total = 0\n{body}    println(total)\n}}\n")
}

/// `n / 8` chains of depth 8 of generic interfaces and classes passing their parameter down,
/// each leaf tested against its root with arguments (D22 of `generic-classes`): the supertype
/// map, memoized.
fn generic_hierarchies(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    let mut body = String::new();
    for chain in 0..n / 8 {
        writeln!(source, "interface R{chain}<T> {{\n    fun get(): T\n}}").unwrap();
        for level in 1..8 {
            let parent = if level == 1 {
                format!("R{chain}<T>")
            } else {
                format!("I{chain}x{}<T>", level - 1)
            };
            writeln!(source, "interface I{chain}x{level}<T> : {parent}").unwrap();
        }
        writeln!(
            source,
            "class L{chain}<T>(val v: T) : I{chain}x7<T> {{\n    override fun get(): T = v\n}}"
        )
        .unwrap();
        writeln!(
            body,
            "    val r{chain}: R{chain}<Int> = L{chain}({chain})\n    if (r{chain} is L{chain}<Int>) total += r{chain}.get()"
        )
        .unwrap();
    }
    format!("{source}fun main() {{\n    var total = 0\n{body}    println(total)\n}}\n")
}

/// `n / 8` interfaces with `out` or `in` parameters, of 8 members over their parameter: the
/// variance check, one walk per declared type (D22 of `generic-classes`).
fn variance_checks(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..n / 8 {
        if i % 2 == 0 {
            writeln!(source, "interface P{i}<out T> {{").unwrap();
            for m in 0..8 {
                writeln!(source, "    fun m{m}(): T").unwrap();
            }
        } else {
            writeln!(source, "interface Q{i}<in T> {{").unwrap();
            for m in 0..8 {
                writeln!(source, "    fun m{m}(x: T): Int").unwrap();
            }
        }
        writeln!(source, "}}").unwrap();
    }
    format!("{source}fun main() {{\n    println(0)\n}}\n")
}

/// `n` classes implementing `Comparator<C_i>` with typed overrides, called through the
/// interface, and `n / 16` members joined from a class and the interface, with thunks (D22 of
/// `generic-classes`).
fn generic_overrides(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core\ninterface Comparator<in T> {\n    fun compare(a: T, b: T): Int\n}\n",
    );
    let mut body = String::new();
    for i in 0..n {
        writeln!(source, "class C{i}(val id: Int)").unwrap();
        if i % 16 == 0 {
            writeln!(
                source,
                "open class B{i} {{\n    open fun compare(a: C{i}, b: C{i}): Int = a.id - b.id\n}}\nclass O{i} : B{i}(), Comparator<C{i}>"
            )
            .unwrap();
        } else {
            writeln!(
                source,
                "class O{i} : Comparator<C{i}> {{\n    override fun compare(a: C{i}, b: C{i}): Int = a.id - b.id\n}}"
            )
            .unwrap();
        }
        writeln!(
            body,
            "    val o{i}: Comparator<C{i}> = O{i}()\n    total += o{i}.compare(C{i}({i}), C{i}(1))"
        )
        .unwrap();
    }
    format!("{source}fun main() {{\n    var total = 0\n{body}    println(total)\n}}\n")
}

/// One template of `n` parts, alternating `Int`, `String` and `Bool` parts with text between
/// them (`string-templates`).
fn template_parts(n: usize) -> String {
    let parts = join(n, " ", |i| match i % 3 {
        0 => format!("n{i}=$n"),
        1 => format!("s{i}=$s"),
        _ => format!("b{i}=${{n > {i}}}"),
    });
    format!(
        "fun f(n: Int, s: &String): String = \"{parts}\"\nfun main() {{ println(f(1, \"x\").length) }}\n"
    )
}

/// One template of `n` computed parts, each a string temporary (`${s + s}`) or an `Int`
/// computed by a call (`${next(i)}`), so that every string part's borrow is live until the
/// template is built and every scalar part before a call is stabilized.
fn template_computed_parts(n: usize) -> String {
    let parts = join(n, "", |i| {
        if i % 2 == 0 {
            "${s + s}".to_string()
        } else {
            format!("${{next({i})}}")
        }
    });
    format!(
        "fun next(i: Int): Int = i + 1\nfun f(s: &String): String = \"{parts}\"\nfun main() {{ println(f(\"x\").length) }}\n"
    )
}

/// One template of `n` lines' worth of text (64 characters each) around a single part.
fn template_long_text(n: usize) -> String {
    let text = "abcdefghijklmnopqrstuvwxyz \\$ ABCDEFGHIJKLMNOPQRSTUVWXYZ 0123456";
    format!(
        "fun f(n: Int): String = \"{}${{n}}{}\"\nfun main() {{ println(f(1).length) }}\n",
        text.repeat(n / 2),
        text.repeat(n / 2)
    )
}

/// `n` statements, each printing a template of a few parts.
fn many_templates(n: usize) -> String {
    let mut body = String::from("    val s = \"x\"\n");
    for i in 0..n {
        writeln!(body, "    println(\"v{i} = ${{n + {i}}} of $s\")").unwrap();
    }
    format!("fun f(n: Int) {{\n{body}}}\nfun main() {{ f(1) }}\n")
}

/// Templates nested `n` deep, each the only part of the next.
fn nested_templates(n: usize) -> String {
    let mut template = "\"$n\"".to_string();
    for _ in 1..n {
        template = format!("\"(${{{template}}})\"");
    }
    format!("fun f(n: Int): String = {template}\nfun main() {{ println(f(1)) }}\n")
}

/// `n` calls of one generic function, at one type: one instance.
fn generic_call_sites(n: usize) -> String {
    let mut body = String::from("    var x = 0\n");
    for i in 0..n {
        writeln!(body, "    x += keep({i})").unwrap();
    }
    format!("fun <T> keep(x: T): T = x\nfun main() {{\n{body}    println(x)\n}}\n")
}

/// One generic function called at `n` struct types: `n` instances.
fn many_instances(n: usize) -> String {
    let mut source = String::from("fun <T> keep(x: T): T = x\n");
    for i in 0..n {
        writeln!(source, "struct S{i} : Copy {{ val v: Int }}").unwrap();
    }
    source.push_str("fun main() {\n    var x = 0\n");
    for i in 0..n {
        writeln!(source, "    x += keep(S{i}({i})).v").unwrap();
    }
    source.push_str("    println(x)\n}\n");
    source
}

/// A chain of `n` generic functions, each calling the next at its own type parameter, called
/// once: `n` instances reached transitively.
fn generic_call_chain(n: usize) -> String {
    let mut source = String::new();
    for i in 0..n - 1 {
        writeln!(
            source,
            "fun <T> g{i}(x: T, n: Int): Int = g{}(x, n + 1)",
            i + 1
        )
        .unwrap();
    }
    writeln!(source, "fun <T> g{}(x: T, n: Int): Int = n", n - 1).unwrap();
    source.push_str("fun main() { println(g0(\"a\", 0)) }\n");
    source
}

/// Generic calls nested `n` deep: `keep(keep(...keep(1)))`.
fn nested_generic_calls(n: usize) -> String {
    let call = (0..n).fold("1".to_string(), |inner, _| format!("keep({inner})"));
    format!("fun <T> keep(x: T): T = x\nfun main() {{ println({call}) }}\n")
}

/// `n` generic structs, each holding the one before at its own type parameter, instantiated
/// at the last: the type graph of the polymorphic recursion check, and `n` nested layouts.
fn nested_generic_types(n: usize) -> String {
    let mut source = String::from("struct S0<T>(val v: T)\n");
    for i in 1..n {
        writeln!(
            source,
            "struct S{i}<T>(val v: S{}<T>, val w: Heap<S{}<T>>?)",
            i - 1,
            i - 1
        )
        .unwrap();
    }
    writeln!(
        source,
        "fun <T> keep(x: S{}<T>): Int = 1\nfun main() {{ println(1) }}",
        n - 1
    )
    .unwrap();
    source
}

/// One `listOf` call with `n` arguments: one generic call whose element type joins `n` bounds
/// (D4 of `collections`).
fn list_literal(n: usize) -> String {
    format!(
        "fun main() {{\n    val xs = listOf({})\n    println(xs.size)\n}}\n",
        join(n, ", ", |i| i.to_string())
    )
}

/// `n` statements of list member calls and element places on one list (D6 and D7 of
/// `collections`).
fn list_operations(n: usize) -> String {
    let mut body = String::from("    val xs = mutableListOf(0)\n    var total = 0\n");
    for i in 0..n {
        match i % 4 {
            0 => writeln!(body, "    xs.add({i})").unwrap(),
            1 => writeln!(body, "    xs[0] += {i}").unwrap(),
            2 => writeln!(body, "    total += xs.size + xs[xs.size - 1]").unwrap(),
            _ => writeln!(body, "    if (xs.contains({i})) total += xs.indexOf({i})").unwrap(),
        }
    }
    format!(
        "import /prism/collections/mutable_list_of\nfun main() {{\n{body}    println(total)\n}}\n"
    )
}

/// `n` pairs of range loops, as [`list_loops`] has list loops: its baseline.
fn range_loops(n: usize) -> String {
    let mut body = String::from("    var total = 0\n");
    for i in 0..n {
        writeln!(
            body,
            "    for (x in 0..<3) total += x + {i}\n    for (y in 0..<3) total += y"
        )
        .unwrap();
    }
    format!("fun main() {{\n{body}    println(total)\n}}\n")
}

/// `n` `while` loops in one body, each reading its counter and a `var` of the body: a loop's
/// test branches to its exit first, so that Cranelift's block order keeps each body beside its
/// head (`loop_test` in `prism-mir`); with the iteration first, the single-pass register
/// allocator kept every value a body read from its head live across every later loop.
fn while_loops(n: usize) -> String {
    let mut body = String::from("    var total = 0\n");
    for i in 0..n {
        writeln!(
            body,
            "    var i{i} = 0\n    while (i{i} < 3) {{ total += i{i} + {i}; i{i} += 1 }}"
        )
        .unwrap();
    }
    format!("fun main() {{\n{body}    println(total)\n}}\n")
}

/// `n` pairs of loops over one list: one reading its elements, one writing them through the
/// indices (D6 and D13 of `kotlin-collections`; a `&mut` loop over a list before its flag day).
fn list_loops(n: usize) -> String {
    let mut body = String::from("    val xs = mutableListOf(1, 2, 3)\n    var total = 0\n");
    for i in 0..n {
        writeln!(
            body,
            "    for (x in xs) total += x + {i}\n    for (j in xs.indices) xs[j] += 1"
        )
        .unwrap();
    }
    format!(
        "import /prism/collections/mutable_list_of\nfun main() {{\n{body}    println(total)\n}}\n"
    )
}

/// Lists of `n` element types, each dropped, copied and compared (D15 of `collections`): a
/// data class each since `kotlin-collections` (D5: an element is an object), so one compiled
/// `ArrayList` serves them all where the old list had `n` sets of glue.
fn list_element_types(n: usize) -> String {
    let mut source = String::from("import /prism/collections/to_list\n");
    for i in 0..n {
        writeln!(source, "data class S{i}(val s: String)").unwrap();
    }
    source.push_str("fun main() {\n    var same = true\n");
    for i in 0..n {
        writeln!(
            source,
            "    val l{i} = listOf(S{i}(\"a\"))\n    same = same && l{i}.toList() == l{i}"
        )
        .unwrap();
    }
    source.push_str("    println(same)\n}\n");
    source
}

/// A list of lists nested `n` deep: glue `n` types deep.
fn nested_lists(n: usize) -> String {
    let value = (0..n).fold("1".to_string(), |inner, _| format!("listOf({inner})"));
    format!(
        "import /prism/collections/to_list\nfun main() {{\n    val xs = {value}\n    println(xs == xs.toList())\n}}\n"
    )
}

/// `n` functions whose parameters are structs and enums nested eight deep, each reaching every
/// definition below it twice: their slot contracts hash the fingerprints of those types, which
/// are memoized per unit (D5 and D6 of `hot-reload`), so the `lower` stage stays linear in `n`.
fn contract_fingerprints(n: usize) -> String {
    let mut source =
        String::from("enum E0 { A, B(Int) }\nstruct S0 : Copy { val x: Int, val y: Double }\n");
    for depth in 1..8 {
        let below = depth - 1;
        writeln!(
            source,
            "struct S{depth} {{ val a: S{below}, val b: S{below}, val e: E{below} }}\n\
             enum E{depth} {{ A(S{below}), B(E{below}, Int), C }}"
        )
        .unwrap();
    }
    for i in 0..n {
        writeln!(source, "fun f{i}(a: &S7, b: &E7, c: Int): Int = c + {i}").unwrap();
    }
    source
}

/// `n` statements calling `println`, `listOf` (once), `map`, `sumOf` and `size`, after the
/// imports of `/prism/collections` and `/prism/core`: the front end looks each name up among
/// the imports and each member in the member scope (D1 and D2 of `explicit-library`). Not
/// compiled here: the helpers' instances need the library's records, which
/// `library_imports_cost_per_file` leaves out too.
fn library_calls(n: usize) -> String {
    format!(
        "import /prism/collections/list_of\nimport /prism/core\n\nfun main() {{\n    val xs = listOf(1, 2, 3)\n{}}}\n",
        join(n, "", |i| format!(
            "    println(xs.map {{ x -> x + {} }}.sumOf {{ x -> x }} + xs.size)\n",
            i
        )),
    )
}

/// A small workspace file of the shape of `library_imports_cost_per_file`: calls of `println`,
/// `listOf` and two helpers, after the imports of the two modules declaring them.
fn library_file(i: usize) -> String {
    format!(
        "import /prism/collections/count\nimport /prism/collections/list_of\nimport /prism/collections/map\nimport /prism/core\n\nfun f{i}(): Int {{\n    val xs = listOf({i}, 2)\n    println(xs.size)\n    return xs.map {{ x -> x * 2 }}.count {{ x -> x > {i} }}\n}}\n"
    )
}

/// `n` functions using the operator conventions on user types declared once (D18 of
/// `operator-conventions`): `+`, `<`, `in` and `==` through operator functions, a borrowing
/// index place, an indexed compound assignment through `set` and a cursor loop.
fn operator_uses(n: usize) -> String {
    let mut source = String::from(
        "struct V : Copy { val x: Int, val y: Int }\n\
         operator fun V.plus(other: V): V = V(x + other.x, y + other.y)\n\
         operator fun V.compareTo(other: &V): Int = x - other.x\n\
         struct Id { val n: Int, val tag: String }\n\
         operator fun Id.equals(other: &Id): Bool = n == other.n\n\
         class Item(var count: Int)\n\
         struct Bag { val items: MutableList<Item> }\n\
         operator fun Bag.get(index: Int): Item = items[index]\n\
         operator fun Bag.contains(count: Int): Bool = items.size > count\n\
         operator fun Bag.iterator(): Int = 0\n\
         operator fun Bag.hasNext(cursor: &Int): Bool = cursor < items.size\n\
         operator fun Bag.next(cursor: &mut Int): Item {\n\
         \x20   val i: Int = cursor\n\
         \x20   *cursor = i + 1\n\
         \x20   return items[i]\n\
         }\n\
         struct Grid { val columns: Int, val cells: MutableList<Int> }\n\
         operator fun Grid.get(row: Int, column: Int): Int = cells[row * columns + column]\n\
         operator mut fun Grid.set(row: Int, column: Int, value: Int) {\n\
         \x20   cells[row * columns + column] = value\n\
         }\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun f{i}(a: V, b: &mut Bag, g: &mut Grid, p: &Id, q: &Id): Int {{\n\
             \x20   val c = a + V({i}, 1)\n\
             \x20   var total = if (c < a) 1 else 0\n\
             \x20   if ({i} in b && p == q) total += b[0].count\n\
             \x20   g[0, 1] += {i}\n\
             \x20   for (item in b) total += item.count\n\
             \x20   return total\n\
             }}"
        )
        .unwrap();
    }
    source.push_str(
        "fun main() {\n\
         \x20   var b = Bag(mutableListOf(Item(1)))\n\
         \x20   var g = Grid(2, mutableListOf(0, 0))\n\
         \x20   println(f0(V(1, 2), &mut b, &mut g, &Id(1, \"a\"), &Id(1, \"b\")))\n\
         }\n",
    );
    source
}

/// `n` structs, each with a drop and a clone hook (D17 of `drop-and-clone-hooks`), each
/// dropped, cloned, held in a list and in a field of another struct, and matched by a borrowing
/// pattern: the hook declaration checks, the take-apart check and glue calling hooks.
fn drop_hooks(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..n {
        writeln!(
            source,
            "struct H{i} : Clone {{ val id: Int, val name: String }}\n\
             operator mut fun H{i}.drop() {{ println(id) }}\n\
             operator fun H{i}.clone(): H{i} = H{i}(id + 1, name.clone())\n\
             struct W{i} {{ val h: H{i}, val n: Int }}\n\
             fun f{i}(): Int {{\n\
             \x20   val a = H{i}({i}, \"x\")\n\
             \x20   val b = a.clone()\n\
             \x20   val xs = listOf(Rc(b.clone()))\n\
             \x20   val w = W{i}(a, 1)\n\
             \x20   val r = when (&w.h) {{ H{i}(id = val k, name = _) -> k }}\n\
             \x20   return r + xs.size\n\
             }}"
        )
        .unwrap();
    }
    source.push_str("fun main() { println(f0()) }\n");
    source
}

/// `n` functions, each calling a generic and a non-generic vararg function with eight
/// elements, a spread and a named argument after the vararg (D16 of `vararg`): the vararg's
/// binding plan, the expanded signatures of the existing inference and the list constructions.
fn vararg_calls(n: usize) -> String {
    let mut source = String::from(
        "import /prism/collections/to_list\nimport /prism/core\n\
         fun sum(vararg xs: Int, scale: Int = 1): Int = xs.size * scale\n\
         fun <T> bag(vararg xs: T, last: T): List<T> {\n\
         \x20   val list = xs.toMutableList()\n\
         \x20   list.add(last)\n\
         \x20   return list\n\
         }\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun f{i}(ys: List<Int>): Int {{\n\
             \x20   val words = bag(\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\", \"h\", last = \"z\")\n\
             \x20   return sum(1, 2, 3, 4, 5, 6, 7, {i}, scale = 2) + words.size + sum(*ys)\n\
             }}"
        )
        .unwrap();
    }
    source.push_str("fun main() { println(f0(listOf(1, 2))) }\n");
    source
}

/// Reads and writes of extension properties (D6 and D14 of `core-library-in-prism`, D6 of
/// `writable-extension-properties`): each of `n` functions reads a non-generic and a generic
/// extension property of user types, declared once in the file, and the member `indices` of
/// `/prism/core`, written in Prism, and assigns and compound-assigns a writable property and a
/// generic one of reference type lending a guarded field. A read costs a failed field test and
/// a member or extension-table lookup, and calls the getter; a write one more lookup, and calls
/// the setter.
fn extension_properties(n: usize) -> String {
    let mut source = String::from(
        "struct Box : Copy { val w: Int, val h: Int }\n\
         val Box.area: Int get() = w * h\n\
         struct Pair<T> { val a: T, val b: T }\n\
         val <T> Pair<T>.first: &T get() = &a\n\
         struct Counter { var n: Int }\n\
         var Counter.count: Int get() = n set(value) { n = value }\n\
         struct Cell<T> { var stored: T }\n\
         var <T> Cell<T>.value: &T get() = &stored set(value) { stored = value }\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun f{i}(b: Box, p: &Pair<Int>, xs: &List<Int>, c: &Counter, s: &Cell<String>): Int {{ c.count = {i}; c.count += 1; s.value += \"x\"; return b.area + p.first + xs.indices.end + c.count }}"
        )
        .unwrap();
    }
    source
}

/// `n` structs with field defaults, one reading an earlier field, one generic, each
/// constructed by its own function leaving the defaulted fields out (D6 of
/// `struct-field-defaults`): every default is checked once and lowered to one generator, and
/// every omitted field costs one generator call.
fn struct_field_defaults(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..n {
        writeln!(
            source,
            "struct S{i}<T> {{ val first: T, val items: List<T> = listOf(), val count: Int = {i}, val next: Int = count + 1 }}\n\
             fun f{i}(): Int {{\n    val s = S{i}(\"a\", count = 2)\n    return s.next + s.items.size\n}}"
        )
        .unwrap();
    }
    source.push_str("fun main() { println(f0()) }\n");
    source
}

/// `n` functions borrowing and writing guarded fields through references (D11 of
/// `mutable-fields-through-references`), each with a borrow bound to a `val` and read, a mutating
/// call and a write of guarded fields, a loop over one, and a nested block holding a returned
/// borrow, all taking and ending accesses, every access record tied to its borrow.
fn guarded_field_accesses(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core\n\
         import /prism/collections/mutable_list_of\n\
         struct Bag { var items: MutableList<Int>, var name: String, var count: Int }\n\
         fun first(b: &Bag): Int = b.items[0]\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun f{i}(a: &Bag, b: &Bag) {{\n    val items = &a.items\n    println(items.size)\n    \
             b.items.add({i})\n    b.name = \"x\"\n    for (x in a.items) {{ b.count += x }}\n    \
             if (b.count > {i}) {{\n        val s = first(a)\n        println(s)\n    }}\n}}"
        )
        .unwrap();
    }
    source.push_str(
        "fun main() { f0(Bag(mutableListOf(1), \"a\", 0), Bag(mutableListOf(1), \"b\", 0)) }\n",
    );
    source
}

/// `n` functions whose owning closures capture paths through shares (D4 of
/// `shared-references`): a share of a reference's `Rc`, of a `val` field holding one, of one
/// before a guarded field read through it when the closure runs and of a whole binding, beside a
/// copied path, each found by one test per captured path.
fn shared_captures(n: usize) -> String {
    let mut source = String::from(
        "import /prism/core\n\
         struct Todo { val title: String, var done: Bool }\n\
         struct Board { val current: Rc<Todo>, var next: Rc<Todo>, val id: Int }\n\
         struct Button { val onClick: () -> Unit }\n",
    );
    for i in 0..n {
        writeln!(
            source,
            "fun f{i}(c: &Rc<Todo>, b: &Board, s: &Rc<Board>, t: Rc<Todo>): Button {{\n    \
             val k = Button({{ c.done = !c.done; println(t.title) }})\n    \
             k.onClick()\n    \
             return Button({{ println(b.current.title + s.next.title); println(b.id + {i}) }})\n}}"
        )
        .unwrap();
    }
    source.push_str(
        "fun main() {\n    val t = Rc(Todo(\"a\", false))\n    \
         val b = Board(t.clone(), t.clone(), 1)\n    val s = Rc(Board(t.clone(), t.clone(), 2))\n    \
         f0(t, b, s, t.clone()).onClick()\n}\n",
    );
    source
}

/// `n` structs with a `private`, a `package` and an unmarked field, each constructed, read,
/// written and matched by a named pattern in its own file (D10 of `field-visibility`): every
/// field use pays the visibility lookup.
fn field_visibility(n: usize) -> String {
    let mut source = String::from("package bench\nimport /prism/core\n");
    for i in 0..n {
        writeln!(
            source,
            "struct S{i} {{ private var a: Int, package val b: Int, val c: Int }}\n\
             fun f{i}(): Int {{\n    var s = S{i}({i}, 1, 2)\n    s.a = s.b + s.c\n    \
             return when (s) {{ S{i}(a = val x) -> x }}\n}}"
        )
        .unwrap();
    }
    writeln!(source, "fun main() {{ println(f{}()) }}", n - 1).unwrap();
    source
}

/// `n` groups of declarations in Kotlin's spellings (`kotlin-spellings`): a constant; a
/// composable with annotations with arguments, an annotated parameter, `Boolean` and a
/// `@Composable` function type; and a function that increments a local, a field and an element,
/// as statements and for their values. The lexer keeps each annotation's arguments, the checker
/// resolves each annotation's name from the file's list, walks each constant's initializer and
/// lowers each increment to a compound assignment: all linear in the file.
fn kotlin_spellings(n: usize) -> String {
    let mut source =
        String::from("@file:Suppress(\"unused\")\nimport /prism/collections/mutable_list_of\nstruct Counter { var count: Int }\n");
    for i in 0..n {
        writeln!(
            source,
            "private const val K{i} = {i} * 2 + 1\n\
             @OptIn(Experimental{i}::class)\n\
             @Suppress(\"UNUSED_PARAMETER\", \"unused\")\n\
             @Composable fun C{i}(on: Boolean, @Suppress(\"x\") content: @Composable () -> Unit) {{ if (on) {{ content() }} }}\n\
             fun f{i}(xs: MutableList<Int>, c: &Counter): Int {{\n    var n = K{i}\n    n++\n    --n\n    \
             c.count++\n    xs[0]--\n    val a = n++\n    return a + ++n + xs[n - n]++\n}}"
        )
        .unwrap();
    }
    writeln!(
        source,
        "fun main() {{ val xs = mutableListOf(1); val c = Counter(0); println(f{}(xs, c)) }}",
        n - 1
    )
    .unwrap();
    source
}

/// One generic struct with a drop and a clone hook, instantiated through a generic function at
/// `n` struct types (D11 and D17 of `drop-and-clone-hooks`): `n` instances of the function and
/// `2n` hook instances, requested from the file's summary.
fn generic_hook_instances(n: usize) -> String {
    let mut source = String::from(
        "struct Owned<T> : Clone { val v: T }\n\
         operator mut fun <T> Owned<T>.drop() {}\n\
         operator fun <T : Clone> Owned<T>.clone(): Owned<T> = Owned(v.clone())\n\
         fun <T> hold(x: T) {}\n",
    );
    for i in 0..n {
        writeln!(source, "struct S{i} : Clone {{ val v: Int }}").unwrap();
    }
    source.push_str("fun main() {\n");
    for i in 0..n {
        writeln!(source, "    hold(Owned(S{i}({i})))").unwrap();
    }
    source.push_str("}\n");
    source
}

/// `n` struct types, each holding a `String` and a share of the one before, each constructed in
/// an `Rc`, cloned and dropped (D4 and D8 of `object-headers`): `n` type descriptors, `n` drop
/// functions and `n` trace functions, and no glue per share type. The chain starts again from
/// `Base` every [`CHAIN`] types: the backend's support check gives up on a type that reaches
/// more than 127 others through shares or boxes (a `ROADMAP.md` follow-up).
fn object_descriptors(n: usize) -> String {
    const CHAIN: usize = 32;
    let mut source = String::from("import /prism/core\nstruct Base { val id: Int }\n");
    for i in 0..n {
        let previous = match i % CHAIN {
            0 => "Base".to_string(),
            _ => format!("S{}", i - 1),
        };
        writeln!(
            source,
            "struct S{i} {{ val name: String, val previous: Rc<{previous}> }}\n\
             fun f{i}(p: &Rc<{previous}>): Int {{\n\
             \x20   val a = Rc(S{i}(\"x\", p.clone()))\n\
             \x20   val b = a.clone()\n\
             \x20   return b.name.length\n\
             }}"
        )
        .unwrap();
    }
    source.push_str("fun main() { println(f0(Rc(Base(1)))) }\n");
    source
}

/// `n` functions, each converting a `Boolean`, a `Char` and a `Double` to `Any`, testing an
/// `Any` parameter for each of them and casting it to each, comparing two words and cloning
/// one (D6 to D8, D10 and D11 of `uniform-words`): about a dozen coercions, tests and casts per
/// function, each a constant in every stage.
fn word_coercions(n: usize) -> String {
    let mut source = String::from("import /prism/core\n");
    for i in 0..n {
        writeln!(
            source,
            "fun f{i}(x: &Any, y: Any?, flag: Boolean, letter: Char, number: Double): Int {{\n\
             \x20   val a: Any = flag\n\
             \x20   val b: Any = letter\n\
             \x20   val c: Any? = number\n\
             \x20   var total = 0\n\
             \x20   if (x is Boolean) total += 1\n\
             \x20   if (x is Char) total += 2\n\
             \x20   if (x !is Double) total += 4\n\
             \x20   if ((x as? Boolean) ?: false) total += 8\n\
             \x20   if (((x as? Char) ?: 'z') == letter) total += 16\n\
             \x20   if (x is Double) total += (x as Double).toInt()\n\
             \x20   if (a == b) total += 32\n\
             \x20   if (c == y) total += 64\n\
             \x20   val d = x.clone()\n\
             \x20   if (d == a) total += 128\n\
             \x20   return total\n\
             }}"
        )
        .unwrap();
    }
    source.push_str("fun main() { println(f0(1.5, null, true, 'a', 2.5)) }\n");
    source
}

/// One struct with `n` fields that are in turn a share, a nullable share and a list of shares,
/// constructed once in an `Rc` (D8 of `object-headers`): one trace function, linear in the
/// fields, with a null test per nullable and a loop per list.
fn traced_fields(n: usize) -> String {
    let mut source = String::from("import /prism/core\nstruct T { val id: Int }\n");
    let field = |i: usize| match i % 3 {
        0 => format!("val f{i}: Rc<T>"),
        1 => format!("val f{i}: Rc<T>?"),
        _ => format!("val f{i}: List<Rc<T>>"),
    };
    let value = |i: usize| match i % 3 {
        0 => "t.clone()".to_string(),
        1 => "null".to_string(),
        _ => "listOf(t.clone())".to_string(),
    };
    writeln!(source, "struct Wide {{ {} }}", join(n, ", ", field)).unwrap();
    writeln!(
        source,
        "fun make(t: &Rc<T>): Rc<Wide> = Rc(Wide({}))",
        join(n, ", ", value)
    )
    .unwrap();
    source.push_str("fun main() { val t = Rc(T(1)); val w = make(t); println(t.id) }\n");
    source
}

/// `smart-casts` D13, "Many paths": one function with `n` nullable parameters and a struct
/// with `n` nullable `val` fields. A guard clause per parameter and one per field, a
/// conjunction of two tests per index read in its branch, then a read of every path: `2n`
/// facts are live at the end, each written once. A guard leaves through a call that never
/// returns: an early `return` exits the scopes of every binding, so `2n` of them over `4n`
/// parameters make the body's MIR quadratic whatever the checker does.
fn smart_cast_paths(n: usize) -> String {
    let mut body = String::from("    var total = 0\n");
    for i in 0..n {
        writeln!(body, "    if (p{i} == null) stop()").unwrap();
        writeln!(body, "    if (w.f{i} == null) stop()").unwrap();
    }
    for i in 0..n {
        let next = (i + 1) % n;
        writeln!(
            body,
            "    if (q{i} != null && w.g{next} != null) total += q{i} + w.g{next}.length"
        )
        .unwrap();
    }
    for i in 0..n {
        writeln!(body, "    total += p{i} + w.f{i}.length").unwrap();
    }
    format!(
        "fun stop(): Nothing = stop()\nstruct Wide {{\n{}{}}}\nfun f(w: &Wide,\n{}{}): Int {{\n{body}    return total\n}}\nfun main() {{}}\n",
        join(n, "", |i| format!("    val f{i}: String?,\n")),
        join(n, "", |i| format!("    val g{i}: String?,\n")),
        join(n, "", |i| format!("    p{i}: Int?,\n")),
        join(n, "", |i| format!("    q{i}: Int?,\n")),
    )
}

/// How many functions a program of `smart-cast-nesting` holds, so that its `type` stage takes
/// long enough to be measured.
const SMART_CAST_NESTS: usize = 64;

/// `smart-casts` D13, "Deep nesting": [`SMART_CAST_NESTS`] functions, each with `d` nested
/// `if (p != null) { … } else { return }`. Every level holds an `if`/`else` whose branches both
/// continue and a `when` chain, which read the paths of the levels around them and of the
/// outermost; every path is read at the bottom of the nest and again after it. Every fact
/// outlives every `if` it is learned in, which a journal undone at each branch end would
/// rewrite at each level. The parameters are optional references, which the early returns do
/// not drop.
fn smart_cast_nesting(d: usize) -> String {
    let mut functions = String::new();
    for function in 0..SMART_CAST_NESTS {
        let mut body = String::from("    var total = 0\n");
        for i in 0..d {
            let before = i.saturating_sub(1);
            writeln!(body, "    if (p{i} != null) {{").unwrap();
            writeln!(
                body,
                "    if (c) total += p{i}.length else total += p0.length + p{before}.length"
            )
            .unwrap();
            writeln!(
                body,
                "    when {{ p{i}.length > 3 -> total += 1; c -> total += p{before}.length; else -> total += p0.length }}"
            )
            .unwrap();
        }
        for i in 0..d {
            writeln!(body, "    total += p{i}.length").unwrap();
        }
        for _ in 0..d {
            body.push_str("    } else { return 0 }\n");
        }
        for i in 0..d {
            writeln!(body, "    total += p{i}.length").unwrap();
        }
        writeln!(
            functions,
            "fun f{function}(c: Boolean, {}): Int {{\n{body}    return total\n}}",
            join(d, ", ", |i| format!("p{i}: (&String)?")),
        )
        .unwrap();
    }
    format!("{functions}fun main() {{}}\n")
}

/// The depth of the nest each local of `smart-cast-assignments` is reassigned under.
const ASSIGNMENT_DEPTH: usize = 8;

/// `smart-casts` D13, "Assigned locals": `n` `var` locals, each tested, reassigned in one
/// branch under [`ASSIGNMENT_DEPTH`] nested `if`s and read after them, then walked by a loop
/// whose condition tests it and whose body reassigns it, beside a lambda. The fact of each
/// local lives through [`ASSIGNMENT_DEPTH`] joins, each of which examines it (the term the
/// design admits for assigned locals), and its epochs through the loop. A guard leaves through
/// a call that never returns, as in [`smart_cast_paths`].
fn smart_cast_assignments(n: usize) -> String {
    let mut body = String::from("    var total = 0\n");
    for i in 0..n {
        writeln!(body, "    var s{i} = next({i})").unwrap();
        writeln!(body, "    if (s{i} == null) stop()").unwrap();
        body.push_str("    ");
        for _ in 0..ASSIGNMENT_DEPTH {
            body.push_str("if (c) { ");
        }
        write!(body, "s{i} = {i}").unwrap();
        body.push_str(&" }".repeat(ASSIGNMENT_DEPTH));
        body.push('\n');
        writeln!(body, "    total += s{i}").unwrap();
        writeln!(
            body,
            "    while (s{i} != null) {{ total += s{i}; s{i} = next(total) }}"
        )
        .unwrap();
        body.push_str("    run { total += 1 }\n");
    }
    format!(
        "fun stop(): Nothing = stop()\n\
         fun next(i: Int): Int? = if (i % 2 == 0) i else null\n\
         fun run(f: () -> Unit) {{ f() }}\n\
         fun f(c: Boolean): Int {{\n{body}    return total\n}}\nfun main() {{ println(f(true)) }}\n"
    )
}

/// `n` declarations whose literals take their types from what is expected (D15 of
/// `numeric-tower`), and calls passing literals to `Long` and `Short` parameters.
fn number_literals(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        match i % 6 {
            0 => writeln!(body, "    val a{i}: Long = {i}").unwrap(),
            1 => writeln!(body, "    val b{i}: Byte = -128").unwrap(),
            2 => writeln!(body, "    val c{i} = 0xFFFF_FFFF").unwrap(),
            3 => writeln!(body, "    val d{i} = 1.5f").unwrap(),
            4 => writeln!(body, "    wide({i})").unwrap(),
            _ => writeln!(body, "    narrow(-{})", i % 30000).unwrap(),
        }
    }
    format!("fun wide(l: Long) {{}}\nfun narrow(s: Short) {{}}\nfun main() {{\n{body}}}\n")
}

/// One function of `n` statements mixing the six number types under every operator,
/// comparison and conversion (D15 of `numeric-tower`).
fn mixed_arithmetic(n: usize) -> String {
    let mut body = String::from("    var x = 0.0\n");
    for i in 0..n {
        match i % 4 {
            0 => writeln!(body, "    x = x + i * 2L - s / 1.5f").unwrap(),
            1 => writeln!(body, "    if (b < l && f >= i) x += {i}").unwrap(),
            2 => writeln!(body, "    x -= (l % 7 + b * s).toDouble()").unwrap(),
            _ => writeln!(body, "    x *= f.toDouble() + i.toLong()").unwrap(),
        }
    }
    format!(
        "import /prism/core\nfun main() {{\n    val i = 3\n    val l = 4L\n    val s: Short = 5\n    val b: Byte = 6\n    val f = 1.5f\n{body}    println(x)\n}}\n"
    )
}

/// Declarations whose initializers are literal-only chains of 200 literals under an expected
/// `Long`, `n` literals in all (D3 and D15 of `numeric-tower`): what holds the expected type's
/// walk to linear time.
fn literal_chains(n: usize) -> String {
    let mut body = String::new();
    for chain in 0..n.div_ceil(200) {
        let terms: Vec<String> = (0..200).map(|i| (chain * 200 + i).to_string()).collect();
        writeln!(body, "    val c{chain}: Long = {}", terms.join(" + ")).unwrap();
    }
    format!("fun main() {{\n{body}}}\n")
}

/// The classes of the count pass's shapes (`count-optimizer`, D12).
const COUNTED_CLASSES: &str = "import /prism/core
class Child(val id: Int)
class Holder(var child: Child, val fixed: Child, var name: String)
fun use(c: Child): Int = c.id
";

/// The `main` of a count pass shape around `body`.
fn counted_main(body: &str) -> String {
    format!(
        "{COUNTED_CLASSES}fun main() {{\n    val h = Holder(Child(1), Child(2), \"a\")\n    val flag = h.fixed.id > 1\n    var total = 0\n{body}    println(total + h.child.id)\n}}\n"
    )
}

/// `counted-calls`: `n` repetitions, in one straight body, of a call lending a `val` path, a
/// `var` property read into a `val` local, and a call lending that local: the shape on which
/// the proposal's probe of the count pass was quadratic (D1 of `count-optimizer`).
fn counted_calls(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        writeln!(body, "    total += use(h.fixed)").unwrap();
        writeln!(body, "    val c{i} = h.child").unwrap();
        writeln!(body, "    total += use(c{i})").unwrap();
    }
    counted_main(&body)
}

/// `fused-reads`: `n` reads of `var` properties of class and of string type, each used at once,
/// in one run of blocks: the windows of the fusion rule (D6 of `count-optimizer`).
fn fused_reads(n: usize) -> String {
    let mut body = String::new();
    for _ in 0..n / 2 {
        writeln!(body, "    total += h.child.id").unwrap();
        writeln!(body, "    total += h.name.length").unwrap();
    }
    counted_main(&body)
}

/// `last-use-moves`: `n` locals each stored into a new object at its last use, half of them
/// inside a branch (D6 of `count-optimizer`, R3).
fn last_use_moves(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        writeln!(body, "    val c{i} = Child({i})").unwrap();
        if i % 2 == 0 {
            writeln!(body, "    h.child = c{i}").unwrap();
        } else {
            writeln!(body, "    if (flag) {{ h.child = c{i} }}").unwrap();
        }
    }
    counted_main(&body)
}

fn shapes() -> Vec<Shape> {
    let shape = |name, compiled, sizes, generate| Shape {
        name,
        compiled,
        sizes,
        generate,
    };
    vec![
        shape("arguments-plain", true, SIZES, arguments_plain),
        shape("arguments-clone", true, SIZES, arguments_clone),
        shape("arguments-borrow", true, SIZES, arguments_borrow),
        shape("many-values", true, SIZES, many_values),
        shape("many-statements", true, SIZES, many_statements),
        shape("sequential-ifs", true, SIZES, sequential_ifs),
        shape("when-branches", true, SIZES, when_branches),
        shape("nested-blocks", true, DEPTHS, nested_blocks),
        // Not compiled: `4n` parameters live across `2n` guards make Cranelift's register
        // allocation quadratic, which is no cost of the checker's.
        shape("smart-cast-paths", false, SIZES, smart_cast_paths),
        shape("smart-cast-nesting", true, DEPTHS, smart_cast_nesting),
        shape(
            "smart-cast-assignments",
            true,
            SIZES,
            smart_cast_assignments,
        ),
        shape("nested-closures", true, DEPTHS, nested_closures),
        shape("many-closures", true, SIZES, many_closures),
        shape(
            "implicit-parameter-closures",
            true,
            SIZES,
            implicit_parameter_closures,
        ),
        shape(
            "nested-implicit-parameter-closures",
            true,
            DEPTHS,
            nested_implicit_parameter_closures,
        ),
        shape(
            "nested-trailing-lambdas",
            true,
            CALL_DEPTHS,
            nested_trailing_lambdas,
        ),
        shape(
            "nested-lambdas-with-parameters",
            true,
            CALL_DEPTHS,
            nested_lambdas_with_parameters,
        ),
        shape(
            "nested-generic-lambdas",
            true,
            CALL_DEPTHS,
            nested_generic_lambdas,
        ),
        shape(
            "nested-generic-implicit-lambdas",
            true,
            CALL_DEPTHS,
            nested_generic_implicit_lambdas,
        ),
        shape("nested-compose-ui", true, CALL_DEPTHS, nested_compose_ui),
        shape("composable-calls", true, SIZES, composable_calls),
        shape("composable-branches", true, SIZES, composable_branches),
        shape(
            "nested-composable-branches",
            true,
            DEPTHS,
            nested_composable_branches,
        ),
        shape("many-composables", true, SIZES, many_composables),
        shape("composable-lambdas", true, SIZES, composable_lambdas),
        shape("library-state-uses", true, SIZES, library_state_uses),
        shape("durable-arguments", true, SIZES, durable_arguments),
        shape("kept-callbacks", true, SIZES, kept_callbacks),
        shape("lambda-captures", true, SIZES, lambda_captures),
        shape("many-captures", true, SIZES, many_captures),
        shape("field-path-captures", true, SIZES, field_path_captures),
        shape("nested-path-captures", true, DEPTHS, nested_path_captures),
        shape("many-adapters", true, SIZES, many_adapters),
        shape("generic-closures", true, SIZES, generic_closures),
        shape("escaping-handlers", true, SIZES, escaping_handlers),
        shape("returned-closures", true, SIZES, returned_closures),
        shape(
            "closures-kept-past-blocks",
            true,
            SIZES,
            closures_kept_past_blocks,
        ),
        shape("handlers-kept-to-end", true, SIZES, handlers_kept_to_end),
        shape("live-handlers", true, SIZES, live_handlers),
        shape("many-functions", true, SIZES, many_functions),
        shape("public-functions", true, SIZES, public_functions),
        shape("struct-fields", true, SIZES, struct_fields),
        shape("enum-variants", true, SIZES, enum_variants),
        shape("when-patterns", true, SIZES, when_patterns),
        shape("string-concatenation", true, SIZES, string_concatenation),
        shape("live-borrows", true, SIZES, live_borrows),
        shape("string-literals", true, SIZES, string_literals),
        shape("string-shares", true, SIZES, string_shares),
        shape("string-fields", true, SIZES, string_fields),
        shape("string-members", true, SIZES, string_members),
        shape("moves-and-drops", true, SIZES, moves_and_drops),
        shape("error-edges", true, SIZES, error_edges),
        shape("raise-sites", true, SIZES, raise_sites),
        shape("template-parts", true, SIZES, template_parts),
        shape(
            "template-computed-parts",
            true,
            SIZES,
            template_computed_parts,
        ),
        shape("template-long-text", true, SIZES, template_long_text),
        shape("many-templates", true, SIZES, many_templates),
        shape("nested-templates", true, DEPTHS, nested_templates),
        shape("generic-call-sites", true, SIZES, generic_call_sites),
        shape("many-instances", true, SIZES, many_instances),
        shape("generic-call-chain", true, SIZES, generic_call_chain),
        shape("nested-generic-calls", true, DEPTHS, nested_generic_calls),
        shape("nested-generic-types", true, SIZES, nested_generic_types),
        shape("list-literal", true, SIZES, list_literal),
        shape("list-operations", true, SIZES, list_operations),
        shape("range-loops", true, SIZES, range_loops),
        shape("list-loops", true, SIZES, list_loops),
        shape("while-loops", true, SIZES, while_loops),
        shape("list-element-types", true, SIZES, list_element_types),
        shape("nested-lists", true, DEPTHS, nested_lists),
        shape("contract-fingerprints", true, SIZES, contract_fingerprints),
        shape("library-calls", false, SIZES, library_calls),
        shape("receiver-lambdas", true, SIZES, receiver_lambdas),
        shape(
            "nested-receiver-lambdas",
            true,
            CALL_DEPTHS,
            nested_receiver_lambdas,
        ),
        shape("context-overloads", true, SIZES, context_overloads),
        shape("operator-uses", true, SIZES, operator_uses),
        shape("drop-hooks", true, SIZES, drop_hooks),
        shape(
            "generic-hook-instances",
            true,
            SIZES,
            generic_hook_instances,
        ),
        shape("ui-calls", true, SIZES, ui_calls),
        shape("layout-policies", true, SIZES, layout_policies),
        shape("vararg-calls", true, SIZES, vararg_calls),
        shape("extension-properties", true, SIZES, extension_properties),
        shape("field-visibility", true, SIZES, field_visibility),
        shape("struct-field-defaults", true, SIZES, struct_field_defaults),
        shape(
            "guarded-field-accesses",
            true,
            SIZES,
            guarded_field_accesses,
        ),
        shape("shared-captures", true, SIZES, shared_captures),
        shape("class-objects", true, SIZES, class_objects),
        shape("class-members", true, SIZES, class_members),
        shape("data-classes", true, SIZES, data_classes),
        shape("data-class-properties", true, SIZES, data_class_properties),
        shape("data-class-twins", true, SIZES, data_class_twins),
        shape("enum-entries", true, SIZES, enum_entries),
        shape("enum-classes", true, SIZES, enum_classes),
        shape("objects", true, SIZES, objects),
        shape("sealed-whens", true, SIZES, sealed_whens),
        shape("sealed-subtypes", true, SIZES, sealed_subtypes),
        shape("overloaded-members", true, SIZES, overloaded_members),
        shape("deep-hierarchies", true, SIZES, deep_hierarchies),
        shape("wide-interfaces", true, SIZES, wide_interfaces),
        shape("many-overrides", true, SIZES, many_overrides),
        shape("interface-calls", true, SIZES, interface_calls),
        shape("index-calls", true, SIZES, index_calls),
        shape("iterable-loops", true, SIZES, iterable_loops),
        shape("collection-literals", true, SIZES, collection_literals),
        shape("collection-classes", true, SIZES, collection_classes),
        shape("collection-operators", true, SIZES, collection_operators),
        shape("object-expressions", true, SIZES, object_expressions),
        shape("try-blocks", true, SIZES, try_blocks),
        shape("hierarchy-depth", true, HIERARCHY_DEPTHS, hierarchy_depth),
        shape("nested-receivers", true, CALL_DEPTHS, nested_receivers),
        shape("object-descriptors", true, SIZES, object_descriptors),
        shape("traced-fields", true, SIZES, traced_fields),
        shape("word-coercions", true, SIZES, word_coercions),
        shape("word-locals", true, SIZES, word_locals),
        shape("generic-classes", true, SIZES, generic_classes),
        shape("generic-uses", true, SIZES, generic_uses),
        shape("generic-hierarchies", true, SIZES, generic_hierarchies),
        shape("variance-checks", true, SIZES, variance_checks),
        shape("generic-overrides", true, SIZES, generic_overrides),
        shape("kotlin-spellings", true, SIZES, kotlin_spellings),
        shape("overload-sets", true, SIZES, overload_sets),
        shape("overload-lambdas", true, SIZES, overload_lambdas),
        shape("overload-widths", true, WIDTHS, overload_widths),
        shape("number-literals", true, SIZES, number_literals),
        shape("mixed-arithmetic", true, SIZES, mixed_arithmetic),
        shape("literal-chains", true, SIZES, literal_chains),
        shape("counted-calls", true, SIZES, counted_calls),
        shape("fused-reads", true, SIZES, fused_reads),
        shape("last-use-moves", true, SIZES, last_use_moves),
    ]
}

/// `count`, the count pass (`count-optimizer`), runs between `inst` and `lower`; it is listed
/// last so that the other stages keep their indices.
const STAGES: [&str; 11] = [
    "lex", "parse", "abi", "type", "mir", "borrow", "compose", "inst", "lower", "clif", "count",
];

/// The host ISA with the backend's settings, then `extra`, overridden by
/// `PRISM_TIMING_CRANELIFT`.
fn isa(extra: &[(&str, &str)]) -> cranelift_codegen::isa::OwnedTargetIsa {
    let mut flags = settings::builder();
    for (name, value) in prism_codegen::isa::settings()
        .into_iter()
        .chain(extra.iter().copied())
    {
        flags.set(name, value).unwrap();
    }
    if let Ok(overrides) = std::env::var("PRISM_TIMING_CRANELIFT") {
        for setting in overrides.split(',').filter(|setting| !setting.is_empty()) {
            let (name, value) = setting
                .split_once('=')
                .unwrap_or_else(|| panic!("not a name=value setting: {}", setting));
            flags.set(name, value).unwrap();
        }
    }
    cranelift_native::builder()
        .unwrap()
        .finish(settings::Flags::new(flags))
        .unwrap()
}

/// The ABIs of the toolkit files, extracted once per process.
fn toolkit_abis() -> &'static [prism_abi::FileAbi] {
    static ABIS: std::sync::OnceLock<Vec<prism_abi::FileAbi>> = std::sync::OnceLock::new();
    ABIS.get_or_init(|| {
        prism_cli::library_abis(&toolkit()).unwrap_or_else(|error| panic!("{}", error.render()))
    })
}

/// The ABIs of the string library's files, `/prism/text/` (D20 of `strings-as-objects`),
/// extracted once per process.
fn collection_abis() -> &'static [prism_abi::FileAbi] {
    static ABIS: std::sync::OnceLock<Vec<prism_abi::FileAbi>> = std::sync::OnceLock::new();
    ABIS.get_or_init(|| {
        let files: Vec<&'static str> = prism_library::MODULES
            .iter()
            .map(|(path, _)| *path)
            .filter(|path| {
                path.starts_with("prism/collections/")
                    || *path == "prism/core/pair"
                    || *path == "prism/core/comparable"
            })
            .collect();
        prism_cli::library_abis(&files).unwrap_or_else(|error| panic!("{}", error.render()))
    })
}

fn text_abis() -> &'static [prism_abi::FileAbi] {
    static ABIS: std::sync::OnceLock<Vec<prism_abi::FileAbi>> = std::sync::OnceLock::new();
    ABIS.get_or_init(|| {
        let files: Vec<&'static str> = prism_library::MODULES
            .iter()
            .map(|(path, _)| *path)
            .filter(|path| path.starts_with("prism/text/"))
            .collect();
        prism_cli::library_abis(&files).unwrap_or_else(|error| panic!("{}", error.render()))
    })
}

fn exceptions_abis() -> &'static [prism_abi::FileAbi] {
    static ABIS: std::sync::OnceLock<Vec<prism_abi::FileAbi>> = std::sync::OnceLock::new();
    ABIS.get_or_init(|| {
        prism_cli::library_abis(&["prism/core/exceptions"])
            .unwrap_or_else(|error| panic!("{}", error.render()))
    })
}

/// The current thread's counters ([`prism_ui::thread_clock`]), found once per process.
fn clock() -> &'static ThreadClock {
    static CLOCK: OnceLock<ThreadClock> = OnceLock::new();
    CLOCK.get_or_init(ThreadClock::new)
}

/// Whether this platform counts the instructions a thread runs (macOS outside a virtual
/// machine). Where it does not, every growth is judged on time alone.
fn counts_instructions() -> bool {
    clock().capabilities().instructions
}

/// The current thread's usage so far, where the platform gives one.
fn usage() -> Option<ThreadUsage> {
    clock().now()
}

/// What running something cost: its wall time, and the instructions its thread ran, user and
/// kernel mode, where the platform counts them.
#[derive(Debug, Clone, Copy)]
struct Cost {
    time: Duration,
    instructions: Option<u64>,
}

impl Cost {
    /// The least of each measure over two runs: the fastest time and the fewest instructions,
    /// which need not be one run's.
    fn least(self, other: Cost) -> Cost {
        Cost {
            time: self.time.min(other.time),
            instructions: match (self.instructions, other.instructions) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        }
    }
}

/// Runs `f` on this thread, returning its result and what it cost. No stage of the compiler
/// starts a thread of its own, so the thread's counters hold all of its work.
fn timed<T>(f: impl FnOnce() -> T) -> (T, Cost) {
    let instructions = || {
        counts_instructions()
            .then(usage)
            .flatten()
            .map(|usage| usage.instructions)
    };
    let before = instructions();
    let start = Instant::now();
    let result = f();
    let time = start.elapsed();
    let after = instructions();
    let instructions = before
        .zip(after)
        .map(|(before, after)| after.saturating_sub(before));
    (result, Cost { time, instructions })
}

/// The fewest instructions a stage must run at the larger of two sizes for its growth in
/// instructions to be judged, as it must take 5 ms for its growth in time to be: what the
/// stages run in 5 ms on a performance core of the M4 Pro that measures them (from 14 million
/// a millisecond in MIR lowering to 21 million in the lexer and Cranelift).
const JUDGED_INSTRUCTIONS: u64 = 75_000_000;

/// How a stage grew from a smaller program to a larger one, per step of the size, by each
/// measure.
#[derive(Debug, Clone, Copy)]
struct Growth {
    time: f64,
    instructions: Option<f64>,
}

impl Growth {
    /// The growth from `first` to `last` per step, `steps` steps (of x4 of the size, or of x2
    /// of a depth) lying between them: the geometric mean of each step's.
    fn between(first: Cost, last: Cost, steps: f64) -> Growth {
        let per_step = |ratio: f64| ratio.powf(1.0 / steps);
        Growth {
            time: per_step(last.time.as_secs_f64() / first.time.as_secs_f64()),
            instructions: first
                .instructions
                .zip(last.instructions)
                .filter(|(first, _)| *first > 0)
                .map(|(first, last)| per_step(last as f64 / first as f64)),
        }
    }

    /// The growth in words, per `step`: `x4.52 per x4 in time, x4.31 in instructions`.
    fn describe(&self, step: &str) -> String {
        let mut text = format!("x{:.2} per {} in time", self.time, step);
        if let Some(instructions) = self.instructions {
            write!(text, ", x{:.2} in instructions", instructions).unwrap();
        }
        text
    }
}

/// The growths over their bounds, by the measure that found them. A growth in instructions is
/// the compiler's work, the same at any load, and fails the benchmark; a growth in time fails
/// it only when other processes did not keep the machine busy ([`machine_load::busy`]), and is
/// undecided otherwise. Instructions do not see cache misses or the allocator's waits, which
/// are compile time too, so time stays a judge where it can be one.
#[derive(Debug, Default)]
struct Misses {
    instructions: Vec<String>,
    time: Vec<String>,
}

impl Misses {
    /// Judges the `growth` of a stage against `bound` in instructions and `time_bound` in time,
    /// `last` being its cost at the largest size: in instructions when it ran at least
    /// [`JUDGED_INSTRUCTIONS`] there, in time when it took at least 5 ms. `what` names the
    /// growth from its measure and factor.
    fn judge(
        &mut self,
        growth: Growth,
        last: Cost,
        (bound, time_bound): (f64, f64),
        what: impl Fn(&str, f64) -> String,
    ) {
        let instructions = growth.instructions.filter(|_| {
            last.instructions
                .is_some_and(|count| count >= JUDGED_INSTRUCTIONS)
        });
        let time = (milliseconds(last.time) >= 5.0).then_some(growth.time);
        self.judge_factors(instructions, time, (bound, time_bound), what);
    }

    /// Judges a growth in instructions against `bound` and one in time against `time_bound`,
    /// whatever their size.
    fn judge_factors(
        &mut self,
        instructions: Option<f64>,
        time: Option<f64>,
        (bound, time_bound): (f64, f64),
        what: impl Fn(&str, f64) -> String,
    ) {
        if let Some(factor) = instructions.filter(|factor| *factor > bound) {
            self.instructions.push(what("instructions", factor));
        }
        if let Some(factor) = time.filter(|factor| *factor > time_bound) {
            self.time.push(what("time", factor));
        }
    }
}

/// The stages of shapes whose growth in time is their working set leaving the caches, the
/// same work per item at every size, and whose time is held to [`WORKING_SET_GROWTH`] per x4
/// instead of their bound, which their instructions stay held to:
///
/// - `class-members`'s `mir`: x4.00 and x4.01 per x4 in instructions over four runs, x4.75 to
///   x4.82 in time over three while other processes used 14 or 15 % of the cores' time, and
///   x4.19 from 4,096 members to 16,384 (`ROADMAP.md`). Half of the stage is
///   `TypedFile::lower_classes`, one walk over every type of the typed tree.
/// - `when-patterns`'s `borrow`: x4.02 in instructions, x4.74 to x4.79 in time over the same
///   three runs and x4.84 in a fourth, against its bound of x4.8 ([`LINEAR_BORROW_HEAVY`]).
///
/// A quadratic step still grows x16 in time, and over its bound in instructions: a scan of the
/// earlier bodies planted in MIR lowering took `class-members`'s `mir` to x5.70 in time and
/// x4.53 in instructions at its weakest, x7.78 and x5.75 four times as strong.
const WORKING_SET_STAGES: [(&str, &str); 2] =
    [("class-members", "mir"), ("when-patterns", "borrow")];
const WORKING_SET_GROWTH: f64 = 5.0;

/// The bounds of a growth of `stage` of `shape`, in instructions and in time: `bound` for both,
/// but [`WORKING_SET_GROWTH`] in time for one of [`WORKING_SET_STAGES`].
fn bounds(shape: &str, stage: &str, bound: f64) -> (f64, f64) {
    let working_set = WORKING_SET_STAGES.contains(&(shape, stage));
    (
        bound,
        if working_set {
            WORKING_SET_GROWTH
        } else {
            bound
        },
    )
}

/// The cost of each stage of `program`, `None` for the stages it does not reach.
fn compile(program: &Generated, compiled: bool) -> [Option<Cost>; 11] {
    let mut costs = [None; 11];
    let source = program.source.as_str();
    let (tokens, cost) = timed(|| prism_lexer::Lexer::new(source).tokenize_all());
    costs[0] = Some(cost);
    let (file, cost) = timed(|| prism_parser::Parser::new(tokens).parse_source_file());
    costs[1] = Some(cost);
    let file = file.unwrap_or_else(|error| panic!("parse error: {:?}", error));
    let (abi, cost) = timed(|| prism_abi::FileAbi::extract(&file, "bench", &|_| None));
    costs[2] = Some(cost);
    abi.unwrap_or_else(|error| panic!("ABI error: {:?}", error));
    let package = file.package.as_ref().map(|p| p.package_string());
    let ((tree, errors), cost) = timed(|| {
        let mut checker =
            prism_typechecker::TypeChecker::new(package, "bench").with_library_imports();
        // A UI program sees the toolkit modules' ABIs, which a cached build loads.
        if source.contains("import /prism/compose/") {
            for abi in toolkit_abis() {
                checker.ingest_file_abi(abi);
            }
        }
        // A program using Kotlin's collections sees their files' ABIs (`kotlin-collections`).
        if source.contains("import /prism/collections/") {
            for abi in collection_abis() {
                checker.ingest_file_abi(abi);
            }
        }
        // A program using the string library sees its files' ABIs, as for the toolkit.
        if source.contains("import /prism/text/") {
            for abi in text_abis() {
                checker.ingest_file_abi(abi);
            }
        }
        // A program using the exception classes sees `/prism/core/exceptions`'s ABI.
        if source.contains("import /prism/core/exceptions") {
            for abi in exceptions_abis() {
                checker.ingest_file_abi(abi);
            }
        }
        let tree = checker.check_module(&file);
        (tree, checker.errors)
    });
    costs[3] = Some(cost);
    assert!(errors.is_empty(), "type errors: {:?}", errors);
    let (mir, cost) = timed(|| prism_mir::lower_owned_file(tree));
    costs[4] = Some(cost);
    let (elaborated, cost) = timed(|| prism_borrowck::check_file(&mir));
    costs[5] = Some(cost);
    let elaborated = elaborated.unwrap_or_else(|errors| panic!("borrow errors: {:?}", errors));
    let (composed, cost) = timed(|| prism_cli::compose_file(elaborated));
    costs[6] = Some(cost);
    if !compiled {
        return costs;
    }
    let files = [composed];
    let (instances, cost) = timed(|| {
        let instances = prism_codegen::collect_instances(&[&files[0]])
            .unwrap_or_else(|errors| panic!("instances rejected: {:?}", errors));
        prism_codegen::check_instances(&instances)
            .unwrap_or_else(|errors| panic!("unsupported instances: {:?}", errors));
        instances
    });
    costs[7] = Some(cost);
    let mut module = JITModule::new(JITBuilder::with_isa(isa(&[]), default_libcall_names()));
    // The ISA the backend compiles large functions with (`prism_codegen::isa::is_large`).
    let large = isa(&[("regalloc_algorithm", "single_pass")]);
    // The count pass over every body the backend lowers, the file's and the instances', in the
    // default mode: timed apart, though the backend runs it again inside `lower`, before it
    // lowers each body, so that its share of `lower` shows (D12 of `count-optimizer`). The runs
    // of each body, which the backend computes once for the pass and the lowering, are not the
    // pass's own cost.
    let runs: Vec<Vec<(prism_mir::BodyId, Vec<bool>)>> = std::iter::once(&files[0])
        .chain(instances.iter().map(|unit| &unit.file))
        .map(|file| {
            file.bodies
                .iter()
                .filter(|(_, body)| body.type_parameters.is_empty())
                .map(|(id, body)| (id, prism_mir::counts::continued_blocks(body)))
                .collect()
        })
        .collect();
    let ((), cost) = timed(|| {
        let decisions = prism_mir::counts::Decisions::default();
        let mode = prism_mir::counts::Mode::all();
        for (file, bodies) in std::iter::once(&files[0])
            .chain(instances.iter().map(|unit| &unit.file))
            .zip(&runs)
        {
            for (id, continued) in bodies {
                std::hint::black_box(prism_mir::counts::body_counts_in(
                    file, *id, continued, &mode, &decisions,
                ));
            }
        }
    });
    costs[10] = Some(cost);
    let (units, cost) = timed(|| {
        prism_codegen::check_file(&files[0])
            .unwrap_or_else(|errors| panic!("unsupported: {:?}", errors));
        let mut units = vec![prism_codegen::CodeUnit::lower(&files[0], &mut module).unwrap()];
        for instance in &instances {
            units.push(
                prism_codegen::CodeUnit::lower_named(&instance.file, &instance.symbol, &mut module)
                    .unwrap(),
            );
        }
        units
    });
    costs[8] = Some(cost);
    let code_before = prism_codegen::compiled_code_bytes();
    let ((), cost) = timed(|| {
        let mut context = module.make_context();
        for unit in units {
            for function in unit.functions.into_iter().chain(unit.glue) {
                context.func = function.function;
                prism_codegen::link::define_function(
                    &mut module,
                    &*large,
                    function.id,
                    &mut context,
                )
                .unwrap();
                module.clear_context(&mut context);
            }
        }
    });
    costs[9] = Some(cost);
    // `PRISM_TIMING_CODE=1` prints the bytes of machine code each program compiled to, for
    // the code-size bounds of a change (D17 of `error-unwinding`).
    if std::env::var_os("PRISM_TIMING_CODE").is_some() {
        // Two spaces first: the parent relays the line (`measure_in_child`).
        println!(
            "  code of {}-{}: {} bytes",
            std::env::var(CHILD_SHAPE).unwrap_or_default(),
            program.size,
            prism_codegen::compiled_code_bytes() - code_before
        );
    }
    costs
}

/// The fewest runs [`best_of`] takes of a program faster than a second.
const MIN_RUNS: usize = 5;
/// The fewest runs of a program of a shape whose growth is asserted on average
/// ([`LINEAR_BORROW`], [`LINEAR_BORROW_HEAVY`], [`LINEAR_DEPTH`]). Single runs of the largest
/// `when-patterns` borrow check spread from 41.7 to 47.9 ms within one process, and the fastest
/// of five from 41.6 to 46.4 ms between full runs, which moved its growth between x4.58 and
/// x4.77 per x4 against a bound of x4.6; the fastest of fifteen gave x4.46 to x4.53 over five
/// full runs, every asserted shape varying by 0.1 at most.
const ASSERTED_RUNS: usize = 15;
/// The most runs [`best_of`] takes of a small program.
const MAX_RUNS: usize = 25;
/// How long [`best_of`] keeps running a program once it has run it the fewest times.
const RUN_BUDGET: Duration = Duration::from_millis(1500);

/// The runs of a program that takes over a second. The kernel's work on the thread's account
/// (the page faults of fresh memory) is counted with its instructions and grows with the
/// machine's memory pressure: a single run of `ui-calls` at 4,096 calls read 20 % more
/// instructions in `compose` on a loaded machine than on a quiet one. The fewest of three
/// leaves most of that out.
const LONG_RUNS: usize = 3;

/// The least cost of each stage over at least `min_runs` runs (its fastest time and its fewest
/// instructions), more while they take less than [`RUN_BUDGET`] in all (at most
/// [`MAX_RUNS`]), or over [`LONG_RUNS`] runs when one takes over a second. The smallest size
/// of a shape is the denominator of every growth factor and takes a few milliseconds, so a
/// single interrupted or frequency-scaled run of it would skew the growth in time most: it
/// gets the most runs, for little time.
fn best_of(program: &Generated, compiled: bool, min_runs: usize) -> [Option<Cost>; 11] {
    let start = Instant::now();
    let mut best = compile(program, compiled);
    let total: Duration = best.iter().flatten().map(|cost| cost.time).sum();
    let long = total >= Duration::from_secs(1);
    let more = |runs: usize| {
        if long {
            runs < LONG_RUNS
        } else {
            runs < min_runs || (runs < MAX_RUNS && start.elapsed() < RUN_BUDGET)
        }
    };
    let mut runs = 1;
    while more(runs) {
        let costs = compile(program, compiled);
        for (best, cost) in best.iter_mut().zip(costs) {
            *best = best.zip(cost).map(|(a, b)| a.least(b));
        }
        runs += 1;
    }
    best
}

/// Holds the benchmarks of this file to one at a time: libtest runs them on threads of one
/// process, where each would load the cores, the allocator and the kernel the others measure
/// on. The guard is the turn of the benchmark that holds it.
fn one_benchmark_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Says which measures judge the growths on this machine.
fn print_judges() {
    if counts_instructions() {
        println!(
            "growth judged on the instructions each stage's thread ran, at any load, then on time \
             while other processes use at most {:.0} % of the cores' time",
            machine_load::BUSY * 100.0
        );
    } else {
        println!("this machine counts no instructions per thread: growth judged on time alone");
    }
}

/// The growths in time of `name` over their bounds that are misses: all of them unless other
/// processes used more than [`machine_load::BUSY`] of the cores' time (`others`) while they
/// were measured, when each is printed as undecided instead. Either way the line says how
/// busy the machine was.
fn judge_time(name: &str, time: Vec<String>, others: Option<f64>) -> Vec<String> {
    let busy = machine_load::busy(others);
    let load = others.map_or("an unknown share".to_string(), |share| {
        format!("{:.0} %", share * 100.0)
    });
    for growth in &time {
        if busy {
            println!(
                "  {:<28} UNDECIDED: {} over its bound in time alone, while other processes used \
                 {} of the cores' time: rerun on a quieter machine",
                name, growth, load
            );
        } else {
            println!(
                "  {:<28} MISSED: {} over its bound in time, while other processes used {} of \
                 the cores' time",
                name, growth, load
            );
        }
    }
    if busy {
        Vec::new()
    } else {
        time
    }
}

/// The share of the cores' time that work other than this thread's used since `started`, the
/// thread having used `own_started` then: for a benchmark that runs on a thread of this
/// process, whose processor time the thread's clock gives.
fn others_besides_this_thread(
    started: Option<ProcessorTime>,
    own_started: Option<ThreadUsage>,
) -> Option<f64> {
    let own = usage()
        .zip(own_started)
        .map_or(0.0, |(now, started)| now.since(started).cpu as f64 / 1e9);
    started
        .zip(ProcessorTime::now())
        .and_then(|(started, ended)| ended.others_besides(&started, own))
}

fn run_benchmark() {
    let filter: Option<Vec<String>> = std::env::var("PRISM_TIMING_SHAPES")
        .ok()
        .map(|names| names.split(',').map(str::to_string).collect());
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    print_judges();
    machine_load::print_load("at the start");
    println!(
        "compile time of each stage in ms, {} build, and under it the millions of instructions \
         the stage ran:",
        build
    );
    let mut header = format!("  {:<28}", "program");
    for stage in STAGES {
        write!(header, " {:>9}", stage).unwrap();
    }
    println!("{}   growth", header);
    let mut too_fast_growth = Vec::new();
    let (mut shapes_measured, mut shapes_busy) = (0, 0);
    for shape in shapes() {
        if let Some(names) = &filter {
            if !names.iter().any(|name| shape.name.contains(name.as_str())) {
                continue;
            }
        }
        let started = ProcessorTime::now();
        let misses = measure_in_child(shape.name);
        // The child's processor time is the runs'; the rest of the cores' busy time is other
        // processes', and the other benchmarks of this process.
        let others = started
            .zip(ProcessorTime::now())
            .and_then(|(started, ended)| ended.others_since(&started));
        shapes_measured += 1;
        shapes_busy += machine_load::busy(others) as usize;
        too_fast_growth.extend(misses.instructions);
        too_fast_growth.extend(judge_time(shape.name, misses.time, others));
    }
    machine_load::print_load("at the end");
    println!(
        "other processes kept the machine busy while {} of the {} shapes were measured",
        shapes_busy, shapes_measured
    );
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        assert!(
            too_fast_growth.is_empty(),
            "compilation grows super-linearly for {:?}",
            too_fast_growth
        );
    }
}

/// The environment variable naming the one shape a child process of [`run_benchmark`]
/// measures.
const CHILD_SHAPE: &str = "PRISM_TIMING_CHILD_SHAPE";
/// The prefix of a child's lines that report a growth too fast in instructions.
const TOO_FAST: &str = "too fast: ";
/// The prefix of a child's lines that report a growth too fast in time.
const TOO_FAST_IN_TIME: &str = "too fast in time: ";

/// Measures the shape `name` in a child process running this benchmark for it alone,
/// forwarding its table lines, and returns the growths it found too fast. Each shape starts
/// from a fresh process, so its times depend neither on the heap the shapes measured before it
/// left nor on which shapes a `PRISM_TIMING_SHAPES` filter keeps.
fn measure_in_child(name: &str) -> Misses {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "every_stage_compiles_in_linear_time",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_SHAPE, name)
        .env_remove("PRISM_ASSERT_TIMING")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut misses = Misses::default();
    for line in stdout.lines() {
        if let Some(growth) = line.strip_prefix(TOO_FAST) {
            misses.instructions.push(growth.to_string());
        } else if let Some(growth) = line.strip_prefix(TOO_FAST_IN_TIME) {
            misses.time.push(growth.to_string());
        } else if line.starts_with("  ") {
            println!("{}", line);
        }
    }
    assert!(
        output.status.success(),
        "measuring {} failed:\n{}{}",
        name,
        stdout,
        String::from_utf8_lossy(&output.stderr)
    );
    misses
}

/// Measures `shape` in this process, printing its table lines, and returns the growths it
/// finds too fast.
fn measure_shape(shape: &Shape) -> Misses {
    let mut misses = Misses::default();
    let mut previous: Option<(usize, [Option<Cost>; 11])> = None;
    // The size and `borrow` cost of each program.
    let mut borrow_costs: Vec<(usize, Cost)> = Vec::new();
    // The size and stage costs of each program.
    let mut all_costs: Vec<(usize, [Option<Cost>; 11])> = Vec::new();
    for &size in shape.sizes {
        let program = Generated {
            size,
            source: (shape.generate)(size),
        };
        let asserted = LINEAR_BORROW.contains(&shape.name)
            || LINEAR_BORROW_HEAVY.contains(&shape.name)
            || LINEAR_DEPTH.contains(&shape.name)
            || LINEAR_BACKEND.contains(&shape.name)
            || LINEAR_STAGES.contains(&shape.name)
            || LINEAR_TYPE.contains(&shape.name);
        let min_runs = if asserted { ASSERTED_RUNS } else { MIN_RUNS };
        let costs = best_of(&program, shape.compiled, min_runs);
        let mut line = format!("  {:<28}", format!("{}-{}", shape.name, size));
        let mut instructions_line = format!("  {:<28}", "");
        for cost in costs {
            match cost {
                Some(cost) => write!(line, " {:>9.1}", milliseconds(cost.time)).unwrap(),
                None => write!(line, " {:>9}", "-").unwrap(),
            }
            match cost.and_then(|cost| cost.instructions) {
                Some(count) => write!(instructions_line, " {:>9.2}", count as f64 / 1e6).unwrap(),
                None => write!(instructions_line, " {:>9}", "-").unwrap(),
            }
        }
        if let Some((previous_size, previous_costs)) = previous {
            let size_factor = program.size as f64 / previous_size as f64;
            let stages = || {
                STAGES
                    .iter()
                    .zip(costs.iter().zip(previous_costs))
                    .filter_map(|(stage, (cost, previous))| Some((*stage, (*cost)?, previous?)))
            };
            // The stage that grew the most in time, among those taking at least 5 ms, and the
            // one that grew the most in instructions, among those running at least
            // `JUDGED_INSTRUCTIONS`.
            let worst_time = stages()
                .filter(|(_, cost, _)| milliseconds(cost.time) >= 5.0)
                .map(|(stage, cost, previous)| {
                    (stage, cost.time.as_secs_f64() / previous.time.as_secs_f64())
                })
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let worst_instructions = stages()
                .filter_map(|(stage, cost, previous)| {
                    let (count, previous) = (cost.instructions?, previous.instructions?);
                    (count >= JUDGED_INSTRUCTIONS && previous > 0)
                        .then(|| (stage, count as f64 / previous as f64))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1));
            // A step is super-linear past twice the size's factor, but for the stage that lays
            // out `hierarchy-depth`'s tables, quadratic in the depth by design.
            let step_bound = |stage: &str| {
                if shape.name == "hierarchy-depth" && stage == "lower" {
                    TABLE_DEPTH_GROWTH / 2.0 * size_factor
                } else {
                    2.0 * size_factor
                }
            };
            if let Some((stage, factor)) = worst_time {
                write!(line, "   {} x{:.1} for x{:.1}", stage, factor, size_factor).unwrap();
                if factor > step_bound(stage) {
                    misses
                        .time
                        .push(format!("{}-{} ({} in time)", shape.name, size, stage));
                }
            }
            if let Some((stage, factor)) = worst_instructions {
                write!(
                    instructions_line,
                    "   {} x{:.1} for x{:.1}",
                    stage, factor, size_factor
                )
                .unwrap();
                if factor > step_bound(stage) {
                    misses.instructions.push(format!(
                        "{}-{} ({} in instructions)",
                        shape.name, size, stage
                    ));
                }
            }
        }
        println!("{}", line);
        if counts_instructions() {
            println!("{}", instructions_line);
        }
        borrow_costs.extend(costs[5].map(|cost| (program.size, cost)));
        all_costs.push((program.size, costs));
        let total: Duration = costs.iter().flatten().map(|cost| cost.time).sum();
        previous = Some((program.size, costs));
        if total > Duration::from_secs(20) {
            println!("  {:<28} larger sizes skipped", shape.name);
            break;
        }
    }
    let bound = if LINEAR_BORROW.contains(&shape.name) {
        Some(BORROW_GROWTH)
    } else if LINEAR_BORROW_HEAVY.contains(&shape.name) {
        Some(HEAVY_BORROW_GROWTH)
    } else {
        None
    };
    if let (Some(bound), [(first_size, first), .., (last_size, last)]) = (bound, &borrow_costs[..])
    {
        // The average growth per x4 of the size: the geometric mean of each step's.
        let steps = (*last_size as f64 / *first_size as f64).log(4.0);
        let growth = Growth::between(*first, *last, steps);
        println!(
            "  {:<28} borrow {} on average",
            shape.name,
            growth.describe("x4")
        );
        misses.judge(
            growth,
            *last,
            bounds(shape.name, "borrow", bound),
            |measure, factor| {
                format!(
                    "{} (borrow x{:.2} per x4 in {})",
                    shape.name, factor, measure
                )
            },
        );
    }
    // The stages held to near-linear growth: the backend's two, and for a shape of
    // `LINEAR_STAGES` the type checker, MIR lowering and the borrow checker too.
    let linear_stages: &[usize] = if LINEAR_STAGES.contains(&shape.name) {
        &[3, 4, 5, 8, 9]
    } else if LINEAR_TYPE.contains(&shape.name) {
        &[3]
    } else if LINEAR_BACKEND.contains(&shape.name) {
        &[8, 9]
    } else {
        &[]
    };
    if let (false, [(first_size, first), .., (last_size, last)]) =
        (linear_stages.is_empty(), &all_costs[..])
    {
        // The average growth per x4 of the size of each of these stages.
        let steps = (*last_size as f64 / *first_size as f64).log(4.0);
        for &index in linear_stages {
            let (Some(first), Some(last)) = (first[index], last[index]) else {
                continue;
            };
            let growth = Growth::between(first, last, steps);
            println!(
                "  {:<28} {} {} on average",
                shape.name,
                STAGES[index],
                growth.describe("x4")
            );
            let bounds = bounds(shape.name, STAGES[index], BACKEND_GROWTH);
            misses.judge(growth, last, bounds, |measure, factor| {
                format!(
                    "{} ({} x{:.2} per x4 in {})",
                    shape.name, STAGES[index], factor, measure
                )
            });
        }
    }
    if let (true, [(first_size, first), .., (last_size, last)]) =
        (LINEAR_DEPTH.contains(&shape.name), &all_costs[..])
    {
        // The average growth per doubling of the depth of each stage: the geometric mean
        // of each step's.
        let steps = (*last_size as f64 / *first_size as f64).log2();
        for (stage, (first, last)) in STAGES.iter().zip(first.iter().zip(last)) {
            let (Some(first), Some(last)) = (first, last) else {
                continue;
            };
            let growth = Growth::between(*first, *last, steps);
            let judged_in_instructions = last
                .instructions
                .is_some_and(|count| count >= JUDGED_INSTRUCTIONS);
            if milliseconds(last.time) >= 5.0 || judged_in_instructions {
                println!(
                    "  {:<28} {} {} on average",
                    shape.name,
                    stage,
                    growth.describe("x2")
                );
                let limit = if shape.name == "hierarchy-depth" && *stage == "lower" {
                    TABLE_DEPTH_GROWTH
                } else {
                    DEPTH_GROWTH
                };
                let bounds = bounds(shape.name, stage, limit);
                misses.judge(growth, *last, bounds, |measure, factor| {
                    format!(
                        "{} ({} x{:.2} per x2 in {})",
                        shape.name, stage, factor, measure
                    )
                });
            }
        }
    }
    misses
}

/// The shapes [`smallest_sizes_grow_linearly_in_instructions`] checks in the default
/// `cargo test`, each at [`QUICK_SIZES`].
const QUICK_SHAPES: [&str; 2] = ["moves-and-drops", "arguments-clone"];
const QUICK_SIZES: [usize; 2] = [256, 1024];

/// A check of the default `cargo test`, about a second of its time, so that a quadratic step
/// of the backend is not left to the benchmark above, which `strings-as-objects` did not run:
/// each shape of [`QUICK_SHAPES`] is compiled twice at each of [`QUICK_SIZES`], keeping each
/// stage's fewest instructions, and its `lower` and `clif` may grow at most
/// [`BACKEND_GROWTH`] per x4, any other stage twice as fast as the size, where the stage runs at
/// least [`JUDGED_INSTRUCTIONS`] at the larger size. Instructions do not depend on the
/// machine's load, so the check is judged at any load; where the platform counts none, it is
/// skipped. A quadratic `lower` grew x10.1 here (`moves-and-drops`), a linear one x4.0.
#[test]
fn smallest_sizes_grow_linearly_in_instructions() {
    if !counts_instructions() {
        return;
    }
    let mut misses = Vec::new();
    for name in QUICK_SHAPES {
        let shape = shapes()
            .into_iter()
            .find(|shape| shape.name == name)
            .unwrap_or_else(|| panic!("no shape {}", name));
        let [small, large] = QUICK_SIZES.map(|size| {
            let program = Generated {
                size,
                source: (shape.generate)(size),
            };
            let mut best = compile(&program, shape.compiled);
            for (best, cost) in best.iter_mut().zip(compile(&program, shape.compiled)) {
                *best = best.zip(cost).map(|(a, b)| a.least(b));
            }
            best
        });
        let steps = (QUICK_SIZES[1] as f64 / QUICK_SIZES[0] as f64).log(4.0);
        for (stage, name) in STAGES.iter().enumerate() {
            let (Some(Some(small)), Some(Some(large))) = (
                small[stage].map(|cost| cost.instructions),
                large[stage].map(|cost| cost.instructions),
            ) else {
                continue;
            };
            if large < JUDGED_INSTRUCTIONS {
                continue;
            }
            let growth = (large as f64 / small.max(1) as f64).powf(1.0 / steps);
            let bound = if matches!(*name, "lower" | "clif") {
                BACKEND_GROWTH
            } else {
                8.0
            };
            if growth > bound {
                misses.push(format!(
                    "{} ({} x{:.2} per x4 in instructions, bound x{})",
                    shape.name, name, growth, bound
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "compilation grows super-linearly for {:?}",
        misses
    );
}

#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn every_stage_compiles_in_linear_time() {
    let run = || match std::env::var(CHILD_SHAPE) {
        Ok(name) => {
            let shape = shapes()
                .into_iter()
                .find(|shape| shape.name == name)
                .unwrap_or_else(|| panic!("no shape {}", name));
            // Ends the line libtest's `test ... ` starts, so that every table line is whole.
            println!();
            let misses = measure_shape(&shape);
            for growth in misses.instructions {
                println!("{}{}", TOO_FAST, growth);
            }
            for growth in misses.time {
                println!("{}{}", TOO_FAST_IN_TIME, growth);
            }
        }
        Err(_) => run_benchmark(),
    };
    // The stack of `prism`'s main thread, which the recursive passes run on.
    let _turn = one_benchmark_at_a_time();
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

/// D1, D2 and D14 of `explicit-library`: Phase 2 of `n` small workspace files, each importing
/// `/prism/core` and three files of `/prism/collections` and calling `println`, `listOf` and
/// two helpers, as the driver checks them: each checker ingests its four imports' ABIs and
/// shares the member scope built once. The time per file must stay flat as `n` grows (at 4,096 files within x1.2
/// of 256 files', under `PRISM_ASSERT_TIMING=1`): a file pays for what it imports, never for
/// the rest of the library. Beside it, the time per file of the member scope alone (a file
/// importing nothing, calling members only).
fn library_imports_benchmark() {
    let abis = |modules: &[&str]| -> Vec<prism_abi::FileAbi> {
        let abis =
            prism_cli::library_abis(modules).unwrap_or_else(|error| panic!("{}", error.render()));
        assert_eq!(abis.len(), modules.len());
        abis
    };
    // The files `library_file` imports.
    let imported = abis(&[
        "prism/collections/count",
        "prism/collections/list_of",
        "prism/collections/map",
        "prism/core",
    ]);
    let member_abis = abis(prism_library::MEMBER_MODULES);
    let (members, build) = timed(|| {
        std::sync::Arc::new(prism_typechecker::MemberScope::from_abis(
            &member_abis.iter().collect::<Vec<_>>(),
        ))
    });
    println!(
        "member scope built once in {:.3} ms",
        milliseconds(build.time)
    );
    println!(
        "  {:<12} {:>14} {:>14} {:>18} {:>22}",
        "files", "imports ms", "us per file", "members only us", "instructions per file"
    );
    let started = (ProcessorTime::now(), usage());
    // The time and the instructions per file of each size, with the imports.
    let mut per_file: Vec<(f64, Option<f64>)> = Vec::new();
    for files in [256, 1024, 4096] {
        let parsed: Vec<_> = (0..files)
            .map(|i| prism_parser::parse_source(&library_file(i)).unwrap())
            .collect();
        let members_only: Vec<_> = (0..files)
            .map(|i| {
                prism_parser::parse_source(&format!(
                    "fun f{i}(xs: &List<Int>): Int = xs.size + {i}.toString().length\n"
                ))
                .unwrap()
            })
            .collect();
        let check_all = |files: &[prism_ast::SourceFile], import: bool| {
            timed(|| {
                for (i, file) in files.iter().enumerate() {
                    let mut checker = prism_typechecker::TypeChecker::new(None, format!("f{}", i))
                        .with_members(std::sync::Arc::clone(&members));
                    if import {
                        for abi in &imported {
                            checker.ingest_file_abi(abi);
                        }
                    }
                    checker.check_module(file);
                    assert!(checker.errors.is_empty(), "{:?}", checker.errors);
                }
            })
            .1
        };
        let least = |costs: Vec<Cost>| costs.into_iter().reduce(Cost::least).unwrap();
        let with_imports = least((0..5).map(|_| check_all(&parsed, true)).collect());
        let alone = least((0..5).map(|_| check_all(&members_only, false)).collect());
        let micros = with_imports.time.as_secs_f64() * 1e6 / files as f64;
        let instructions = with_imports
            .instructions
            .map(|count| count as f64 / files as f64);
        println!(
            "  {:<12} {:>14.1} {:>14.2} {:>18.2} {:>22}",
            files,
            milliseconds(with_imports.time),
            micros,
            alone.time.as_secs_f64() * 1e6 / files as f64,
            instructions.map_or("-".to_string(), |count| format!("{:.0}", count))
        );
        per_file.push((micros, instructions));
    }
    let others = others_besides_this_thread(started.0, started.1);
    let ((first_time, first_instructions), (last_time, last_instructions)) =
        (per_file[0], per_file[per_file.len() - 1]);
    let mut misses = Misses::default();
    misses.judge_factors(
        first_instructions
            .zip(last_instructions)
            .map(|(first, last)| last / first),
        Some(last_time / first_time),
        (1.2, 1.2),
        |measure, factor| {
            format!(
                "the cost of library imports per file grows x{:.2} in {} from 256 files to 4096",
                factor, measure
            )
        },
    );
    let mut missed = misses.instructions;
    missed.extend(judge_time("library imports", misses.time, others));
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        assert!(missed.is_empty(), "{:?}", missed);
    }
}

#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn library_imports_cost_per_file() {
    let _turn = one_benchmark_at_a_time();
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(library_imports_benchmark)
        .unwrap()
        .join()
        .unwrap();
}

/// The most instructions per file that checking a small file naming a list may cost over
/// checking one naming none (D26 of `kotlin-collections`): the list's own work, its parameter
/// type and `size`, about 0.12 M in a release build. Each file ingesting the six declaration
/// member files' definitions again, as before D26, cost about 1.4 M more.
const NAMING_A_LIST_PER_FILE: f64 = 300_000.0;

/// D26 of `kotlin-collections`: Phase 2 of `n` small workspace files that each name a list
/// (`fun f(xs: List<Int>): Int = xs.size`) against `n` that name no collection, as the driver
/// checks them: each checker installs the member scope, built once, which ingests the
/// declaration member files' definitions once per process. The instructions per file of the
/// first must stay within [`NAMING_A_LIST_PER_FILE`] of the second's, so that the member files'
/// definitions are never ingested per file again (the small-files principle: an app of 300
/// small files would pay it 300 times). Judged in instructions only, under
/// `PRISM_ASSERT_TIMING=1`.
fn member_files_benchmark() {
    let member_abis = prism_cli::library_abis(prism_library::MEMBER_MODULES)
        .unwrap_or_else(|error| panic!("{}", error.render()));
    let members = std::sync::Arc::new(prism_typechecker::MemberScope::from_abis(
        &member_abis.iter().collect::<Vec<_>>(),
    ));
    let files = 1024;
    let parse = |source: &dyn Fn(usize) -> String| -> Vec<(bool, prism_ast::SourceFile)> {
        (0..files)
            .map(|i| {
                let source = source(i);
                (
                    prism_library::names_a_collection(&source),
                    prism_parser::parse_source(&source).unwrap(),
                )
            })
            .collect()
    };
    let naming = parse(&|i| format!("fun f{i}(xs: List<Int>): Int = xs.size + {i}\n"));
    let plain = parse(&|i| format!("fun f{i}(x: Int): Int = x.toString().length + {i}\n"));
    assert!(naming.iter().all(|(names, _)| *names) && plain.iter().all(|(names, _)| !*names));
    let check_all = |parsed: &[(bool, prism_ast::SourceFile)]| {
        timed(|| {
            for (i, (names, file)) in parsed.iter().enumerate() {
                let mut checker = prism_typechecker::TypeChecker::new(None, format!("f{}", i))
                    .with_members_for(std::sync::Arc::clone(&members), *names);
                checker.check_module(file);
                assert!(checker.errors.is_empty(), "{:?}", checker.errors);
            }
        })
        .1
    };
    // The first check of a file naming a list builds the shared tables, once per process.
    check_all(&naming[..1]);
    let least = |costs: Vec<Cost>| costs.into_iter().reduce(Cost::least).unwrap();
    let naming_cost = least((0..5).map(|_| check_all(&naming)).collect());
    let plain_cost = least((0..5).map(|_| check_all(&plain)).collect());
    println!(
        "  {:<28} {:>12} {:>24}",
        "files of 1024", "us per file", "instructions per file"
    );
    let mut per_file = Vec::new();
    for (name, cost) in [("naming a list", naming_cost), ("naming none", plain_cost)] {
        let instructions = cost.instructions.map(|count| count as f64 / files as f64);
        println!(
            "  {:<28} {:>12.2} {:>24}",
            name,
            cost.time.as_secs_f64() * 1e6 / files as f64,
            instructions.map_or("-".to_string(), |count| format!("{:.0}", count))
        );
        per_file.push(instructions);
    }
    let Some((naming, plain)) = per_file[0].zip(per_file[1]) else {
        return;
    };
    println!(
        "  a list costs a file {:.0} instructions more (bound {:.0})",
        naming - plain,
        NAMING_A_LIST_PER_FILE
    );
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        assert!(
            naming - plain <= NAMING_A_LIST_PER_FILE,
            "a file that names a list costs {:.0} instructions more to check than one that names none, over the bound of {:.0}: are the member files' definitions ingested per file again?",
            naming - plain,
            NAMING_A_LIST_PER_FILE
        );
    }
}

#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn member_files_cost_per_file() {
    let _turn = one_benchmark_at_a_time();
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(member_files_benchmark)
        .unwrap()
        .join()
        .unwrap();
}

/// The composed MIR of `source`, compiled as [`compile`] compiles it.
fn composed_file(source: &str) -> prism_mir::MirFile {
    let file = prism_parser::parse_source(source).unwrap_or_else(|error| panic!("{:?}", error));
    let package = file.package.as_ref().map(|p| p.package_string());
    let mut checker = prism_typechecker::TypeChecker::new(package, "bench").with_library_imports();
    let tree = checker.check_module(&file);
    assert!(
        checker.errors.is_empty(),
        "type errors: {:?}",
        checker.errors
    );
    let elaborated = prism_borrowck::check_file(&prism_mir::lower_file(&tree))
        .unwrap_or_else(|errors| panic!("borrow errors: {:?}", errors));
    prism_cli::compose_file(elaborated)
}

/// The shapes whose instance collection is held to near-linear growth while its data is in the
/// caches (`INSTANCE_GROWTH` per x4 on average): the collection reads each body's header and
/// only the blocks of the bodies that request instances (`Body::requests_instances`), so a
/// large file whose composables make no generic call costs a visit per body. Reading every
/// block, as it did, grew x10 per x4 at 4,096 composables, the 360-byte blocks of the composed
/// file outgrowing the caches. The single cold run of the main benchmark's `inst` column stays
/// under a millisecond, too little for its growth to be measured reliably.
const LINEAR_INSTANCES: [(&str, Generator); 4] = [
    ("durable-arguments", durable_arguments),
    ("generic-hook-instances", generic_hook_instances),
    ("many-composables", many_composables),
    ("many-instances", many_instances),
];
const INSTANCE_GROWTH: f64 = 4.6;

/// A shape's generator: its program at a size.
type Generator = fn(usize) -> String;

fn instance_benchmark() {
    println!("instance collection in us and thousands of instructions, warm, best of 20 runs:");
    let started = (ProcessorTime::now(), usage());
    let mut misses = Misses::default();
    for (name, generate) in LINEAR_INSTANCES {
        let mut costs = Vec::new();
        for size in SIZES {
            let file = composed_file(&generate(*size));
            let collect = || {
                timed(|| {
                    let instances = prism_codegen::collect_instances(&[&file])
                        .unwrap_or_else(|errors| panic!("instances rejected: {:?}", errors));
                    prism_codegen::check_instances(&instances)
                        .unwrap_or_else(|errors| panic!("unsupported instances: {:?}", errors));
                })
                .1
            };
            collect();
            let best = (0..20).map(|_| collect()).reduce(Cost::least).unwrap();
            println!(
                "  {:<28} {:>10.1} {:>10}",
                format!("{}-{}", name, size),
                best.time.as_secs_f64() * 1e6,
                best.instructions.map_or("-".to_string(), |count| format!(
                    "{:.1}",
                    count as f64 / 1e3
                ))
            );
            costs.push((*size, best));
        }
        let ((first_size, first), (last_size, last)) = (costs[0], costs[costs.len() - 1]);
        let steps = (last_size as f64 / first_size as f64).log(4.0);
        let growth = Growth::between(first, last, steps);
        println!("  {:<28} inst {} on average", name, growth.describe("x4"));
        misses.judge_factors(
            growth.instructions,
            Some(growth.time),
            (INSTANCE_GROWTH, INSTANCE_GROWTH),
            |measure, factor| format!("{} (inst x{:.2} per x4 in {})", name, factor, measure),
        );
    }
    let others = others_besides_this_thread(started.0, started.1);
    let mut too_fast_growth = misses.instructions;
    too_fast_growth.extend(judge_time("instances", misses.time, others));
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        assert!(
            too_fast_growth.is_empty(),
            "instance collection grows super-linearly for {:?}",
            too_fast_growth
        );
    }
}

#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn instances_are_collected_in_linear_time() {
    let _turn = one_benchmark_at_a_time();
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(instance_benchmark)
        .unwrap()
        .join()
        .unwrap();
}

// --- Programs of several files (D9 of `explicit-file-imports`)

/// A program of several files: each file by its path under the workspace root, and the entry.
struct GeneratedWorkspace {
    files: Vec<(String, String)>,
    entry: &'static str,
}

/// `many-imports`: an entry file with `n` import lines, one per file of a directory, each file
/// declaring four public functions, and calls of one function of sixteen of them. Every file
/// is reached: the shape measures what an import line costs the resolver, the importer's
/// check (each import's ABI ingested) and its key.
fn many_imports(n: usize) -> GeneratedWorkspace {
    let mut files: Vec<(String, String)> = (0..n)
        .map(|i| {
            (
                format!("lib/file{i}.prism"),
                format!(
                    "package lib\n\n{}",
                    join(4, "", |k| format!(
                        "public fun f{i}_{k}(x: Int): Int = x + {k}\n"
                    ))
                ),
            )
        })
        .collect();
    let step = n / 16;
    files.push((
        "app/main.prism".to_string(),
        format!(
            "package app\n\n{}\nfun main() {{\n    var total = 0\n{}}}\n",
            join(n, "", |i| format!("import /lib/file{i}\n")),
            join(16, "", |j| format!(
                "    total += f{}_{}(total)\n",
                j * step,
                j % 4
            ))
        ),
    ));
    GeneratedWorkspace {
        files,
        entry: "app/main.prism",
    }
}

/// `grouped-imports`: `many-imports` with its `n` import lines written as one group,
/// `import /lib/{file0, file1, ...}`, one name per line. The parser expands the group into the
/// same imports (D2 of `grouped-imports`), so it should cost what `many-imports` costs.
fn grouped_imports(n: usize) -> GeneratedWorkspace {
    let mut workspace = many_imports(n);
    let (_, main) = workspace
        .files
        .last_mut()
        .expect("the entry is the last file");
    let lines = join(n, "", |i| format!("import /lib/file{i}\n"));
    let group = format!(
        "import /lib/{{\n{}}}\n",
        join(n, "", |i| format!("    file{i},\n"))
    );
    *main = main.replacen(&lines, &group, 1);
    assert!(main.contains("import /lib/{"), "the imports are grouped");
    workspace
}

/// `small-files`: a program of `n` small files in a chain of directories of sixteen. Each file
/// imports the next file of its directory by its name and calls its function, and the first
/// file of a directory also imports the first file of the next directory by its path. The
/// shape measures what a file costs a program: its read, its node, its Phase 1, its key and
/// its check against one or two imports.
fn small_files(n: usize) -> GeneratedWorkspace {
    let directories = n / 16;
    let mut files = Vec::with_capacity(n);
    for d in 0..directories {
        for j in 0..16 {
            let mut imports = String::new();
            let mut body = "x".to_string();
            if j + 1 < 16 {
                imports.push_str(&format!("import f{}\n", j + 1));
                body = format!("step{d}_{}(x) + 1", j + 1);
            }
            if j == 0 && d + 1 < directories {
                imports.push_str(&format!("import /d{}/f0\n", d + 1));
                body.push_str(&format!(" + step{}_0(x)", d + 1));
            }
            let main = if d == 0 && j == 0 {
                "\nfun main() {\n    val total = step0_0(0)\n}\n"
            } else {
                ""
            };
            files.push((
                format!("d{d}/f{j}.prism"),
                format!(
                    "package d{d}\n\n{imports}\npublic fun step{d}_{j}(x: Int): Int = {body}\n{main}"
                ),
            ));
        }
    }
    GeneratedWorkspace {
        files,
        entry: "d0/f0.prism",
    }
}

/// A shape of several files' generator: its program at a size.
type WorkspaceGenerator = fn(usize) -> GeneratedWorkspace;

/// The shapes of several files, each held to near-linear growth of its resolution, of its
/// check without a cache and of its check with every verdict cached: at most `FILES_GROWTH`
/// per x4 on average from the smallest size to the largest, for a time of at least 5 ms at the
/// largest.
const FILES_SHAPES: [(&str, WorkspaceGenerator); 3] = [
    ("many-imports", many_imports),
    ("grouped-imports", grouped_imports),
    ("small-files", small_files),
];
const FILES_GROWTH: f64 = 4.6;

fn files_benchmark() {
    let filter: Option<Vec<String>> = std::env::var("PRISM_TIMING_SHAPES")
        .ok()
        .map(|names| names.split(',').map(str::to_string).collect());
    let base = std::env::temp_dir().join(format!("prism_files_timing_{}", std::process::id()));
    println!(
        "  {:<20} {:>6} {:>12} {:>12} {:>14} {:>16}   millions of instructions",
        "shape", "files", "resolve", "check", "cached check", "us per file"
    );
    let started = (ProcessorTime::now(), usage());
    let mut misses = Misses::default();
    for (name, generate) in FILES_SHAPES {
        if filter
            .as_ref()
            .is_some_and(|names| !names.iter().any(|wanted| name.contains(wanted.as_str())))
        {
            continue;
        }
        // The costs of each size: resolution, the check, the cached check.
        let mut costs: Vec<[Cost; 3]> = Vec::new();
        for size in SIZES {
            let workspace = generate(*size);
            let root = base.join(format!("{}-{}", name, size));
            for (path, source) in &workspace.files {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, source).unwrap();
            }
            let entry = root.join(workspace.entry);
            // One resolution of the program, as a new process does it: every file the entry
            // reaches read and parsed once.
            let resolve = || {
                let (graph, cost) = timed(|| {
                    prism_resolver::DependencyGraph::from_entries_with_library(
                        &[&entry],
                        prism_library::Library::bundled(),
                    )
                    .unwrap_or_else(|error| panic!("{:?}", error))
                });
                let reached = graph
                    .nodes
                    .values()
                    .filter(|node| !node.is_library())
                    .count();
                (cost, reached)
            };
            let (_, reached) = resolve();
            assert_eq!(
                reached,
                workspace.files.len(),
                "{}-{}: every file is reached",
                name,
                size
            );
            let least = |costs: Vec<Cost>| costs.into_iter().reduce(Cost::least).unwrap();
            let resolved = least((0..5).map(|_| resolve().0).collect());
            let check = |options: &prism_cli::CheckOptions| {
                let (report, cost) = timed(|| {
                    prism_cli::check_path_with(&entry, options)
                        .unwrap_or_else(|error| panic!("{}", error.render()))
                });
                assert_eq!(report.total_files, workspace.files.len());
                cost
            };
            let uncached = prism_cli::CheckOptions::default();
            let checked = least((0..3).map(|_| check(&uncached)).collect());
            let cached = prism_cli::CheckOptions {
                cache: Some(prism_cli::cache::BuildCache::open(
                    root.join(".cache"),
                    prism_abi::ContentHash::of(b"the benchmark's compiler"),
                )),
                ..prism_cli::CheckOptions::default()
            };
            // The first check with the cache writes the entries.
            check(&cached);
            let reused = least((0..3).map(|_| check(&cached)).collect());
            let mut instructions = String::new();
            for cost in [resolved, checked, reused] {
                match cost.instructions {
                    Some(count) => write!(instructions, " {:>9.2}", count as f64 / 1e6).unwrap(),
                    None => write!(instructions, " {:>9}", "-").unwrap(),
                }
            }
            println!(
                "  {:<20} {:>6} {:>9.3} ms {:>9.1} ms {:>11.1} ms {:>16.1} {}",
                format!("{}-{}", name, size),
                workspace.files.len(),
                milliseconds(resolved.time),
                milliseconds(checked.time),
                milliseconds(reused.time),
                checked.time.as_secs_f64() * 1e6 / workspace.files.len() as f64,
                instructions
            );
            costs.push([resolved, checked, reused]);
            std::fs::remove_dir_all(&root).ok();
        }
        let steps = (SIZES[SIZES.len() - 1] as f64 / SIZES[0] as f64).log(4.0);
        for (stage, label) in ["resolve", "check", "cached check"].iter().enumerate() {
            let (first, last) = (costs[0][stage], costs[costs.len() - 1][stage]);
            let growth = Growth::between(first, last, steps);
            println!(
                "  {:<20} {} {} on average",
                name,
                label,
                growth.describe("x4")
            );
            misses.judge(
                growth,
                last,
                (FILES_GROWTH, FILES_GROWTH),
                |measure, factor| {
                    format!("{} ({} x{:.2} per x4 in {})", name, label, factor, measure)
                },
            );
        }
    }
    std::fs::remove_dir_all(&base).ok();
    let others = others_besides_this_thread(started.0, started.1);
    let mut too_fast_growth = misses.instructions;
    too_fast_growth.extend(judge_time("programs of many files", misses.time, others));
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        assert!(
            too_fast_growth.is_empty(),
            "a program of several files grows super-linearly for {:?}",
            too_fast_growth
        );
    }
}

/// D9 of `explicit-file-imports`: a file that imports many files and a program of many small
/// files resolve and check in time near-linear in their files.
#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn programs_of_many_files_compile_in_linear_time() {
    let _turn = one_benchmark_at_a_time();
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(files_benchmark)
        .unwrap()
        .join()
        .unwrap();
}

// --- The precompiled library's load (D14 of `precompiled-library`)

/// The numbers of library files `library-reach`'s entry imports.
const REACH_SIZES: [usize; 3] = [6, 24, 96];

/// The growth of `library-reach`'s `load` per x4 of its imports.
const REACH_GROWTH: f64 = 4.6;

/// `library-reach`: an entry file importing `n` library modules, spread evenly over the
/// bundled library's sorted module paths, with an empty `main`. Every library file it reaches
/// is served by the precompiled library: the shape measures what a reached library file costs
/// a start, its lookup in the image's index, the comparison of its source, the decoding of its
/// Phase 1, summary and unit, and its definition in the JIT module.
fn library_reach(n: usize) -> String {
    let mut modules: Vec<&str> = prism_library::Library::bundled()
        .modules()
        .iter()
        .map(|module| module.path.as_str())
        .collect();
    modules.sort();
    let step = modules.len() as f64 / n as f64;
    let imports = join(n, "", |i| {
        format!("import /{}\n", modules[(i as f64 * step) as usize])
    });
    format!("package app\n\n{imports}\nfun main() {{}}\n")
}

fn library_reach_benchmark() {
    let root = std::env::temp_dir().join(format!("prism_reach_timing_{}", std::process::id()));
    let started = (ProcessorTime::now(), usage());
    let options = prism_cli::RunOptions::default();
    assert!(
        options.library_image.is_some(),
        "the benchmark measures the precompiled library"
    );
    println!(
        "  {:<20} {:>8} {:>8} {:>12} {:>16}",
        "shape", "imports", "reached", "load", "M instructions"
    );
    let mut costs = Vec::new();
    for size in REACH_SIZES {
        let entry = root.join(format!("{size}/app/main.prism"));
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, library_reach(size)).unwrap();
        let load = || {
            timed(|| {
                prism_cli::compile_program_with(&entry, &options)
                    .unwrap_or_else(|error| panic!("{}", error.render()))
            })
        };
        let (program, _) = load();
        let reached: Vec<&prism_cli::CacheOutcome> = program
            .files
            .iter()
            .filter(|(path, _)| path.is_relative())
            .map(|(_, outcome)| outcome)
            .collect();
        assert!(
            reached
                .iter()
                .all(|outcome| **outcome == prism_cli::CacheOutcome::Precompiled),
            "every library file is served"
        );
        let cost = (0..5)
            .map(|_| load().1)
            .reduce(Cost::least)
            .expect("five loads");
        println!(
            "  {:<20} {:>8} {:>8} {:>9.3} ms {:>16}",
            format!("library-reach-{size}"),
            size,
            reached.len(),
            milliseconds(cost.time),
            cost.instructions.map_or("-".to_string(), |count| format!(
                "{:.2}",
                count as f64 / 1e6
            ))
        );
        costs.push(cost);
    }
    std::fs::remove_dir_all(&root).ok();
    let steps = (REACH_SIZES[2] as f64 / REACH_SIZES[0] as f64).log(4.0);
    let growth = Growth::between(costs[0], costs[2], steps);
    println!(
        "  {:<20} load {} on average",
        "library-reach",
        growth.describe("x4")
    );
    // Its instructions are judged at any count: a load is a few tens of millions, below what
    // the other shapes need, and counts do not move with the machine's load.
    let mut misses = Misses::default();
    misses.judge_factors(
        growth.instructions,
        (milliseconds(costs[2].time) >= 5.0).then_some(growth.time),
        (REACH_GROWTH, REACH_GROWTH),
        |measure, factor| format!("library-reach (load x{:.2} per x4 in {})", factor, measure),
    );
    let others = others_besides_this_thread(started.0, started.1);
    let mut over = misses.instructions;
    over.extend(judge_time(
        "the precompiled library's load",
        misses.time,
        others,
    ));
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        assert!(
            over.is_empty(),
            "the precompiled library's load grows super-linearly: {:?}",
            over
        );
    }
}

/// D14 of `precompiled-library`: a start loads the library files it reaches from the
/// precompiled library in time near-linear in their number (`library-reach`, stage `load`).
#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn the_precompiled_library_loads_in_linear_time() {
    let _turn = one_benchmark_at_a_time();
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(library_reach_benchmark)
        .unwrap()
        .join()
        .unwrap();
}

// The compile cost of one construct, recorded.
//
// The growth bounds above judge how each stage's cost grows with a program's size, not what one
// item costs: a change that made every loop 7 to 15 % heavier to compile grew linearly and passed
// them all. So a few constructs common in app code have a record of what one of them costs to
// compile, in instructions, as the frames of `app_frame_timing` have theirs.

/// A construct whose compile cost per item is recorded: a program of `n` items of it, and what
/// one item costs in the stages from `lex` to `clif`.
///
/// A record moves only in a commit that says why: down in the commit that makes the construct
/// lighter to compile, and never up to make the benchmark pass. The records are of
/// `count-optimizer`'s sixth implementer (2026-11-20), after `shared_variables` lost its SipHash
/// sets; the commit that moves one says by how much, and why.
struct Construct {
    name: &'static str,
    generate: fn(usize) -> String,
    /// The instructions one item adds to the stages from `lex` to `clif` (the `count` column,
    /// which `lower` runs again inside itself, left out), on the reference machine of
    /// `docs/north-star.md` (an M4 Pro, macOS 27, release build). The driver's own work per
    /// function (resolution, summaries, the artifact, symbols, linking), about 3 % more under
    /// `prism run`, is not in it.
    record: u64,
}

/// Whether the records apply here: they are counts of arm64 code generation on macOS, and the
/// instructions the compiler runs differ on another target.
fn construct_records_apply() -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64"))
}

/// The two sizes of each construct's program: the cost of one item is the difference of their
/// costs over the difference of their sizes, so that what a program costs whatever its size
/// (`main`, the imports' ABIs, a module's setup) cancels.
const CONSTRUCT_SIZES: [usize; 2] = [64, 256];

/// How far a construct's cost per item may be from its record, either way: a miss is a change
/// of the compiler's work, which a busy machine does not move. Two full runs at load averages
/// of 9 to 12 agreed within 0.05 % on every construct.
const CONSTRUCT_TOLERANCE: f64 = 0.02;

/// The runs of each size of a construct, keeping each stage's fewest instructions.
const CONSTRUCT_RUNS: usize = 5;

/// `n` functions taking `xs: parameter`, each with the body `body`, after `prelude`: the program
/// of the per-function records.
fn functions_over(n: usize, prelude: &str, parameter: &str, body: &str) -> String {
    let mut source = format!(
        "import /prism/core\nimport /prism/collections/list_of\nimport /prism/collections/array_list\n{prelude}"
    );
    for i in 0..n {
        writeln!(source, "fun f{i}(xs: {parameter}): Int {{\n{body}}}").unwrap();
    }
    source.push_str("fun main() {\n    println(\"ok\")\n}\n");
    source
}

/// A function of three statements over a list: what a function costs with no loop.
fn construct_statements(n: usize) -> String {
    functions_over(
        n,
        "",
        "List<Int>",
        "    var s = 0\n    s += xs.size\n    return s\n",
    )
}

/// A `while` loop over a list's indices.
fn construct_while_loop(n: usize) -> String {
    functions_over(
        n,
        "",
        "List<Int>",
        "    var s = 0\n    var i = 0\n    while (i < xs.size) {\n        s += xs[i]\n        i += 1\n    }\n    return s\n",
    )
}

/// A `for` loop over a range of a list's indices.
fn construct_range_loop(n: usize) -> String {
    functions_over(
        n,
        "",
        "List<Int>",
        "    var s = 0\n    for (i in 0..<xs.size) {\n        s += xs[i]\n    }\n    return s\n",
    )
}

/// The body of a `for` loop over `xs` adding `element` of each element.
fn for_loop_body(element: &str) -> String {
    format!("    var s = 0\n    for (x in xs) {{\n        s += {element}\n    }}\n    return s\n")
}

/// A `for` loop over an `ArrayList<Int>`: the in-line form alone.
fn construct_array_list_loop(n: usize) -> String {
    functions_over(n, "", "ArrayList<Int>", &for_loop_body("x"))
}

/// A `for` loop over a `List<Int>`: the forms of a loop over an interface.
fn construct_list_loop(n: usize) -> String {
    functions_over(n, "", "List<Int>", &for_loop_body("x"))
}

/// A `for` loop over a `List` of a class, reading a property of each element.
fn construct_class_list_loop(n: usize) -> String {
    functions_over(
        n,
        "class Node(val id: Int)\n",
        "List<Node>",
        &for_loop_body("x.id"),
    )
}

/// A `for` loop over a `List<String>`, reading each element's length.
fn construct_string_list_loop(n: usize) -> String {
    functions_over(n, "", "List<String>", &for_loop_body("x.length"))
}

/// The constructs whose compile cost per item is recorded: the functions above, and three of
/// the growth shapes, each item of which is a declaration of app code (a class with properties,
/// an `init` block and members, used from a function; a skippable composable calling another;
/// a lambda capturing a local).
fn constructs() -> Vec<Construct> {
    let construct = |name, generate, record| Construct {
        name,
        generate,
        record,
    };
    vec![
        // Lowered from 1_081_833 (−2.04 %; `count` now 2,700 instructions/item inside `lower`
        // 127,728) after `count-optimizer` task 7.3 compacted `LocalScan`/`Windows` and reused
        // scratch tables across bodies in `prism-mir::counts`.
        construct("statements", construct_statements, 1_059_764),
        construct("while-loop", construct_while_loop, 3_062_652),
        construct("range-loop", construct_range_loop, 3_326_433),
        construct("array-list-loop", construct_array_list_loop, 4_361_196),
        construct("list-loop", construct_list_loop, 5_445_630),
        construct("class-list-loop", construct_class_list_loop, 5_735_963),
        construct("string-list-loop", construct_string_list_loop, 5_669_758),
        construct("class-objects", class_objects, 6_049_106),
        construct("many-composables", many_composables, 2_485_594),
        // Lowered from 527_054 (−3.30 %; `lower` 90,268 -> 73,773) after rebasing onto
        // `shared-function-values` (`49c11b53`, `scan_runs` + unowning closures).
        construct("many-closures", many_closures, 509_670),
    ]
}

/// The environment variable naming the one construct a child process of
/// [`constructs_benchmark`] measures.
const CHILD_CONSTRUCT: &str = "PRISM_TIMING_CHILD_CONSTRUCT";
/// The prefix of a child's line giving a construct's cost per item, in instructions.
const PER_ITEM: &str = "per item: ";

/// The fewest instructions of each stage of the program of `construct` at `size`, over
/// [`CONSTRUCT_RUNS`] runs.
fn construct_costs(construct: &Construct, size: usize) -> [Option<u64>; 11] {
    let program = Generated {
        size,
        source: (construct.generate)(size),
    };
    let mut best = [None; 11];
    for _ in 0..CONSTRUCT_RUNS {
        let costs = compile(&program, true);
        for (best, cost) in best.iter_mut().zip(costs) {
            let instructions = cost.and_then(|cost| cost.instructions);
            *best = match (*best, instructions) {
                (Some(a), Some(b)) => Some(std::cmp::min(a, b)),
                (a, b) => a.or(b),
            };
        }
    }
    best
}

/// Measures `construct` in this process: prints what one item adds to each stage, and the
/// line [`PER_ITEM`] with its cost from `lex` to `clif`.
fn measure_construct(construct: &Construct) {
    let [small, large] = CONSTRUCT_SIZES.map(|size| construct_costs(construct, size));
    let items = (CONSTRUCT_SIZES[1] - CONSTRUCT_SIZES[0]) as f64;
    let mut line = format!("  {:<20}", construct.name);
    let mut total = 0.0;
    for (stage, name) in STAGES.iter().enumerate() {
        let (Some(small), Some(large)) = (small[stage], large[stage]) else {
            write!(line, " {:>9}", "-").unwrap();
            continue;
        };
        let per_item = (large as f64 - small as f64) / items;
        write!(line, " {:>9.0}", per_item).unwrap();
        if *name != "count" {
            total += per_item;
        }
    }
    println!("{}", line);
    println!("{}{:.0}", PER_ITEM, total);
}

/// Each construct of [`constructs`] measured in a child process of its own, as the growth
/// benchmark measures its shapes, against its record.
fn constructs_benchmark() {
    let filter: Option<Vec<String>> = std::env::var("PRISM_TIMING_SHAPES")
        .ok()
        .map(|names| names.split(',').map(str::to_string).collect());
    println!(
        "instructions one item adds to each stage (the difference of {} and {} items), and from \
         `lex` to `clif` against its record:",
        CONSTRUCT_SIZES[0], CONSTRUCT_SIZES[1]
    );
    let mut header = format!("  {:<20}", "construct");
    for stage in STAGES {
        write!(header, " {:>9}", stage).unwrap();
    }
    println!("{}", header);
    let mut misses = Vec::new();
    for construct in constructs() {
        if let Some(names) = &filter {
            if !names
                .iter()
                .any(|name| construct.name.contains(name.as_str()))
            {
                continue;
            }
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "constructs_compile_at_their_recorded_cost",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_CONSTRUCT, construct.name)
            .env_remove("PRISM_ASSERT_TIMING")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "measuring {} failed:\n{}{}",
            construct.name,
            stdout,
            String::from_utf8_lossy(&output.stderr)
        );
        let mut per_item = None;
        for line in stdout.lines() {
            if let Some(figure) = line.strip_prefix(PER_ITEM) {
                per_item = figure.parse::<f64>().ok();
            } else if line.starts_with("  ") {
                println!("{}", line);
            }
        }
        let per_item = per_item.unwrap_or_else(|| panic!("no cost of {}", construct.name));
        let change = (per_item - construct.record as f64) / construct.record.max(1) as f64;
        let verdict = if change > CONSTRUCT_TOLERANCE {
            ", HEAVIER: remove what the change added, or record the new cost with its reason"
        } else if change < -CONSTRUCT_TOLERANCE {
            ", LIGHTER: record the new cost"
        } else {
            ""
        };
        println!(
            "{}: {:.0} instructions an item, {:+.2} % of the recorded {} (within {:.0} %){}",
            construct.name,
            per_item,
            change * 100.0,
            construct.record,
            CONSTRUCT_TOLERANCE * 100.0,
            verdict
        );
        if !verdict.is_empty() && construct_records_apply() {
            misses.push(format!(
                "{} {:.0} for {}",
                construct.name, per_item, construct.record
            ));
        }
    }
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        assert!(
            misses.is_empty(),
            "constructs compile away from their records: {:?}",
            misses
        );
    }
}

/// compilation-and-abi: "A construct's compile cost is held to its record".
#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn constructs_compile_at_their_recorded_cost() {
    if !counts_instructions() {
        return;
    }
    let run = || match std::env::var(CHILD_CONSTRUCT) {
        Ok(name) => {
            let construct = constructs()
                .into_iter()
                .find(|construct| construct.name == name)
                .unwrap_or_else(|| panic!("no construct {}", name));
            println!();
            measure_construct(&construct);
        }
        Err(_) => constructs_benchmark(),
    };
    let _turn = one_benchmark_at_a_time();
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}
