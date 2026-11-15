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
//! alone), so that no shape is slowed by the heap an earlier one left. Each program is
//! compiled at least five times (fifteen for a shape whose growth is asserted on average), and
//! a small one more often within a time budget, keeping each stage's fastest time.
//!
//! It is ignored by default, since timings of a debug build or a busy machine vary. Run it with
//!
//! ```text
//! cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture
//! ```
//!
//! `PRISM_TIMING_SHAPES=<name>,<name>` runs only the shapes whose names contain one of the
//! names; `PRISM_TIMING_CRANELIFT=<name>=<value>,...` overrides Cranelift settings for the
//! `clif` column (`opt_level=speed`, `regalloc_algorithm=single_pass`). It reports each stage's time and the growth of the slowest stage
//! from one size to the next, skips the larger sizes of a shape once one size takes over 20 s,
//! and fails when any stage of at least 5 ms grows more than twice as fast as the size, or when
//! the `borrow` stage of a shape of [`LINEAR_BORROW`] grows on average faster than x4.6 per x4
//! (`n^1.1`), or one of [`LINEAR_BORROW_HEAVY`] faster than x4.8 per x4, or when a stage of at
//! least 5 ms of a shape of [`LINEAR_DEPTH`] grows on average faster than x2.5 per doubling of
//! the depth (`n^1.3`), or when the `lower` or `clif` stage of a shape of [`LINEAR_BACKEND`]
//! grows on average faster than x4.6 per x4, only when `PRISM_ASSERT_TIMING=1` is set.
//!
//! `instances_are_collected_in_linear_time` times the `inst` stage alone, warm, on the shapes of
//! [`LINEAR_INSTANCES`], and fails when one grows on average faster than x4.6 per x4 under
//! `PRISM_ASSERT_TIMING=1`.
//!
//! `packages_resolve_in_linear_time` times programs of several files, each a directory written
//! for the measure (D18 of `packages-and-imports`): the shapes of [`PACKAGE_SHAPES`], whose
//! resolution (listing, reading, outlining, indexing and looking names up), cold and warm from
//! the build cache's index entries, and whose whole check are held to near-linear growth under
//! `PRISM_ASSERT_TIMING=1`.

use cranelift_codegen::settings::{self, Configurable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, Module};
use std::fmt::Write;
use std::time::{Duration, Instant};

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
const LINEAR_DEPTH: [&str; 9] = [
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
/// The shapes whose backend stages are held to near-linear growth (`object-headers`): type
/// descriptors, drop glue and trace glue per constructed type, and one trace function over many
/// fields. Their `lower` and `clif` times may each grow at most `BACKEND_GROWTH` per x4 on
/// average from the smallest size to the largest.
const LINEAR_BACKEND: [&str; 2] = ["object-descriptors", "traced-fields"];
const BACKEND_GROWTH: f64 = 4.6;
/// The shapes whose front-end stages too are held to near-linear growth (`uniform-words`):
/// conversions to `Any`, type tests, casts and comparisons of words cost a constant in every
/// stage. Their `type`, `mir`, `borrow`, `lower` and `clif` times may each grow at most
/// `BACKEND_GROWTH` per x4 on average from the smallest size to the largest.
const LINEAR_STAGES: [&str; 3] = ["word-coercions", "class-objects", "class-members"];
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
         compose fun Reads(count: &State<Int>, name: &State<String>, items: &SnapshotStateList<Int>) {{\n{reads}\n}}\n\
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
            "compose fun Screen{i}(items: &State<List<Rc<Item>>>, item: &Item) {{\n\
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
        "compose fun Screen(wide: &Wide, tick: &State<Int>) {{\nval base = tick.value\n{}\nCount(n = {{ var t = 0\n{}\n{}\nt }})\n}}",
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

/// The toolkit modules a UI program imports (`ui-toolkit`), by the paths they had before the
/// library moved to Compose's packages: `import /prism/compose/ui` still names the files that
/// took the module over (D13 of `packages-and-imports`).
const TOOLKIT: [&str; 4] = [
    "prism/compose/ui",
    "prism/compose/foundation",
    "prism/compose/layout",
    "prism/compose/material3",
];

/// One composable calling `n` toolkit composables with modifier chains inside a `Column`
/// (D19 of `ui-toolkit`): texts with a padded, filling chain, and buttons with a size and a
/// click handler capturing nothing.
fn ui_calls(n: usize) -> String {
    let imports = join(TOOLKIT.len(), "\n", |i| format!("import /{}", TOOLKIT[i]));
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
    let imports = join(TOOLKIT.len(), "\n", |i| format!("import /{}", TOOLKIT[i]));
    let mut source = format!("{imports}\nimport /prism/collections\n");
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
    let mut body = String::from("    var xs = listOf(0)\n    var total = 0\n");
    for i in 0..n {
        match i % 4 {
            0 => writeln!(body, "    xs.add({i})").unwrap(),
            1 => writeln!(body, "    xs[0] += {i}").unwrap(),
            2 => writeln!(body, "    total += xs.size + xs[xs.size - 1]").unwrap(),
            _ => writeln!(body, "    if (xs.contains({i})) total += xs.indexOf({i})").unwrap(),
        }
    }
    format!("fun main() {{\n{body}    println(total)\n}}\n")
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

/// `n` loops over one list, each holding its borrow (D9 and D16 of `collections`).
fn list_loops(n: usize) -> String {
    let mut body = String::from("    var xs = listOf(1, 2, 3)\n    var total = 0\n");
    for i in 0..n {
        writeln!(
            body,
            "    for (x in xs) total += x + {i}\n    for (y in &mut xs) *y += 1"
        )
        .unwrap();
    }
    format!("fun main() {{\n{body}    println(total)\n}}\n")
}

/// Lists of `n` struct element types, each dropped, cloned and compared: `n` sets of list glue
/// (D15 of `collections`).
fn list_element_types(n: usize) -> String {
    let mut source = String::new();
    for i in 0..n {
        writeln!(source, "struct S{i} : Clone {{ val s: String }}").unwrap();
    }
    source.push_str("fun main() {\n    var same = true\n");
    for i in 0..n {
        writeln!(
            source,
            "    val l{i} = listOf(S{i}(\"a\".clone()))\n    same = same && l{i}.clone() == l{i}"
        )
        .unwrap();
    }
    source.push_str("    println(same)\n}\n");
    source
}

/// A list of lists nested `n` deep: glue `n` types deep.
fn nested_lists(n: usize) -> String {
    let value = (0..n).fold("1".to_string(), |inner, _| format!("listOf({inner})"));
    format!("fun main() {{\n    val xs = {value}\n    println(xs == xs.clone())\n}}\n")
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
        "import /prism/collections\nimport /prism/core\n\nfun main() {{\n    val xs = listOf(1, 2, 3)\n{}}}\n",
        join(n, "", |i| format!(
            "    println(xs.map {{ x -> x + {} }}.sumOf {{ x -> x }} + xs.size)\n",
            i
        )),
    )
}

/// A small workspace file of the shape of `library_imports_cost_per_file`: calls of `println`,
/// `listOf` and two helpers, which the default imports bring, and of a member.
fn library_file(i: usize) -> String {
    format!(
        "fun f{i}(): Int {{\n    val xs = listOf({i}, 2)\n    println(xs.size)\n    return xs.map {{ x -> x * 2 }}.count {{ x -> x > {i} }}\n}}\n"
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
         struct Item { var count: Int }\n\
         struct Bag { var items: List<Item> }\n\
         operator fun Bag.get(index: Int): &Item = &items[index]\n\
         operator mut fun Bag.get(index: Int): &mut Item = &mut items[index]\n\
         operator fun Bag.contains(count: Int): Bool = items.size > count\n\
         operator fun Bag.iterator(): Int = 0\n\
         operator fun Bag.hasNext(cursor: &Int): Bool = cursor < items.size\n\
         operator fun Bag.next(cursor: &mut Int): &Item {\n\
         \x20   val i: Int = cursor\n\
         \x20   *cursor = i + 1\n\
         \x20   return &items[i]\n\
         }\n\
         struct Grid { val columns: Int, var cells: List<Int> }\n\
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
         \x20   var b = Bag(listOf(Item(1)))\n\
         \x20   var g = Grid(2, listOf(0, 0))\n\
         \x20   println(f0(V(1, 2), &mut b, &mut g, &Id(1, \"a\"), &Id(1, \"b\")))\n\
         }\n",
    );
    source
}

/// `n` structs, each with a drop and a clone hook (D17 of `drop-and-clone-hooks`), each
/// dropped, cloned, held in a list and in a field of another struct, and matched by a borrowing
/// pattern: the hook declaration checks, the take-apart check and glue calling hooks.
fn drop_hooks(n: usize) -> String {
    let mut source = String::from("import /prism/collections\nimport /prism/core\n");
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
             \x20   val xs = listOf(b.clone())\n\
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
        "import /prism/collections\nimport /prism/core\n\
         fun sum(vararg xs: Int, scale: Int = 1): Int = xs.size * scale\n\
         fun <T> bag(vararg xs: T, last: T): List<T> {\n\
         \x20   var list = xs\n\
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
    let mut source = String::from("import /prism/collections\nimport /prism/core\n");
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
        "import /prism/collections\nimport /prism/core\n\
         struct Bag { var items: List<Int>, var name: String, var count: Int }\n\
         fun first(b: &Bag): &Int = &b.items[0]\n",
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
    source.push_str("fun main() { f0(Bag(listOf(1), \"a\", 0), Bag(listOf(1), \"b\", 0)) }\n");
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
        String::from("@file:Suppress(\"unused\")\nstruct Counter { var count: Int }\n");
    for i in 0..n {
        writeln!(
            source,
            "private const val K{i} = {i} * 2 + 1\n\
             @OptIn(Experimental{i}::class)\n\
             @Suppress(\"UNUSED_PARAMETER\", \"unused\")\n\
             @Composable fun C{i}(on: Boolean, @Suppress(\"x\") content: @Composable () -> Unit) {{ if (on) {{ content() }} }}\n\
             fun f{i}(xs: &mut List<Int>, c: &Counter): Int {{\n    var n = K{i}\n    n++\n    --n\n    \
             c.count++\n    xs[0]--\n    val a = n++\n    return a + ++n + xs[n - n]++\n}}"
        )
        .unwrap();
    }
    writeln!(
        source,
        "fun main() {{ var xs = listOf(1); val c = Counter(0); println(f{}(&mut xs, c)) }}",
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
    let mut source =
        String::from("import /prism/collections\nimport /prism/core\nstruct T { val id: Int }\n");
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
        shape("moves-and-drops", true, SIZES, moves_and_drops),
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
        shape("nested-receivers", true, CALL_DEPTHS, nested_receivers),
        shape("object-descriptors", true, SIZES, object_descriptors),
        shape("traced-fields", true, SIZES, traced_fields),
        shape("word-coercions", true, SIZES, word_coercions),
        shape("kotlin-spellings", true, SIZES, kotlin_spellings),
        shape("overload-sets", true, SIZES, overload_sets),
        shape("overload-lambdas", true, SIZES, overload_lambdas),
        shape("overload-widths", true, WIDTHS, overload_widths),
    ]
}

const STAGES: [&str; 10] = [
    "lex", "parse", "abi", "type", "mir", "borrow", "compose", "inst", "lower", "clif",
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

/// The ABIs of the toolkit modules, extracted once per process.
fn toolkit_abis() -> &'static [prism_abi::FileAbi] {
    static ABIS: std::sync::OnceLock<Vec<prism_abi::FileAbi>> = std::sync::OnceLock::new();
    ABIS.get_or_init(|| {
        let files: Vec<&str> = TOOLKIT
            .iter()
            .flat_map(|module| prism_library::legacy_module(module).expect("a former module"))
            .copied()
            .collect();
        prism_cli::library_abis(&files).unwrap_or_else(|error| panic!("{}", error.render()))
    })
}

/// Runs `f`, returning its result and how long it took.
fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let result = f();
    (result, start.elapsed())
}

/// The time of each stage of `program`, `None` for the stages it does not reach.
fn compile(program: &Generated, compiled: bool) -> [Option<Duration>; 10] {
    let mut times = [None; 10];
    let source = program.source.as_str();
    let (tokens, time) = timed(|| prism_lexer::Lexer::new(source).tokenize_all());
    times[0] = Some(time);
    let (file, time) = timed(|| prism_parser::Parser::new(tokens).parse_source_file());
    times[1] = Some(time);
    let file = file.unwrap_or_else(|error| panic!("parse error: {:?}", error));
    let (abi, time) = timed(|| prism_abi::FileAbi::extract(&file, "bench", &|_| None));
    times[2] = Some(time);
    abi.unwrap_or_else(|error| panic!("ABI error: {:?}", error));
    let package = file.package.as_ref().map(|p| p.package_string());
    let ((tree, errors), time) = timed(|| {
        let mut checker =
            prism_typechecker::TypeChecker::new(package, "bench").with_library_imports();
        // A UI program sees the toolkit modules' ABIs, which a cached build loads.
        if source.contains("import /prism/compose/") {
            for abi in toolkit_abis() {
                checker.ingest_file_abi(abi);
            }
        }
        let tree = checker.check_module(&file);
        (tree, checker.errors)
    });
    times[3] = Some(time);
    assert!(errors.is_empty(), "type errors: {:?}", errors);
    let (mir, time) = timed(|| prism_mir::lower_file(&tree));
    times[4] = Some(time);
    let (elaborated, time) = timed(|| prism_borrowck::check_file(&mir));
    times[5] = Some(time);
    let elaborated = elaborated.unwrap_or_else(|errors| panic!("borrow errors: {:?}", errors));
    let (composed, time) = timed(|| prism_cli::compose_file(elaborated));
    times[6] = Some(time);
    if !compiled {
        return times;
    }
    let files = [composed];
    let (instances, time) = timed(|| {
        let instances = prism_codegen::collect_instances(&[&files[0]])
            .unwrap_or_else(|errors| panic!("instances rejected: {:?}", errors));
        prism_codegen::check_instances(&instances)
            .unwrap_or_else(|errors| panic!("unsupported instances: {:?}", errors));
        instances
    });
    times[7] = Some(time);
    let mut module = JITModule::new(JITBuilder::with_isa(isa(&[]), default_libcall_names()));
    // The ISA the backend compiles large functions with (`prism_codegen::isa::is_large`).
    let large = isa(&[("regalloc_algorithm", "single_pass")]);
    let (units, time) = timed(|| {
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
    times[8] = Some(time);
    let ((), time) = timed(|| {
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
    times[9] = Some(time);
    times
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

/// The fastest time of each stage over at least `min_runs` runs, more while they take less
/// than [`RUN_BUDGET`] in all (at most [`MAX_RUNS`]), or of one run when it takes over a
/// second. The smallest size of a shape is the denominator of every growth factor and takes a
/// few milliseconds, so a single interrupted or frequency-scaled run of it would skew the
/// growth most: it gets the most runs, for little time.
fn best_of(program: &Generated, compiled: bool, min_runs: usize) -> [Option<Duration>; 10] {
    let start = Instant::now();
    let mut best = compile(program, compiled);
    let total: Duration = best.iter().flatten().sum();
    if total < Duration::from_secs(1) {
        let mut runs = 1;
        while runs < min_runs || (runs < MAX_RUNS && start.elapsed() < RUN_BUDGET) {
            let times = compile(program, compiled);
            for (best, time) in best.iter_mut().zip(times) {
                *best = best.zip(time).map(|(a, b)| a.min(b));
            }
            runs += 1;
        }
    }
    best
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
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
    println!("compile time of each stage in ms, {} build:", build);
    let mut header = format!("  {:<28}", "program");
    for stage in STAGES {
        write!(header, " {:>9}", stage).unwrap();
    }
    println!("{}   growth", header);
    let mut too_fast_growth = Vec::new();
    for shape in shapes() {
        if let Some(names) = &filter {
            if !names.iter().any(|name| shape.name.contains(name.as_str())) {
                continue;
            }
        }
        too_fast_growth.extend(measure_in_child(shape.name));
    }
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
/// The prefix of a child's lines that report a growth too fast.
const TOO_FAST: &str = "too fast: ";

/// Measures the shape `name` in a child process running this benchmark for it alone,
/// forwarding its table lines, and returns the growths it found too fast. Each shape starts
/// from a fresh process, so its times depend neither on the heap the shapes measured before it
/// left nor on which shapes a `PRISM_TIMING_SHAPES` filter keeps.
fn measure_in_child(name: &str) -> Vec<String> {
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
    let mut too_fast = Vec::new();
    for line in stdout.lines() {
        if let Some(growth) = line.strip_prefix(TOO_FAST) {
            too_fast.push(growth.to_string());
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
    too_fast
}

/// Measures `shape` in this process, printing its table lines, and returns the growths it
/// finds too fast.
fn measure_shape(shape: &Shape) -> Vec<String> {
    let mut too_fast_growth = Vec::new();
    let mut previous: Option<(usize, [Option<Duration>; 10])> = None;
    // The size and `borrow` time of each program.
    let mut borrow_times: Vec<(usize, Duration)> = Vec::new();
    // The size and stage times of each program.
    let mut all_times: Vec<(usize, [Option<Duration>; 10])> = Vec::new();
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
        let times = best_of(&program, shape.compiled, min_runs);
        let mut line = format!("  {:<28}", format!("{}-{}", shape.name, size));
        for time in times {
            match time {
                Some(time) => write!(line, " {:>9.1}", milliseconds(time)).unwrap(),
                None => write!(line, " {:>9}", "-").unwrap(),
            }
        }
        if let Some((previous_size, previous_times)) = previous {
            let size_factor = program.size as f64 / previous_size as f64;
            // The growth of the stage that grew the most, among those taking at least 5 ms.
            let worst = STAGES
                .iter()
                .zip(times.iter().zip(previous_times))
                .filter_map(|(stage, (time, previous))| {
                    let (time, previous) = (time.as_ref()?, previous?);
                    (milliseconds(*time) >= 5.0)
                        .then(|| (stage, time.as_secs_f64() / previous.as_secs_f64()))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((stage, factor)) = worst {
                write!(line, "   {} x{:.1} for x{:.1}", stage, factor, size_factor).unwrap();
                if factor > 2.0 * size_factor {
                    too_fast_growth.push(format!("{}-{} ({})", shape.name, size, stage));
                }
            }
        }
        println!("{}", line);
        borrow_times.extend(times[5].map(|time| (program.size, time)));
        all_times.push((program.size, times));
        let total: Duration = times.iter().flatten().sum();
        previous = Some((program.size, times));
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
    if let (Some(bound), [(first_size, first), .., (last_size, last)]) = (bound, &borrow_times[..])
    {
        // The average growth per x4 of the size: the geometric mean of each step's.
        let steps = (*last_size as f64 / *first_size as f64).log(4.0);
        let growth = (last.as_secs_f64() / first.as_secs_f64()).powf(1.0 / steps);
        println!(
            "  {:<28} borrow x{:.2} per x4 on average",
            shape.name, growth
        );
        if growth > bound && milliseconds(*last) >= 5.0 {
            too_fast_growth.push(format!("{} (borrow x{:.2} per x4)", shape.name, growth));
        }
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
        (linear_stages.is_empty(), &all_times[..])
    {
        // The average growth per x4 of the size of each of these stages.
        let steps = (*last_size as f64 / *first_size as f64).log(4.0);
        for &index in linear_stages {
            let (Some(first), Some(last)) = (first[index], last[index]) else {
                continue;
            };
            let growth = (last.as_secs_f64() / first.as_secs_f64()).powf(1.0 / steps);
            println!(
                "  {:<28} {} x{:.2} per x4 on average",
                shape.name, STAGES[index], growth
            );
            if growth > BACKEND_GROWTH && milliseconds(last) >= 5.0 {
                too_fast_growth.push(format!(
                    "{} ({} x{:.2} per x4)",
                    shape.name, STAGES[index], growth
                ));
            }
        }
    }
    if let (true, [(first_size, first), .., (last_size, last)]) =
        (LINEAR_DEPTH.contains(&shape.name), &all_times[..])
    {
        // The average growth per doubling of the depth of each stage: the geometric mean
        // of each step's.
        let steps = (*last_size as f64 / *first_size as f64).log2();
        for (stage, (first, last)) in STAGES.iter().zip(first.iter().zip(last)) {
            let (Some(first), Some(last)) = (first, last) else {
                continue;
            };
            let growth = (last.as_secs_f64() / first.as_secs_f64()).powf(1.0 / steps);
            if milliseconds(*last) >= 5.0 {
                println!(
                    "  {:<28} {} x{:.2} per x2 on average",
                    shape.name, stage, growth
                );
                if growth > DEPTH_GROWTH {
                    too_fast_growth
                        .push(format!("{} ({} x{:.2} per x2)", shape.name, stage, growth));
                }
            }
        }
    }
    too_fast_growth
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
            for growth in measure_shape(&shape) {
                println!("{}{}", TOO_FAST, growth);
            }
        }
        Err(_) => run_benchmark(),
    };
    // The stack of `prism`'s main thread, which the recursive passes run on.
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

/// D12 and D18 of `packages-and-imports` (D14 of `explicit-library` before the default
/// imports): Phase 2 of `n` small workspace files, each calling `println`, `listOf`, two
/// helpers and a member with no import, as the driver checks them: each checker is given, of
/// the library files of the default packages, the declarations of the names its file
/// mentions. The time per file must stay flat as `n` grows (at 4,096 files within x1.2 of 256
/// files', under `PRISM_ASSERT_TIMING=1`): a file pays for the names it mentions, never for
/// the rest of the library. Beside it, the time per file of the members alone (a file calling
/// members only, given the two member files' declarations of those names).
fn library_imports_benchmark() {
    // The files of the default packages, as a program reaching them sees them.
    let defaults = prism_cli::library_abis(&[
        "kotlin/Primitives",
        "kotlin/collections/Collections",
        "kotlin/collections/List",
        "kotlin/io/Console",
    ])
    .unwrap_or_else(|error| panic!("{}", error.render()));
    // What the resolver gives a file's checker: per library file, the names of the file's
    // mentions that it declares.
    type Resolved = (prism_ast::SourceFile, Vec<(usize, Vec<String>)>);
    let candidates = |source: &str| -> Resolved {
        let outlined = prism_parser::parse_source_with_outline(source).unwrap();
        let reached = defaults
            .iter()
            .enumerate()
            .filter_map(|(index, abi)| {
                let names: Vec<String> = outlined
                    .mentions
                    .iter()
                    .filter(|name| abi.symbols_named(name).next().is_some())
                    .cloned()
                    .collect();
                (!names.is_empty()).then_some((index, names))
            })
            .collect();
        (outlined.file, reached)
    };
    println!(
        "  {:<12} {:>14} {:>14} {:>18}",
        "files", "defaults ms", "us per file", "members only us"
    );
    let mut per_file = Vec::new();
    for files in [256, 1024, 4096] {
        let parsed: Vec<_> = (0..files).map(|i| candidates(&library_file(i))).collect();
        let members_only: Vec<_> = (0..files)
            .map(|i| {
                candidates(&format!(
                    "fun f{i}(xs: &List<Int>): Int = xs.size + {i}.toString().length\n"
                ))
            })
            .collect();
        let check_all = |files: &[Resolved]| {
            let start = Instant::now();
            for (i, (file, reached)) in files.iter().enumerate() {
                let mut checker = prism_typechecker::TypeChecker::new(None, format!("f{}", i));
                for (index, names) in reached {
                    let names: Vec<(&str, &str)> = names
                        .iter()
                        .map(|name| (name.as_str(), name.as_str()))
                        .collect();
                    checker.ingest_candidates(
                        prism_typechecker::ImportLevel::Default,
                        &defaults[*index],
                        &names,
                    );
                }
                checker.check_module(file);
                assert!(checker.errors.is_empty(), "{:?}", checker.errors);
            }
            start.elapsed()
        };
        let with_imports = (0..5).map(|_| check_all(&parsed)).min().unwrap();
        let alone = (0..5).map(|_| check_all(&members_only)).min().unwrap();
        let micros = with_imports.as_secs_f64() * 1e6 / files as f64;
        println!(
            "  {:<12} {:>14.1} {:>14.2} {:>18.2}",
            files,
            milliseconds(with_imports),
            micros,
            alone.as_secs_f64() * 1e6 / files as f64
        );
        per_file.push(micros);
    }
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        let (first, last) = (per_file[0], per_file[per_file.len() - 1]);
        assert!(
            last <= 1.2 * first,
            "the cost of default imports per file grows: {:.2} us at 256 files, {:.2} us at 4096",
            first,
            last
        );
    }
}

#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn library_imports_cost_per_file() {
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(library_imports_benchmark)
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
    println!("instance collection in us, warm, best of 20 runs:");
    let mut too_fast_growth = Vec::new();
    for (name, generate) in LINEAR_INSTANCES {
        let mut times = Vec::new();
        for size in SIZES {
            let file = composed_file(&generate(*size));
            let collect = || {
                let start = Instant::now();
                let instances = prism_codegen::collect_instances(&[&file])
                    .unwrap_or_else(|errors| panic!("instances rejected: {:?}", errors));
                prism_codegen::check_instances(&instances)
                    .unwrap_or_else(|errors| panic!("unsupported instances: {:?}", errors));
                start.elapsed()
            };
            collect();
            let best = (0..20).map(|_| collect()).min().unwrap();
            println!(
                "  {:<28} {:>10.1}",
                format!("{}-{}", name, size),
                best.as_secs_f64() * 1e6
            );
            times.push((*size, best));
        }
        let ((first_size, first), (last_size, last)) = (times[0], times[times.len() - 1]);
        let steps = (last_size as f64 / first_size as f64).log(4.0);
        let growth = (last.as_secs_f64() / first.as_secs_f64()).powf(1.0 / steps);
        println!("  {:<28} inst x{:.2} per x4 on average", name, growth);
        if growth > INSTANCE_GROWTH {
            too_fast_growth.push(format!("{} (inst x{:.2} per x4)", name, growth));
        }
    }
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
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(instance_benchmark)
        .unwrap()
        .join()
        .unwrap();
}

// --- Programs of several files (D18 of `packages-and-imports`)

/// A program of several files: each file by its path under the workspace root, and the entry.
struct GeneratedWorkspace {
    files: Vec<(String, String)>,
    entry: &'static str,
    /// The number of workspace files the program reaches, when the shape fixes it.
    reached: Option<usize>,
}

/// `package-files`: a package of `n` files, each declaring four functions, and an entry file
/// of the package that calls one function of eight of them. The program reaches nine files
/// whatever `n` is; the others are listed, read and outlined for the package's index.
fn package_files(n: usize) -> GeneratedWorkspace {
    let mut files: Vec<(String, String)> = (0..n)
        .map(|i| {
            (
                format!("app/file{i}.prism"),
                format!(
                    "package app\n\n{}",
                    join(4, "", |k| format!(
                        "package fun f{i}_{k}(x: Int): Int {{\n    val y = x + {k}\n    return y * 2\n}}\n"
                    ))
                ),
            )
        })
        .collect();
    let step = n / 8;
    files.push((
        "app/main.prism".to_string(),
        format!(
            "package app\n\nfun main() {{\n    var total = 0\n{}}}\n",
            join(8, "", |j| format!(
                "    total += f{}_{}(total)\n",
                j * step,
                j % 4
            ))
        ),
    ));
    GeneratedWorkspace {
        files,
        entry: "app/main.prism",
        reached: Some(9),
    }
}

/// `mentioned-names`: an entry file that mentions `n` distinct names, declared four per file
/// across its own package and two star-imported packages. Every file is reached: the shape
/// measures the lookups, the candidate lists, the ingestion by level and the keys.
fn mentioned_names(n: usize) -> GeneratedWorkspace {
    let packages = ["app", "one", "two"];
    let mut files: Vec<(String, String)> = (0..n / 4)
        .map(|i| {
            let package = packages[i % 3];
            let visibility = if package == "app" {
                "package"
            } else {
                "public"
            };
            (
                format!("{package}/file{i}.prism"),
                format!(
                    "package {package}\n\n{}",
                    join(4, "", |k| format!(
                        "{visibility} fun f{i}_{k}(x: Int): Int = x + {k}\n"
                    ))
                ),
            )
        })
        .collect();
    files.push((
        "app/main.prism".to_string(),
        format!(
            "package app\n\nimport one.*\nimport two.*\n\nfun main() {{\n    var total = 0\n{}}}\n",
            join(n, "", |m| format!(
                "    total += f{}_{}(total)\n",
                m / 4,
                m % 4
            ))
        ),
    ));
    GeneratedWorkspace {
        files,
        entry: "app/main.prism",
        reached: Some(n / 4 + 1),
    }
}

/// `star-imports`: a file with `n / 16` star imports of small packages, each one file of
/// sixteen functions, and 256 mentions spread over them. Each mention is looked up in every
/// star-imported package, so the cost per mention is linear in the number of star imports.
fn star_imports(n: usize) -> GeneratedWorkspace {
    let packages = n / 16;
    let mut files: Vec<(String, String)> = (0..packages)
        .map(|p| {
            (
                format!("p{p}/names.prism"),
                format!(
                    "package p{p}\n\n{}",
                    join(16, "", |k| format!(
                        "public fun g{p}_{k}(x: Int): Int = x + {k}\n"
                    ))
                ),
            )
        })
        .collect();
    files.push((
        "app/main.prism".to_string(),
        format!(
            "package app\n\n{}\nfun main() {{\n    var total = 0\n{}}}\n",
            join(packages, "", |p| format!("import p{p}.*\n")),
            join(256, "", |m| format!(
                "    total += g{}_{}(total)\n",
                m % packages,
                (m / packages) % 16
            ))
        ),
    ));
    GeneratedWorkspace {
        files,
        entry: "app/main.prism",
        reached: None,
    }
}

/// A shape of several files' generator: its program at a size.
type WorkspaceGenerator = fn(usize) -> GeneratedWorkspace;

/// The shapes of several files, each held to near-linear growth of its resolution, cold and
/// warm, and of its whole check: at most `PACKAGE_GROWTH` per x4 on average from the smallest
/// size to the largest, for a time of at least 5 ms at the largest.
const PACKAGE_SHAPES: [(&str, WorkspaceGenerator); 3] = [
    ("package-files", package_files),
    ("mentioned-names", mentioned_names),
    ("star-imports", star_imports),
];
const PACKAGE_GROWTH: f64 = 4.6;

fn package_benchmark() {
    let filter: Option<Vec<String>> = std::env::var("PRISM_TIMING_SHAPES")
        .ok()
        .map(|names| names.split(',').map(str::to_string).collect());
    let base = std::env::temp_dir().join(format!("prism_package_timing_{}", std::process::id()));
    println!(
        "  {:<22} {:>6} {:>8} {:>14} {:>14} {:>10} {:>10}",
        "shape", "files", "reached", "resolve cold", "resolve warm", "outlined", "check"
    );
    let mut too_fast_growth = Vec::new();
    for (name, generate) in PACKAGE_SHAPES {
        if filter
            .as_ref()
            .is_some_and(|names| !names.iter().any(|wanted| name.contains(wanted.as_str())))
        {
            continue;
        }
        // The times of each size: resolution cold, resolution warm, the whole check.
        let mut times: Vec<[Duration; 3]> = Vec::new();
        for size in SIZES {
            let workspace = generate(*size);
            let root = base.join(format!("{}-{}", name, size));
            for (path, source) in &workspace.files {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, source).unwrap();
            }
            let entry = root.join(workspace.entry);
            let cache = prism_cli::cache::BuildCache::open(
                root.join(".cache"),
                prism_abi::ContentHash::of(b"the benchmark's compiler"),
            );
            // One resolution of the program, as a new process does it: every file read, the
            // reached ones parsed and the others outlined, from their tokens or from the
            // index entries of `cache`.
            let resolve = |cache: Option<&prism_cli::cache::BuildCache>| {
                let mut store = prism_resolver::SourceStore::new();
                let start = Instant::now();
                let graph = prism_resolver::DependencyGraph::from_entries_cached(
                    &[&entry],
                    &mut store,
                    prism_library::Library::bundled(),
                    cache.map(|cache| cache as &dyn prism_resolver::OutlineCache),
                )
                .unwrap_or_else(|error| panic!("{:?}", error));
                let time = start.elapsed();
                let reached = graph
                    .nodes
                    .values()
                    .filter(|node| !node.is_library())
                    .count();
                (time, reached, store.outlines())
            };
            let (_, reached, outlined) = resolve(None);
            if let Some(expected) = workspace.reached {
                assert_eq!(reached, expected, "{}-{} reaches other files", name, size);
            }
            let cold = (0..5).map(|_| resolve(None).0).min().unwrap();
            // The first resolution with the cache writes the index entries.
            resolve(Some(&cache));
            let (_, _, warm_outlined) = resolve(Some(&cache));
            // A package of one small file is outlined directly, an entry costing more to read
            // than the file to lex: the packages of `star-imports` have no entry.
            let lexed_warm = if name == "star-imports" { outlined } else { 0 };
            assert_eq!(
                warm_outlined, lexed_warm,
                "{}-{}: what a warm index lexes",
                name, size
            );
            let warm = (0..5).map(|_| resolve(Some(&cache)).0).min().unwrap();
            let check = (0..3)
                .map(|_| {
                    let start = Instant::now();
                    prism_cli::check_path_with(&entry, &prism_cli::CheckOptions::default())
                        .unwrap_or_else(|error| panic!("{}", error.render()));
                    start.elapsed()
                })
                .min()
                .unwrap();
            println!(
                "  {:<22} {:>6} {:>8} {:>11.3} ms {:>11.3} ms {:>10} {:>7.1} ms",
                format!("{}-{}", name, size),
                workspace.files.len(),
                reached,
                milliseconds(cold),
                milliseconds(warm),
                outlined,
                milliseconds(check)
            );
            times.push([cold, warm, check]);
            std::fs::remove_dir_all(&root).ok();
        }
        let steps = (SIZES[SIZES.len() - 1] as f64 / SIZES[0] as f64).log(4.0);
        for (stage, label) in ["resolve cold", "resolve warm", "check"].iter().enumerate() {
            let (first, last) = (times[0][stage], times[times.len() - 1][stage]);
            let growth = (last.as_secs_f64() / first.as_secs_f64()).powf(1.0 / steps);
            println!("  {:<22} {} x{:.2} per x4 on average", name, label, growth);
            if growth > PACKAGE_GROWTH && last >= Duration::from_millis(5) {
                too_fast_growth.push(format!("{} ({} x{:.2} per x4)", name, label, growth));
            }
        }
    }
    std::fs::remove_dir_all(&base).ok();
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        assert!(
            too_fast_growth.is_empty(),
            "resolution grows super-linearly for {:?}",
            too_fast_growth
        );
    }
}

#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn packages_resolve_in_linear_time() {
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(package_benchmark)
        .unwrap()
        .join()
        .unwrap();
}

/// D5 of `packages-and-imports`: what a process pays for the library's package indexes, which
/// are built from the embedded sources on the first reference to each package. Reported for
/// the default packages, which every program references, and for every package of the
/// library, best of 200 builds each; a library that is not the bundled one is not memoized,
/// so each build outlines its files again.
fn library_index_benchmark() {
    let library = prism_library::Library::with_modules(Vec::new());
    assert!(!library.is_bundled());
    let every: std::collections::BTreeSet<Vec<String>> = library
        .modules()
        .iter()
        .filter_map(|module| module.path.rsplit_once('/'))
        .map(|(directory, _)| directory.split('/').map(str::to_string).collect())
        .collect();
    let defaults: Vec<Vec<String>> = prism_library::DEFAULT_PACKAGES
        .iter()
        .map(|package| package.split('.').map(str::to_string).collect())
        .collect();
    let build = |packages: &[Vec<String>]| {
        let start = Instant::now();
        let mut files = 0;
        for package in packages {
            let index = prism_resolver::library_package_index(&library, package)
                .unwrap_or_else(|error| panic!("{:?}", error));
            files += index.map_or(0, |index| index.files.len());
        }
        (start.elapsed(), files)
    };
    let every: Vec<Vec<String>> = every.into_iter().collect();
    for (label, packages) in [
        ("the default packages", &defaults),
        ("every package", &every),
    ] {
        let (_, files) = build(packages);
        let best = (0..200).map(|_| build(packages).0).min().unwrap();
        println!(
            "the library's index, {}: {} packages asked, {} files outlined, {:.3} ms",
            label,
            packages.len(),
            files,
            milliseconds(best)
        );
    }
}

#[test]
#[ignore = "a benchmark: run it with --ignored --nocapture"]
fn library_index_cost() {
    library_index_benchmark();
}
