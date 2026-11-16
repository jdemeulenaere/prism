//! `prism run`, `prism dump-clif` and `prism dump-layout` on the binary: the scenarios of the `execution`,
//! `code-generation` and `compilation-and-abi` specs that look at the command line, timings or
//! generated code rather than at a program's output alone (which the executable fixtures cover).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn temporary_directory(test_name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("prism_run_{}_{}", test_name, nanos));
    fs::create_dir_all(&path).unwrap();
    path
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// Runs `prism` with a build cache shared by these tests in the temporary directory, so that they
/// exercise the cache without touching the user's (`cache_tests.rs` tests the cache itself).
fn prism(arguments: &[&str], directory: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_prism"))
        .env(
            "PRISM_CACHE",
            std::env::temp_dir().join("prism_run_cli_build_cache"),
        )
        .args(arguments)
        .current_dir(directory)
        .output()
        .expect("failed to run prism")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

/// A workspace whose `main.prism` holds `source`.
fn single_file(test_name: &str, source: &str) -> PathBuf {
    let directory = temporary_directory(test_name);
    write(&directory.join("main.prism"), source);
    directory
}

/// A workspace with `lib/math.prism` holding `math` and `app/main.prism` importing it.
fn two_files(test_name: &str, math: &str, main: &str) -> PathBuf {
    let directory = temporary_directory(test_name);
    write(
        &directory.join("lib/math.prism"),
        &format!("package lib\n{}", math),
    );
    write(
        &directory.join("app/main.prism"),
        &format!("package app\nimport /lib/math\n{}", main),
    );
    directory
}

/// The IR of function `symbol` in the `prism dump-clif` output `dump`.
/// `ir` without the instructions of its shadow frame (D2 of `error-unwinding`): the loads and
/// stores of the shadow head, and every instruction that addresses the frame's slot, so that a
/// test of what a body computes is not about what it records.
fn without_shadow_frame(ir: &str) -> String {
    let value = |line: &str| line.trim().split(" = ").next().unwrap_or("").to_string();
    let Some(head) = ir
        .lines()
        .find(|line| line.contains("symbol %\"prism_rt_shadow_head\""))
        .map(value)
    else {
        return ir.to_string();
    };
    let heads: Vec<String> = ir
        .lines()
        .filter(|line| line.trim().ends_with(&format!("symbol_value.i64 {}", head)))
        .map(value)
        .collect();
    // The frame's slot: the one whose address is stored to the head.
    let frame = ir.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("store notrap aligned ")?;
        let (stored, address) = rest.split_once(", ")?;
        heads
            .iter()
            .any(|head| head == address)
            .then(|| stored.to_string())
    });
    let slot = frame.and_then(|frame| {
        ir.lines().find_map(|line| {
            let rest = line
                .trim()
                .strip_prefix(&format!("{} = stack_addr.i64 ", frame))?;
            Some(rest.split('+').next().unwrap_or(rest).to_string())
        })
    });
    let addresses: Vec<String> = match &slot {
        Some(slot) => ir
            .lines()
            .filter(|line| {
                let line = line.trim();
                line.ends_with(&format!("stack_addr.i64 {}", slot))
                    || line.contains(&format!("stack_addr.i64 {}+", slot))
            })
            .map(value)
            .collect(),
        None => Vec::new(),
    };
    let mentions = |line: &str, values: &[String]| {
        line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| values.iter().any(|value| value == word))
    };
    ir.lines()
        .filter(|line| {
            let trimmed = line.trim();
            !(trimmed.contains("prism_rt_shadow_head")
                || trimmed.contains("#shadow")
                || mentions(trimmed, &heads)
                || mentions(trimmed, &addresses))
        })
        .map(|line| format!("{}\n", line))
        .collect()
}

fn function_ir<'a>(dump: &'a str, symbol: &str) -> &'a str {
    let header = format!("function {}\n", symbol);
    let start = dump
        .find(&header)
        .unwrap_or_else(|| panic!("no {} in\n{}", symbol, dump));
    let rest = &dump[start + header.len()..];
    let end = rest.find("\n}\n").map(|end| end + 3).unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn arguments_after_the_separator() {
    let directory = single_file(
        "arguments",
        "import /prism/core\nfun main() { println(1) }\n",
    );
    let output = prism(&["run", "main.prism", "--", "--timings", "x"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "1\n");
    assert_eq!(stderr(&output), "");
}

#[test]
fn reporting_timings() {
    let directory = single_file("timings", "import /prism/core\nfun main() { println(1) }\n");
    let output = prism(&["run", "--timings", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "1\n");
    let lines: Vec<String> = stderr(&output).lines().map(str::to_string).collect();
    // The resolution's time is part of the front end's.
    let stages = [
        "resolve",
        "front end",
        "code generation",
        "linking",
        "total to main",
    ];
    assert_eq!(lines.len(), stages.len(), "{:?}", lines);
    for (line, stage) in lines.iter().zip(stages) {
        let value = line
            .strip_prefix(&format!("timing: {} ", stage))
            .and_then(|rest| rest.strip_suffix(" ms"))
            .unwrap_or_else(|| panic!("unexpected timing line {:?}", line));
        let milliseconds: f64 = value.parse().unwrap();
        assert!(milliseconds >= 0.0);
    }
}

/// execution: "Cache options before the file".
#[test]
fn cache_options_before_the_file() {
    let directory = single_file(
        "cache_options",
        "import /prism/core\nfun main() { println(1) }\n",
    );
    let output = prism(
        &["run", "--no-cache", "--explain-cache", "main.prism"],
        &directory,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "1\n");
    let stderr = stderr(&output);
    assert!(
        stderr.lines().any(|line| line == "Cache: off"),
        "{}",
        stderr
    );
    assert!(
        stderr.lines().any(|line| line == "  checked main.prism"),
        "{}",
        stderr
    );
}

#[test]
fn usage_errors_exit_with_status_1() {
    let directory = single_file("usage", "import /prism/core\nfun main() { println(1) }\n");
    for arguments in [
        &["run"][..],
        &["run", "--timings"],
        &["run", "--fast", "main.prism"],
        &["run", "main.prism", "extra"],
        &["dump-clif"],
        &["dump-layout"],
    ] {
        let output = prism(arguments, &directory);
        assert_eq!(output.status.code(), Some(1), "{:?}", arguments);
        assert_eq!(stdout(&output), "", "{:?}", arguments);
    }
}

#[test]
fn dumping_a_file_s_ir() {
    let directory = single_file(
        "dump_twice",
        "import /prism/core\nval LIMIT: Int = 10\nfun twice(n: Int): Int = n * 2\nfun main() { println(twice(LIMIT)) }\n",
    );
    let first = prism(&["dump-clif", "main.prism"], &directory);
    let second = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(first.status.code(), Some(0), "{}", stderr(&first));
    assert_eq!(second.status.code(), Some(0));
    assert!(!stdout(&first).is_empty());
    assert_eq!(stdout(&first), stdout(&second));
    assert_eq!(stderr(&first), "");
}

/// standard-library: "State declarations are imported" (`state-handles`, `explicit-library`):
/// the ABI writes the handle type of an exported signature by name.
#[test]
fn state_declarations_are_imported() {
    let directory = single_file(
        "state_abi",
        "import /prism/compose/runtime/effects\nimport /prism/compose/runtime/remember\nimport /prism/compose/runtime/state\ncompose fun Counter() { val count = remember { mutableStateOf(0) }; SideEffect { } }\npublic fun counter(): MutableState<Int> = mutableStateOf(0)\n",
    );
    let output = prism(&["abi", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("  public fun counter(): MutableState<Int>\n"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn dumping_a_file_the_backend_rejects() {
    let directory = single_file("dump_rejected", "fun first(w: Widget): Int = 1\n");
    let output = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).starts_with(
            "error[E6001]: the Tier 1 backend does not support values of unknown type 'Widget' yet\n  --> main.prism:1:1\n"
        ),
        "{}",
        stderr(&output)
    );
}

#[test]
fn calls_within_and_across_files_are_indirect() {
    let directory = two_files(
        "indirect",
        "public fun twice(n: Int): Int = n * 2\n",
        "import /prism/core\nfun helper(): Int = 1\nfun main() { println(twice(helper())) }\n",
    );
    let dump = prism(&["dump-clif", "app/main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let main = function_ir(&dump, "app/main::main");
    for slot in ["app/main::helper#slot", "lib/math::twice#slot"] {
        // The slot's address, a load from it, then an indirect call of what was loaded.
        let global = main
            .lines()
            .find(|line| line.contains(&format!("symbol %\"{}\"", slot)))
            .and_then(|line| line.trim().split(' ').next())
            .unwrap_or_else(|| panic!("no global for {} in\n{}", slot, main));
        let address = main
            .lines()
            .find(|line| line.contains(&format!("symbol_value.i64 {}", global)))
            .and_then(|line| line.trim().split(' ').next())
            .unwrap_or_else(|| panic!("{} is not addressed in\n{}", global, main));
        let loaded = main
            .lines()
            .find(|line| line.contains("load.i64") && line.ends_with(&format!(" {}", address)))
            .and_then(|line| line.trim().split(' ').next())
            .unwrap_or_else(|| panic!("{} is not loaded in\n{}", address, main));
        assert!(
            main.lines()
                .any(|line| line.contains("call_indirect")
                    && line.contains(&format!(", {}(", loaded))),
            "{} is not called indirectly in\n{}",
            loaded,
            main
        );
    }
    let run = prism(&["run", "app/main.prism"], &directory);
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "2\n");
}

#[test]
fn signatures_of_scalar_functions() {
    let directory = single_file(
        "signatures",
        "fun f(n: Int, b: Bool, c: Char, d: Double, r: &Int): Double = d\nfun g(n: Int) {}\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    // Calls carry no error (D2 of `error-unwinding`).
    let results = "f64";
    assert!(
        function_ir(&dump, "main::f").starts_with(&format!(
            "function %\"main::f\"(i32, i8 uext, i32, f64, i64) -> {} ",
            results
        )),
        "{}",
        dump
    );
    let g = function_ir(&dump, "main::g");
    assert!(g.starts_with("function %\"main::g\"(i32) "), "{}", g);
    assert_returns_only_the_error_word(g.lines().next().unwrap());
}

#[test]
fn symbols_of_a_file() {
    let directory = temporary_directory("symbols");
    write(
        &directory.join("lib/math.prism"),
        "package lib\npublic fun Int.double(): Int = this * 2\npublic fun scale(a: Int, b: Int = 2): Int = a * b\npublic val BASE: Int = 3\n",
    );
    let dump = prism(&["dump-clif", "lib/math.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let headers: Vec<String> = stdout(&dump)
        .lines()
        .filter_map(|line| {
            line.strip_prefix("function ")
                .filter(|rest| !rest.starts_with('%'))
        })
        .map(str::to_string)
        .collect();
    assert_eq!(
        headers,
        [
            "lib/math::Int.double",
            "lib/math::scale",
            "lib/math::scale#default(b)",
            "lib/math::BASE#init",
            "lib/math::BASE#get",
        ]
    );
}

#[test]
fn symbols_of_extensions_differing_by_context() {
    let directory = temporary_directory("context-symbols");
    write(
        &directory.join("lib/layout.prism"),
        "package lib\npublic struct Modifier : Copy { val fraction: Double }\npublic struct RowScope : Copy {}\npublic struct ColumnScope : Copy {}\ncontext(scope: RowScope) public fun Modifier.weight(w: Double, fill: Bool = true): Modifier = Modifier(w)\ncontext(scope: ColumnScope) public fun Modifier.weight(w: Double): Modifier = Modifier(w)\n",
    );
    let dump = prism(&["dump-clif", "lib/layout.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let headers: Vec<String> = stdout(&dump)
        .lines()
        .filter_map(|line| {
            line.strip_prefix("function ")
                .filter(|rest| !rest.starts_with('%'))
        })
        .map(str::to_string)
        .collect();
    // The receiver and the context are written as the ABI writes their type constructors.
    assert_eq!(
        headers,
        [
            "lib/layout::lib/layout.Modifier.weight#context(lib/layout.RowScope)",
            "lib/layout::lib/layout.Modifier.weight#context(lib/layout.RowScope)#default(fill)",
            "lib/layout::lib/layout.Modifier.weight#context(lib/layout.ColumnScope)",
        ]
    );
}

#[test]
fn compiling_independent_source_files() {
    let directory = two_files(
        "independent",
        "public fun twice(n: Int): Int = n * 2\n",
        "import /prism/core\nfun main() { println(twice(2)) }\n",
    );
    let dump = prism(&["dump-clif", "app/main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    // Only the entry's own functions are generated; `lib/math` appears only as the symbol of a
    // slot.
    let headers: Vec<&str> = dump
        .lines()
        .filter_map(|line| line.strip_prefix("function "))
        .filter(|rest| !rest.starts_with('%'))
        .collect();
    assert_eq!(headers, ["app/main::main"]);
    let mentions: Vec<&str> = dump
        .lines()
        .filter(|line| line.contains("lib/math"))
        .collect();
    assert_eq!(mentions.len(), 1, "{:?}", mentions);
    assert!(mentions[0].contains("symbol %\"lib/math::twice#slot\""));
}

#[test]
fn code_generation_independent_of_dependency_bodies() {
    let directory = two_files(
        "independent_bodies",
        "public fun twice(n: Int): Int = n * 2\n",
        "import /prism/core\nfun main() { println(twice(2)) }\n",
    );
    let before = prism(&["dump-clif", "app/main.prism"], &directory);
    let run_before = prism(&["run", "app/main.prism"], &directory);
    write(
        &directory.join("lib/math.prism"),
        "package lib\npublic fun twice(n: Int): Int = n + n\n",
    );
    let after = prism(&["dump-clif", "app/main.prism"], &directory);
    let run_after = prism(&["run", "app/main.prism"], &directory);
    assert_eq!(before.status.code(), Some(0), "{}", stderr(&before));
    assert_eq!(stdout(&before), stdout(&after));
    for run in [run_before, run_after] {
        assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
        assert_eq!(stdout(&run), "4\n");
    }
}

#[test]
fn a_dependency_with_errors_stops_the_run() {
    let directory = temporary_directory("dependency_errors");
    write(
        &directory.join("lib/text.prism"),
        "package lib\npublic fun shout(n: Int): Int = nope\n",
    );
    write(
        &directory.join("app/main.prism"),
        "package app\nimport /prism/core\nimport /lib/text\nfun main() { println(shout(1)) }\n",
    );
    let dump = prism(&["dump-clif", "app/main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    assert!(stdout(&dump).contains("function app/main::main\n"));
    let run = prism(&["run", "app/main.prism"], &directory);
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(stdout(&run), "");
    assert!(
        stderr(&run).starts_with("error[E4001]: unresolved symbol 'nope'\n  --> lib/text.prism:2:"),
        "{}",
        stderr(&run)
    );
}

/// The reference program `examples/run/main.prism`, which the timing benchmark also runs.
#[test]
fn the_reference_program_runs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = prism(
        &["run", "--check-allocations", "examples/run/main.prism"],
        &root,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "2 3 5 7 11 13 17 19 23 29 31 37 41 43 47 \n15\n12\n5050\n735\n0.3333333333333333\n-3\ntrue\nfalse\n-2\n0\nquadrant 4\n-24\n15 primes up to 50\n15 primes up to 50, 18 characters\n20\n10\ntrue\nprimes: 15\n5\n-1\n60\n18\n-20\n134\nok\nlimit = 50\n5 removed, 4 left, total 154, true\ntrue\n(6, -3)\n202, 20, 34, 52\nrow 1: 1 (first 1)\nrow 2: 2 (first 2)\nrow 1: 2 (first 1)\nrow 2: 4 (first 2)\nfalse\ncounter 1\ncount 0\ncount 2\ntrue\n"
    );
    assert_eq!(stderr(&output), "");
}

/// code-generation: "Signature of a function over structs" and "A field added keeps the
/// signature".
#[test]
fn signatures_of_functions_over_structs() {
    let source =
        "struct Point : Copy { val x: Int, val y: Int }\nfun f(p: Point, n: Int): Point = p\n";
    let directory = single_file("struct_signatures", source);
    let signature_line = |directory: &Path| {
        let dump = prism(&["dump-clif", "main.prism"], directory);
        assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
        let dump = stdout(&dump);
        function_ir(&dump, "main::f")
            .lines()
            .next()
            .unwrap()
            .to_string()
    };
    let before = signature_line(&directory);
    // The result's address, the address of `p` and the 32-bit `n`; nothing is returned.
    assert!(
        before.starts_with("function %\"main::f\"(i64, i64, i32) "),
        "{}",
        before
    );
    assert_returns_only_the_error_word(&before);
    write(
        &directory.join("main.prism"),
        &source.replace("val y: Int }", "val y: Int, val z: Int }"),
    );
    assert_eq!(signature_line(&directory), before);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Dumping a file's layouts".
#[test]
fn dumping_a_file_s_layouts() {
    let directory = single_file(
        "dump_layout",
        "struct Point : Copy { val x: Double, val y: Double }\n\
         enum Color { Red, Green }\n\
         fun f(n: Int?): Int = n ?: 0\n",
    );
    let first = prism(&["dump-layout", "main.prism"], &directory);
    let second = prism(&["dump-layout", "main.prism"], &directory);
    assert_eq!(first.status.code(), Some(0), "{}", stderr(&first));
    assert_eq!(stdout(&first), stdout(&second));
    assert_eq!(
        stdout(&first),
        "struct main::Point : Copy (size 16, align 8)\n  x: Double at 0\n  y: Double at 8\n\
         enum main::Color (size 1, align 1, tag u8 at 0)\n  Red\n  Green\n\
         nullable Int? (size 8, align 4, tag u8 at 0)\n  payload Int at 4\n"
    );
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Dumping a file with errors".
#[test]
fn dumping_the_layouts_of_a_file_with_errors() {
    let directory = single_file(
        "dump_layout_errors",
        "struct P { val x: Int }\nfun f(): Int = nope\n",
    );
    let output = prism(&["dump-layout", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).contains("error[E4001]"),
        "{}",
        stderr(&output)
    );
    fs::remove_dir_all(&directory).ok();
}

/// The headers of the functions of the `prism dump-clif` output `dump`, in order.
fn function_headers(dump: &str) -> Vec<&str> {
    dump.lines()
        .filter_map(|line| line.strip_prefix("function "))
        .filter(|rest| !rest.starts_with('%'))
        .collect()
}

/// Whether the IR `ir` calls `symbol` directly: imports it as a function and calls that.
fn calls_directly(ir: &str, symbol: &str) -> bool {
    let import = format!(" = %\"{}\" ", symbol);
    ir.lines()
        .find_map(|line| {
            let (name, _) = line.trim().split_once(&import)?;
            Some(name.to_string())
        })
        .is_some_and(|name| ir.contains(&format!("call {}(", name)))
}

/// `ir` without its cold blocks, which hold the error paths: the raise blocks (D9 of
/// `error-unwinding`). What a test counts on the path that does not fail.
fn hot(ir: &str) -> &'static str {
    let ir = &without_shadow_frame(ir);
    let mut kept = String::new();
    for (index, block) in ir.split("\n\n").enumerate() {
        let header = block.lines().next().unwrap_or("");
        if index > 0 && header.trim_end().ends_with("cold:") {
            continue;
        }
        kept.push_str(block);
        kept.push_str("\n\n");
    }
    Box::leak(kept.into_boxed_str())
}

/// The call of the imported `symbol` in `ir`, `call fnN(`, or a call nothing matches.
fn call_of(ir: &str, symbol: &str) -> String {
    let import = format!(" = %\"{}\" ", symbol);
    ir.lines()
        .find_map(|line| {
            let (name, _) = line.trim().split_once(&import)?;
            Some(format!("call {}(", name))
        })
        .unwrap_or_else(|| format!("call <{}>(", symbol))
}

/// code-generation: "Drop glue in the IR dump".
#[test]
fn drop_glue_in_the_ir_dump() {
    let directory = single_file(
        "drop_glue",
        "struct User { val name: String }\nfun f(u: User) {}\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    assert_eq!(
        function_headers(&dump),
        ["main::f", "main#drop(main::User)"]
    );
    assert!(
        calls_directly(function_ir(&dump, "main::f"), "main#drop(main::User)"),
        "{}",
        dump
    );
    // The glue releases the string field's object through the runtime, and has no slot.
    let glue = function_ir(&dump, "main#drop(main::User)");
    assert!(
        calls_directly(glue, "prism_rt_object_release_at"),
        "{}",
        glue
    );
    assert!(!dump.contains("main#drop(main::User)#slot"), "{}", dump);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "A share is counted in place" (D10 of `strings-as-objects`): `val t = s`
/// adds a reference to the count word in place, `t + s` calls the concatenation once, and both
/// strings are released, with no clone function.
#[test]
fn a_share_is_counted_in_place() {
    let directory = single_file(
        "string_share",
        "fun twice(s: String): String { val t = s; return t + s }\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let twice = function_ir(&dump, "main::twice");
    assert!(twice.contains("iconst.i64 0x0001_0000"), "{}", twice);
    assert_eq!(
        calls_of(twice, "prism_rt_string_concatenate").len(),
        1,
        "{}",
        twice
    );
    let releases = calls_of(twice, "prism_rt_object_release").len()
        + calls_of(twice, "prism_rt_object_release_at").len();
    assert!(releases >= 2, "{}", twice);
    assert!(!twice.contains("clone"), "{}", twice);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Clone glue in the IR dump".
#[test]
fn clone_glue_in_the_ir_dump() {
    let directory = single_file(
        "clone_glue",
        "struct User : Clone { val name: String, val id: Int }\nfun f(u: &User): User = u.clone()\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    assert_eq!(
        function_headers(&dump),
        ["main::f", "main#clone(main::User)"]
    );
    assert!(
        calls_directly(function_ir(&dump, "main::f"), "main#clone(main::User)"),
        "{}",
        dump
    );
    // The string field is shared: a count added in place, with no call (D10 of
    // `strings-as-objects`).
    let glue = function_ir(&dump, "main#clone(main::User)");
    assert!(!glue.contains("prism_rt_string"), "{}", glue);
    assert!(glue.contains("iconst.i64 0x0001_0000"), "{}", glue);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Glue of one type in two files".
#[test]
fn glue_of_one_type_in_two_files() {
    let directory = temporary_directory("glue_two_files");
    write(
        &directory.join("lib/user.prism"),
        "package lib\npublic struct User { val name: String }\npublic fun drop(u: User): Unit {}\n",
    );
    write(
        &directory.join("app/main.prism"),
        "package app\nimport /lib/user\nfun keep(u: User) {}\nfun main() { drop(User(\"a\")); keep(User(\"b\")) }\n",
    );
    for (file, glue) in [
        ("lib/user.prism", "lib/user#drop(lib/user::User)"),
        ("app/main.prism", "app/main#drop(lib/user::User)"),
    ] {
        let dump = prism(&["dump-clif", file], &directory);
        assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
        let dump = stdout(&dump);
        assert_eq!(function_headers(&dump).last(), Some(&glue), "{}", dump);
    }
    let run = prism(
        &["run", "--check-allocations", "app/main.prism"],
        &directory,
    );
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stderr(&run), "");
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Signature of a function over strings".
#[test]
fn signature_of_a_function_over_strings() {
    let directory = single_file(
        "string_signature",
        "fun greet(name: String, n: Int): String = name\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let signature = function_ir(&dump, "main::greet").lines().next().unwrap();
    // The reference `name` and the 32-bit `n`; a reference is returned (D1 of
    // `strings-as-objects`), with no error word (D2 of `error-unwinding`).
    let expected = "function %\"main::greet\"(i64, i32) -> i64 ";
    assert!(signature.starts_with(expected), "{}", signature);
    fs::remove_dir_all(&directory).ok();
}

/// Asserts that the signature line returns nothing: calls carry no error (D2 of
/// `error-unwinding`).
fn assert_returns_only_the_error_word(signature: &str) {
    assert!(!signature.contains("->"), "{}", signature);
}

/// Whether `ir` calls user code: through a slot, or through the register forms of the
/// protected call, as glue does (D10 of `error-unwinding`), and an error it raises is raised again (D9 of `kotlin-collections`).
fn calls_user_code(ir: &str) -> bool {
    ir.contains("call_indirect") || ir.contains("%\"prism_rt_protected_call")
}

/// execution: "A program that frees what it allocates".
#[test]
fn a_program_that_frees_what_it_allocates() {
    let directory = single_file(
        "frees",
        "import /prism/core\nfun main() { val s = \"a\" + \"b\"; println(s) }\n",
    );
    let output = prism(&["run", "--check-allocations", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "ab\n");
    assert_eq!(stderr(&output), "");
    fs::remove_dir_all(&directory).ok();
}

/// execution: "A runtime error is not checked".
#[test]
fn a_runtime_error_is_not_checked() {
    let directory = single_file(
        "runtime_error_unchecked",
        "import /prism/core\nfun zero(): Int = 0\nfun main() { val s = \"a\" + \"b\"; println(1 / zero()) }\n",
    );
    let output = prism(&["run", "--check-allocations", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(101));
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "panic: division by zero\n  at main.prism:3:41\n"
    );
    fs::remove_dir_all(&directory).ok();
}

/// `--check-allocations` combines with `--timings` and with the program's arguments.
#[test]
fn the_allocation_check_combines_with_the_other_options() {
    let directory = single_file(
        "check_and_timings",
        "import /prism/core\nfun main() { println(1.toString()) }\n",
    );
    let output = prism(
        &[
            "run",
            "--timings",
            "--check-allocations",
            "main.prism",
            "--",
            "--check-allocations",
        ],
        &directory,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "1\n");
    assert!(
        stderr(&output).contains("timing: total to main"),
        "{}",
        stderr(&output)
    );
    let output = prism(&["run", "main.prism", "--check-allocations"], &directory);
    assert_eq!(output.status.code(), Some(1), "an option after the file");
    fs::remove_dir_all(&directory).ok();
}

/// The name the IR `ir` gives the function it imports as `symbol`, if it imports it.
fn imported_name<'a>(ir: &'a str, symbol: &str) -> Option<&'a str> {
    let import = format!(" = %\"{}\" ", symbol);
    ir.lines()
        .find_map(|line| Some(line.trim().split_once(&import)?.0))
}

/// The lines of the IR `ir` that call the function it imports as `symbol`.
fn calls_of<'a>(ir: &'a str, symbol: &str) -> Vec<&'a str> {
    let Some(name) = imported_name(ir, symbol) else {
        return Vec::new();
    };
    let call = format!("call {}(", name);
    ir.lines().filter(|line| line.contains(&call)).collect()
}

/// code-generation: "Constructing a box allocates its contents' size".
#[test]
fn constructing_a_box_allocates_its_contents_size() {
    let directory = single_file(
        "box_allocation",
        "struct Point : Copy { val x: Int, val y: Int }\nfun f(p: Point): Heap<Point> = Heap(p)\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let ir = function_ir(&dump, "main::f");
    let calls = calls_of(ir, "prism_rt_allocate");
    assert_eq!(calls.len(), 1, "{}", ir);
    // The size, then the alignment, as the constants Cranelift annotates the call with.
    let (_, constants) = calls[0].split_once(';').expect("annotated constants");
    let values: Vec<&str> = constants
        .split(',')
        .map(|constant| constant.trim().rsplit(' ').next().unwrap_or(""))
        .collect();
    assert_eq!(values, ["8", "4"], "{}", calls[0]);
    // The point is written into the allocation after the call.
    let after = &ir[ir.find(calls[0]).unwrap()..];
    assert!(after.contains("store notrap"), "{}", ir);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Box glue in the IR dump".
#[test]
fn box_glue_in_the_ir_dump() {
    let directory = single_file(
        "box_glue",
        "enum Expr { Lit(Int), Add(Heap<Expr>, Heap<Expr>) }\nfun f(e: Expr) {}\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    assert_eq!(
        function_headers(&dump),
        [
            "main::f",
            "main#drop(Heap<main::Expr>)",
            "main#drop(main::Expr)"
        ]
    );
    let enum_glue = function_ir(&dump, "main#drop(main::Expr)");
    assert!(
        calls_directly(enum_glue, "main#drop(Heap<main::Expr>)"),
        "{}",
        enum_glue
    );
    let box_glue = function_ir(&dump, "main#drop(Heap<main::Expr>)");
    let contents = calls_of(box_glue, "main#drop(main::Expr)");
    let frees = calls_of(box_glue, "prism_rt_free");
    assert_eq!((contents.len(), frees.len()), (1, 1), "{}", box_glue);
    assert!(
        box_glue.find(contents[0]) < box_glue.find(frees[0]),
        "the contents are dropped before the allocation is freed:\n{}",
        box_glue
    );
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Box clone glue in the IR dump".
#[test]
fn box_clone_glue_in_the_ir_dump() {
    let directory = single_file(
        "box_clone_glue",
        "fun f(h: &Heap<Int>): Heap<Int> = h.clone()\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    assert!(
        calls_directly(function_ir(&dump, "main::f"), "main#clone(Heap<Int>)"),
        "{}",
        dump
    );
    let glue = function_ir(&dump, "main#clone(Heap<Int>)");
    assert!(calls_directly(glue, "prism_rt_allocate"), "{}", glue);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Share glue in the IR dump" (D6 of `object-headers`, and
/// `kotlin-collections`): a clone adds one reference to the count word in place, a drop
/// subtracts one in place and calls the runtime's release only on the cold path where the count
/// was one, and no share type has glue of its own, nor does a unit that only clones and drops
/// shares of a type have the drop glue of their contents.
#[test]
fn share_glue_in_the_ir_dump() {
    let directory = single_file(
        "share_glue",
        "struct Todo { val title: String }\n\
         fun f(t: Rc<Todo>): Rc<Todo> { val u = t.clone(); return u }\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let headers = function_headers(&dump);
    for glue in [
        "main#clone(Rc<main::Todo>)",
        "main#drop(Rc<main::Todo>)",
        "main#drop(main::Todo)",
    ] {
        assert!(!headers.contains(&glue), "{} in {:?}", glue, headers);
    }
    // A clone adds 65536, one reference, to the count word 16 bytes before the contents, in
    // place: no call, no allocation.
    let f = function_ir(&dump, "main::f");
    let count = f
        .lines()
        .find(|line| line.contains("load.i64") && line.trim_end().ends_with("-16"))
        .unwrap_or_else(|| panic!("no load of the count word in\n{}", f));
    let count = count.trim().split(' ').next().unwrap();
    assert!(f.contains("iconst.i64 0x0001_0000"), "{}", f);
    assert!(f.contains(&format!("iadd {}, ", count)), "{}", f);
    // The clone's store and the drop's, which subtracts 65536 in place.
    let stored = f
        .lines()
        .filter(|line| line.contains("store") && line.trim_end().ends_with("-16"))
        .count();
    assert_eq!(stored, 2, "{}", f);
    assert!(f.contains("iconst.i64 -65536"), "{}", f);
    assert!(!f.contains("prism_rt_allocate"), "{}", f);
    assert!(!f.contains("prism_rt_object_allocate"), "{}", f);
    // The runtime's release is called only where the count was one, on a cold path.
    assert!(
        calls_of(hot(f), "prism_rt_object_release").is_empty(),
        "{}",
        f
    );
    assert_eq!(calls_of(f, "prism_rt_object_release").len(), 1, "{}", f);
    assert!(
        calls_of(f, "prism_rt_object_release_at").is_empty(),
        "{}",
        f
    );
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Constructing a share in the IR dump" (D5 of `object-headers`): one call of
/// the runtime with the descriptor of the contents and a location record of the file; the
/// header is the runtime's to write.
#[test]
fn constructing_a_share_in_the_ir_dump() {
    let dump = clif_of(
        "share_construction",
        &[],
        "struct Todo { val title: String }\nfun make(): Rc<Todo> = Rc(Todo(\"a\"))\n",
    );
    let make = function_ir(&dump, "main::make");
    let calls = calls_of(make, "prism_rt_object_allocate");
    assert_eq!(calls.len(), 1, "{}", make);
    assert!(calls_of(make, "prism_rt_allocate").is_empty(), "{}", make);
    // Its two arguments are the addresses of the descriptor and of a location record.
    let global_of = |symbol: &str| -> String {
        let declaration = make
            .lines()
            .find(|line| line.contains(&format!("= symbol %\"{}\"", symbol)))
            .unwrap_or_else(|| panic!("no {} in\n{}", symbol, make));
        declaration.trim().split(' ').next().unwrap().to_string()
    };
    let value_of = |global: &str| -> String {
        let definition = make
            .lines()
            .find(|line| {
                line.trim_end()
                    .ends_with(&format!("symbol_value.i64 {}", global))
            })
            .unwrap_or_else(|| panic!("no address of {} in\n{}", global, make));
        definition.trim().split(' ').next().unwrap().to_string()
    };
    let descriptor = value_of(&global_of("main#type(main::Todo)"));
    let location = make
        .lines()
        .find(|line| line.contains("= symbol %\"main#location"))
        .unwrap_or_else(|| panic!("no location record in\n{}", make));
    let location = value_of(location.trim().split(' ').next().unwrap());
    assert!(
        calls[0].contains(&format!("({}, {})", descriptor, location)),
        "{} called with the descriptor {} and the location {}",
        calls[0],
        descriptor,
        location
    );
    // The header is not written here: no store before the object's contents. (The literal's
    // count, 16 bytes before its static object's contents, is: D7 of `strings-as-objects`.)
    let object = calls[0].trim().split(' ').next().unwrap().to_string();
    assert!(
        !make
            .lines()
            .any(|line| line.contains("store")
                && line.trim_end().ends_with(&format!("{}-16", object))),
        "{}",
        make
    );
    // The unit that constructs the share has the drop glue of its contents.
    assert!(
        function_headers(&dump).contains(&"main#drop(main::Todo)"),
        "{}",
        dump
    );
}

/// code-generation: "Trace glue in the IR dump" (D8 of `object-headers`): the trace glue of a
/// constructed type that can hold a share calls its visitor for a nullable share only when it
/// is not `null`, and in a loop over the elements of a list of shares; a type that holds no
/// share has none.
#[test]
fn trace_glue_in_the_ir_dump() {
    let dump = clif_of(
        "trace_glue",
        &[],
        "import /prism/collections/list_of\nstruct Leaf { val name: String }\n\
         struct Node { var next: Rc<Node>?, val items: List<Rc<Leaf>>, val name: String }\n\
         fun leaf(): Rc<Leaf> = Rc(Leaf(\"l\"))\n\
         fun node(): Rc<Node> = Rc(Node(null, listOf(), \"n\"))\n",
    );
    let headers = function_headers(&dump);
    assert!(
        !headers.contains(&"main#trace(main::Leaf)"),
        "{:?}",
        headers
    );
    // Glue comes after the file's functions.
    let position = |name: &str| {
        headers
            .iter()
            .position(|header| *header == name)
            .unwrap_or_else(|| panic!("no {} in {:?}", name, headers))
    };
    assert!(position("main#trace(main::Node)") > position("main::node"));
    assert!(position("main#trace(main::Node)") > position("main::leaf"));
    let trace = function_ir(&dump, "main#trace(main::Node)");
    // The value's address, the visitor and its context word.
    assert!(
        trace.lines().next().unwrap().contains("(i64, i64, i64)"),
        "{}",
        trace
    );
    assert!(trace.contains("prism_rt_stack_check_failed"), "{}", trace);
    // Two calls of the visitor, v1, with its context, v2.
    let visits: Vec<usize> = trace
        .match_indices("call_indirect")
        .map(|(at, _)| at)
        .filter(|at| trace[*at..].lines().next().unwrap().contains("v1(v2, "))
        .collect();
    assert_eq!(visits.len(), 2, "{}", trace);
    // The first on a path taken only when `next`, the word at the value's address, is not 0.
    let test = trace
        .find("load.i64 notrap aligned v0\n")
        .expect("a load of `next`");
    let branch = test + trace[test..].find("brif").expect("a test of `next`");
    assert!(branch < visits[0], "{}", trace);
    let tested = trace[..test].rsplit('\n').next().unwrap();
    let next = tested.trim().split(' ').next().unwrap();
    assert!(next.starts_with('v'), "{}", tested);
    let branch_line = trace[branch..].lines().next().unwrap();
    assert!(
        branch_line.contains(&format!("brif {}, ", next)),
        "{}",
        trace
    );
    assert!(
        trace[visits[0]..]
            .lines()
            .next()
            .unwrap()
            .contains(&format!("v1(v2, {})", next)),
        "{}",
        trace
    );
    // The second in a loop over the elements of `items`: after a comparison of the index with
    // the list's size, in a block that jumps back to the loop's header.
    let compare = trace.find("icmp slt").expect("the loop's test");
    assert!(compare < visits[1], "{}", trace);
    let header = trace[..compare]
        .rfind("\nblock")
        .map(|at| &trace[at + 1..])
        .unwrap();
    let header = header.split('(').next().unwrap();
    assert!(
        trace[visits[1]..].contains(&format!("jump {}(", header)),
        "{}",
        trace
    );
    // Nothing is dropped, freed or entered: the trace calls only its visitor.
    assert!(!trace.contains("prism_rt_object"), "{}", trace);
    assert!(!trace.contains("#drop("), "{}", trace);
}

/// code-generation: "A unit that only drops a share has no glue for its contents" (D4 of
/// `object-headers`): release goes through the object's own descriptor, so the unit that
/// clones and drops a share defines neither a descriptor nor drop glue of the contents, and the
/// unit that constructs it does.
#[test]
fn a_unit_that_only_drops_a_share_has_no_glue_for_its_contents() {
    let directory = temporary_directory("share_user");
    write(
        &directory.join("lib/user.prism"),
        "package lib\npublic struct User { val name: String }\n\
         public fun make(): Rc<User> = Rc(User(\"a\" + \"b\"))\n",
    );
    write(
        &directory.join("app/main.prism"),
        "package app\nimport /prism/core\nimport /lib/user\n\
         fun main() { val u = make(); val v = u.clone(); println(v.name) }\n",
    );
    let run = prism(
        &["run", "--check-allocations", "app/main.prism"],
        &directory,
    );
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "ab\n");
    assert_eq!(stderr(&run), "");
    let library = prism(&["dump-clif", "lib/user.prism"], &directory);
    assert_eq!(library.status.code(), Some(0), "{}", stderr(&library));
    let library = stdout(&library);
    assert!(
        function_headers(&library).contains(&"lib/user#drop(lib/user::User)"),
        "{}",
        library
    );
    assert!(library.contains("\"lib/user#type(lib/user::User)\""));
    let main = prism(&["dump-clif", "app/main.prism"], &directory);
    assert_eq!(main.status.code(), Some(0), "{}", stderr(&main));
    let main = stdout(&main);
    assert!(
        !function_headers(&main)
            .iter()
            .any(|header| header.contains("#drop(")),
        "{}",
        main
    );
    assert!(!main.contains("app/main#drop(lib/user::User)"), "{}", main);
    assert!(!main.contains("app/main#type(lib/user::User)"), "{}", main);
    assert!(!main.contains("#type("), "{}", main);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Equality glue in the IR dump".
#[test]
fn equality_glue_in_the_ir_dump() {
    let directory = single_file(
        "equality_glue",
        "enum Expr { Lit(Int), Add(Heap<Expr>, Heap<Expr>) }\nfun same(a: &Expr, b: &Expr): Bool = a == b\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let glue = function_ir(&dump, "main#equals(main::Expr)");
    assert!(calls_directly(glue, "main#equals(main::Expr)"), "{}", glue);
    let same = function_ir(&dump, "main::same");
    assert!(calls_directly(same, "main#equals(main::Expr)"), "{}", same);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "The bounds check in the IR dump" (D8 of `collections`).
#[test]
fn the_bounds_check_in_the_ir_dump() {
    let directory = single_file(
        "list_bounds_check",
        "fun get(xs: &List<Int>, i: Int): Int = xs[i]\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let get = function_ir(&dump, "main::get");
    // The size is the word at offset 8, compared unsigned with the index sign-extended to a word.
    assert!(get.contains("load.i64 notrap aligned "), "{}", get);
    assert!(get.contains("+8\n"), "{}", get);
    assert!(
        get.contains("sextend.i64") && get.contains("icmp uge"),
        "{}",
        get
    );
    // The failure raises (D9 of `error-unwinding`).
    assert!(calls_directly(get, "prism_rt_raise_list_index"), "{}", get);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "List glue in the IR dump" (D15 of `collections`).
#[test]
fn list_glue_in_the_ir_dump() {
    let directory = single_file("list_glue", "fun f(xs: List<String>) {}\n");
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    assert_eq!(
        function_headers(&dump),
        ["main::f", "main#drop(List<String>)"]
    );
    assert!(
        calls_directly(function_ir(&dump, "main::f"), "main#drop(List<String>)"),
        "{}",
        dump
    );
    let glue = function_ir(&dump, "main#drop(List<String>)");
    assert!(
        calls_directly(glue, "prism_rt_object_release_at"),
        "{}",
        glue
    );
    assert!(calls_directly(glue, "prism_rt_list_free"), "{}", glue);
    // Each element is released before the buffer is freed.
    let drop = calls_of(glue, "prism_rt_object_release_at")[0];
    let free = calls_of(glue, "prism_rt_list_free")[0];
    let (drop, free) = (glue.find(drop).unwrap(), glue.find(free).unwrap());
    assert!(drop < free, "{}", glue);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "List equality glue in the IR dump" (D15 of `collections`).
#[test]
fn list_equality_glue_in_the_ir_dump() {
    let directory = single_file(
        "list_equality_glue",
        "fun same(a: &List<Int>, b: &List<Int>): Bool = a == b\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    assert!(
        function_headers(&dump).contains(&"main#equals(List<Int>)"),
        "{}",
        dump
    );
    let same = function_ir(&dump, "main::same");
    assert!(calls_directly(same, "main#equals(List<Int>)"), "{}", same);
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "A large struct is compared by equality glue".
#[test]
fn a_large_struct_is_compared_by_equality_glue() {
    let directory = single_file(
        "large_equality_glue",
        "struct P : Copy { val a: Int, val b: Int, val c: Int, val d: Int }\n\
         struct Q : Copy { val a: P, val b: P, val c: P, val d: P }\n\
         struct R : Copy { val a: Q, val b: Q, val c: Q }\n\
         fun same(x: R, y: R): Bool = x == y\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let same = function_ir(&dump, "main::same");
    assert!(calls_directly(same, "main#equals(main::R)"), "{}", same);
    let large = function_ir(&dump, "main#equals(main::R)");
    // `a` and `b` use the whole budget of 32 comparisons: 16 pairs of `Int`s are loaded from
    // each value and only `c` is compared by a call.
    assert_eq!(
        calls_of(large, "main#equals(main::Q)").len(),
        1,
        "{}",
        large
    );
    assert_eq!(
        large.matches("load.i32 notrap aligned v0").count(),
        32,
        "{}",
        large
    );
    let part = function_ir(&dump, "main#equals(main::Q)");
    assert!(!part.contains("= %\"main#equals("), "{}", part);
    assert_eq!(
        part.matches("load.i32 notrap aligned v0").count(),
        16,
        "{}",
        part
    );
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Glue of an imported recursive type".
#[test]
fn glue_of_an_imported_recursive_type() {
    let directory = temporary_directory("glue_imported_recursive");
    write(
        &directory.join("lib/tree.prism"),
        "package lib\npublic enum Tree { Leaf, Node(Heap<Tree>, Int, Heap<Tree>) }\npublic fun leaf(): Tree = Tree.Leaf\n",
    );
    write(
        &directory.join("app/main.prism"),
        "package app\nimport /prism/core\nimport /lib/tree\nfun main() { val t = Tree.Node(Heap(leaf()), 1, Heap(leaf())); println(t == t) }\n",
    );
    let run = prism(
        &["run", "--check-allocations", "app/main.prism"],
        &directory,
    );
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "true\n");
    let dump = prism(&["dump-clif", "app/main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let headers = function_headers(&dump);
    for glue in [
        "app/main#drop(lib/tree::Tree)",
        "app/main#drop(Heap<lib/tree::Tree>)",
        "app/main#equals(lib/tree::Tree)",
    ] {
        assert!(headers.contains(&glue), "no {} in {:?}", glue, headers);
    }
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "A template calls the runtime once" (`string-templates`).
#[test]
fn a_template_calls_the_runtime_once() {
    let directory = single_file(
        "template_clif",
        "fun label(n: Int, d: Double, s: &String): String = \"Count: $n of $s at $d\"\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let label = function_ir(&dump, "main::label");
    // The callee `fnN` of each call, besides the stack check's panic.
    let callee = |name: &str| {
        label
            .lines()
            .find(|line| line.contains(&format!("= %\"{}\"", name)))
            .and_then(|line| line.split_whitespace().next())
            .map(str::to_string)
    };
    // The calls, as `call fnN(...)` whether or not they return a value, but for the stack
    // check's and the failures'.
    let skipped: Vec<String> = [
        "prism_rt_panic",
        "prism_rt_raise",
        "prism_rt_stack_check_failed",
        "prism_rt_stack_check_raise",
    ]
    .into_iter()
    .filter_map(callee)
    .collect();
    let calls: Vec<&str> = label
        .lines()
        .filter_map(|line| line.find("call ").map(|at| &line[at..]))
        .filter(|call| {
            !skipped
                .iter()
                .any(|name| call.starts_with(&format!("call {}(", name)))
        })
        .collect();
    let template = callee("prism_rt_string_template").expect("the template function is imported");
    assert_eq!(calls.len(), 1, "{}", label);
    assert!(
        calls[0].starts_with(&format!("call {}(", template)),
        "{}",
        label
    );
    for other in [
        "prism_rt_string_concatenate",
        "prism_rt_int_to_string",
        "prism_rt_double_to_string",
    ] {
        assert!(!label.contains(other), "{}", label);
    }
}

// Instances of generics (the `monomorphization` change).

/// Whether `ir` loads the address in the slot `slot` and calls what it loaded indirectly.
fn calls_through_slot(ir: &str, slot: &str) -> bool {
    let Some(global) = ir
        .lines()
        .find(|line| line.contains(&format!("symbol %\"{}\"", slot)))
        .and_then(|line| line.trim().split(' ').next())
    else {
        return false;
    };
    let Some(address) = ir
        .lines()
        .find(|line| line.contains(&format!("symbol_value.i64 {}", global)))
        .and_then(|line| line.trim().split(' ').next())
    else {
        return false;
    };
    let Some(loaded) = ir
        .lines()
        .find(|line| line.contains("load.i64") && line.ends_with(&format!(" {}", address)))
        .and_then(|line| line.trim().split(' ').next())
    else {
        return false;
    };
    ir.lines()
        .any(|line| line.contains("call_indirect") && line.contains(&format!(", {}(", loaded)))
}

/// A workspace with `lib/box.prism` holding `box_source` and `app/main.prism` importing it.
fn box_workspace(test_name: &str, box_source: &str, main: &str) -> PathBuf {
    let directory = temporary_directory(test_name);
    write(
        &directory.join("lib/box.prism"),
        &format!("package lib\n{}", box_source),
    );
    write(
        &directory.join("app/main.prism"),
        &format!("package app\nimport /lib/box\n{}", main),
    );
    directory
}

/// code-generation: "Calls of an instance go through its slot".
#[test]
fn calls_of_an_instance_go_through_its_slot() {
    let directory = box_workspace(
        "instance_slot",
        "public fun <T> keep(x: T): T = x\n",
        "import /prism/core\nfun main() { println(keep(1)) }\n",
    );
    let dump = prism(&["dump-clif", "app/main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let main = function_ir(&dump, "app/main::main");
    assert!(
        calls_through_slot(main, "lib/box::keep<Int>#slot"),
        "{}",
        main
    );
    // The file's own dump holds no instance.
    assert_eq!(function_headers(&dump), ["app/main::main"]);
    let run = prism(&["run", "app/main.prism"], &directory);
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "1\n");
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "One instance for every caller".
#[test]
fn one_instance_for_every_caller() {
    let directory = box_workspace(
        "one_instance",
        "public fun <T> keep(x: T): T = x\n",
        "import /prism/core\nimport /app/other\nfun main() { println(keep(1)); println(other()) }\n",
    );
    write(
        &directory.join("app/other.prism"),
        "package app\nimport /lib/box\npublic fun other(): Int = keep(2)\n",
    );
    let dump = prism(&["dump-clif", "--instances", "app/main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    assert_eq!(function_headers(&stdout(&dump)), ["lib/box::keep<Int>"]);
    let run = prism(&["run", "app/main.prism"], &directory);
    assert_eq!(stdout(&run), "1\n2\n", "{}", stderr(&run));
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Dumping a program's instances".
#[test]
fn dumping_a_program_s_instances() {
    let directory = single_file(
        "instance_dump",
        "import /prism/core\nfun <T> keep(x: T): T = x\nfun main() { println(keep(1)); println(keep(\"a\")) }\n",
    );
    let first = prism(&["dump-clif", "--instances", "main.prism"], &directory);
    let second = prism(&["dump-clif", "--instances", "main.prism"], &directory);
    assert_eq!(first.status.code(), Some(0), "{}", stderr(&first));
    assert_eq!(stdout(&first), stdout(&second));
    assert_eq!(
        function_headers(&stdout(&first)),
        ["main::keep<Int>", "main::keep<String>"]
    );
    fs::remove_dir_all(&directory).ok();
}

/// mir: "Instance MIR Dump" and code-generation: "Instance Code Units Are Dumped on Request",
/// for a program with errors.
#[test]
fn instance_dumps_of_a_program_with_errors() {
    let directory = box_workspace(
        "instance_dump_errors",
        "public fun <T> keep(x: T): T = nope\n",
        "import /prism/core\nfun main() { println(keep(1)) }\n",
    );
    for flag in [["dump-mir", "--instances"], ["dump-clif", "--instances"]] {
        let output = prism(&[flag[0], flag[1], "app/main.prism"], &directory);
        assert_eq!(output.status.code(), Some(1), "{}", flag[0]);
        assert_eq!(stdout(&output), "", "{}", flag[0]);
        assert!(stderr(&output).contains("E4001"), "{}", stderr(&output));
    }
    fs::remove_dir_all(&directory).ok();
}

/// mir: "Dumping the instances of a program", on the binary.
#[test]
fn dumping_the_instances_of_a_program() {
    let directory = box_workspace(
        "instance_mir",
        "public fun <T> keep(x: T): T = x\n",
        "import /prism/core\nfun main() { println(keep(1)); println(keep(true)) }\n",
    );
    let first = prism(&["dump-mir", "--instances", "app/main.prism"], &directory);
    let second = prism(&["dump-mir", "--instances", "app/main.prism"], &directory);
    assert_eq!(first.status.code(), Some(0), "{}", stderr(&first));
    let text = stdout(&first);
    assert_eq!(text, stdout(&second));
    let headers: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("fun "))
        .collect();
    assert_eq!(
        headers,
        [
            "fun lib/box::keep<Boolean>(_1: Boolean): Boolean @2:1",
            "fun lib/box::keep<Int>(_1: Int): Int @2:1"
        ]
    );
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Symbols of instances".
#[test]
fn symbols_of_instances() {
    let directory = box_workspace(
        "instance_symbols",
        "public struct Box<T>(val v: T)\n\
         public fun <T> keep(x: T): T = x\n\
         public fun <T> Box<T>.get(): &T = &v\n\
         public fun <T : Copy> pad(x: T, y: T = x): T = y\n",
        "import /prism/core\nimport /lib/user\n\
         fun main() { val u = keep(User(\"a\")); println(Box(1).get()); println(pad(2)) }\n",
    );
    write(
        &directory.join("lib/user.prism"),
        "package lib\npublic struct User { val name: String }\n",
    );
    let dump = prism(&["dump-clif", "--instances", "app/main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let headers = function_headers(&dump);
    for symbol in [
        "lib/box::keep<lib/user::User>",
        "lib/box::lib/box.Box.get<Int>",
        "lib/box::pad<Int>",
        "lib/box::pad<Int>#default(y)",
    ] {
        assert!(headers.contains(&symbol), "no {} in {:?}", symbol, headers);
    }
    let run = prism(
        &["run", "--check-allocations", "app/main.prism"],
        &directory,
    );
    assert_eq!(stdout(&run), "1\n2\n", "{}", stderr(&run));
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "Glue of an instance".
#[test]
fn glue_of_an_instance() {
    let directory = single_file(
        "instance_glue",
        "import /prism/core\nstruct User : Clone { val name: String }\n\
         fun <T> discard(x: T) {}\n\
         fun <T : Clone> copy(x: &T): T = x.clone()\n\
         fun main() { discard(User(\"a\")); val u = copy(&User(\"b\")); println(1) }\n",
    );
    let dump = prism(&["dump-clif", "--instances", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let headers = function_headers(&dump);
    let position = |symbol: &str| {
        headers
            .iter()
            .position(|header| *header == symbol)
            .unwrap_or_else(|| panic!("no {} in {:?}", symbol, headers))
    };
    assert!(
        position("main::discard<main::User>")
            < position("main::discard<main::User>#drop(main::User)")
    );
    assert!(
        position("main::copy<main::User>") < position("main::copy<main::User>#clone(main::User)")
    );
    assert!(calls_directly(
        function_ir(&dump, "main::discard<main::User>"),
        "main::discard<main::User>#drop(main::User)"
    ));
    let run = prism(&["run", "--check-allocations", "main.prism"], &directory);
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "1\n");
    fs::remove_dir_all(&directory).ok();
}

/// compilation-and-abi: "A generic body change leaves its callers' code unchanged".
#[test]
fn a_generic_body_change_leaves_its_callers_code_unchanged() {
    let directory = box_workspace(
        "generic_body_change",
        "public fun <T> pick(a: T, b: T): T = a\n",
        "import /prism/core\nfun main() { println(pick(1, 2)) }\n",
    );
    let before = prism(&["dump-clif", "app/main.prism"], &directory);
    let run_before = prism(&["run", "app/main.prism"], &directory);
    write(
        &directory.join("lib/box.prism"),
        "package lib\npublic fun <T> pick(a: T, b: T): T = b\n",
    );
    let after = prism(&["dump-clif", "app/main.prism"], &directory);
    let run_after = prism(&["run", "app/main.prism"], &directory);
    assert_eq!(before.status.code(), Some(0), "{}", stderr(&before));
    assert_eq!(stdout(&before), stdout(&after));
    assert_eq!(stdout(&run_before), "1\n", "{}", stderr(&run_before));
    assert_eq!(stdout(&run_after), "2\n", "{}", stderr(&run_after));
    fs::remove_dir_all(&directory).ok();
}

/// compilation-and-abi: "A generic body calls private helpers": the instance calls the helper
/// and the other instance through their slots.
#[test]
fn a_generic_body_calls_private_helpers() {
    let directory = box_workspace(
        "private_helpers",
        "fun helper(n: Int): Int = n + 1\n\
         fun <T> inner(x: T): T = x\n\
         public fun <T> outer(x: T, n: Int): Int { val y = inner(x); return helper(n) }\n",
        "import /prism/core\nfun main() { println(outer(\"a\", 1)) }\n",
    );
    let dump = prism(&["dump-clif", "--instances", "app/main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let outer = function_ir(&dump, "lib/box::outer<String>");
    assert!(
        calls_through_slot(outer, "lib/box::helper#slot"),
        "{}",
        outer
    );
    assert!(
        calls_through_slot(outer, "lib/box::inner<String>#slot"),
        "{}",
        outer
    );
    let run = prism(
        &["run", "--check-allocations", "app/main.prism"],
        &directory,
    );
    assert_eq!(stdout(&run), "2\n", "{}", stderr(&run));
    fs::remove_dir_all(&directory).ok();
}

/// The `prism dump-clif` output of `source`, which must succeed.
fn clif_of(test_name: &str, arguments: &[&str], source: &str) -> String {
    let directory = single_file(test_name, source);
    let mut all = vec!["dump-clif"];
    all.extend_from_slice(arguments);
    all.push("main.prism");
    let dump = prism(&all, &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    fs::remove_dir_all(&directory).ok();
    stdout(&dump)
}

/// The machine signature line of function `symbol` in `dump`.
fn signature_line<'a>(dump: &'a str, symbol: &str) -> &'a str {
    let ir = function_ir(dump, symbol);
    ir.lines().next().unwrap_or_default()
}

/// code-generation: "Signature of a function taking a function value" (D2 of `closures`).
#[test]
fn signature_of_a_function_taking_a_function_value() {
    let dump = clif_of(
        "function_value_signature",
        &[],
        "fun call(f: () -> Int): Int = f()\n",
    );
    let line = signature_line(&dump, "main::call");
    assert!(line.contains("\"main::call\"(i64) -> i32"), "{}", line);
}

/// code-generation: "Calling a callback parameter" (D1 of `composable-arguments-outlive`): a
/// function reference is the address of a function value, called through its descriptor's
/// slot with no compose runtime entry point.
#[test]
fn calling_a_callback_parameter() {
    let dump = clif_of(
        "callback_call",
        &[],
        "compose fun Button(onClick: &() -> Unit) { onClick() }\n",
    );
    let button = function_ir(&dump, "main::Button");
    assert!(button.contains("call_indirect"), "{}", button);
    assert!(!button.contains("prism_compose_handler"), "{}", button);
}

/// code-generation: "A kept callback is compared by its address" (D8 of
/// `composable-arguments-outlive`): the slot type record of a function reference has glue
/// comparing two words and no drop glue, and the composable calls no environment equality.
#[test]
fn a_kept_callback_is_compared_by_its_address() {
    let dump = clif_of(
        "kept_callback",
        &[],
        "compose fun Plus(onClick: &() -> Unit) {}\n",
    );
    let plus = function_ir(&dump, "main::Plus");
    assert!(
        plus.contains("symbol %\"main#type(&() -> Unit)\""),
        "{}",
        plus
    );
    assert!(!plus.contains("equals-environment"), "{}", plus);
    // The record compares the two words with the runtime's glue (`prism_rt_equals_64`, which
    // `kept_references_and_function_values_compare_in_the_runtime` of `prism-codegen` reads
    // in the record): the unit generates no glue for it.
    assert!(
        !function_headers(&dump).iter().any(
            |header| header.starts_with("main#identity(") || header.starts_with("main#equals(")
        ),
        "{}",
        dump
    );
    assert!(
        !function_headers(&dump)
            .iter()
            .any(|header| header.starts_with("main#drop(&")),
        "{}",
        dump
    );
}

/// code-generation: "Building a closure names its descriptor" and "Closure functions in the IR
/// dump" (D3 and D4 of `closures`).
#[test]
fn closure_functions_and_descriptors_in_the_ir_dump() {
    let dump = clif_of(
        "closure_functions",
        &[],
        "import /prism/core\nfun run(f: () -> Int): Int = f()\nfun main() { val a = 1; println(run { a + 1 }) }\n",
    );
    assert_eq!(
        function_headers(&dump),
        [
            "main::run",
            "main::main",
            "main::main#closure0",
            "main#drop(() -> Int)"
        ]
    );
    let main = function_ir(&dump, "main::main");
    assert!(
        main.contains("symbol %\"main::main#closure0#descriptor\""),
        "{}",
        main
    );
    // The closure takes its environment and returns an `Int`.
    let line = signature_line(&dump, "main::main#closure0");
    assert!(
        line.contains("\"main::main#closure0\"(i64) -> i32"),
        "{}",
        line
    );
    // Descriptors are data, not printed.
    assert!(!dump.contains("function main::main#closure0#descriptor"));
}

/// code-generation: "A call of a function value in the IR dump" (D6 of `closures`): three
/// dependent loads, then an indirect call passing the environment.
#[test]
fn a_call_of_a_function_value_in_the_ir_dump() {
    let dump = clif_of(
        "function_value_call",
        &[],
        "fun call(f: () -> Int): Int = f()\n",
    );
    let ir = function_ir(&dump, "main::call");
    let lines: Vec<&str> = ir.lines().map(str::trim).collect();
    let call = lines
        .iter()
        .position(|line| line.contains("call_indirect"))
        .unwrap_or_else(|| panic!("no indirect call in\n{}", ir));
    // `v1 = load f`, `v2 = load f+8`, `v3 = load v1`, `v4 = load v3`, `call_indirect v4(v2)`.
    let value = |line: &str| line.split(" = ").next().unwrap_or_default().to_string();
    let loads = &lines[call - 4..call];
    assert!(loads.iter().all(|line| line.contains("load.i64")), "{}", ir);
    let (descriptor, environment, slot, code) = (
        value(loads[0]),
        value(loads[1]),
        value(loads[2]),
        value(loads[3]),
    );
    assert!(loads[1].ends_with("+8"), "{}", ir);
    assert!(loads[2].ends_with(&format!(" {}", descriptor)), "{}", ir);
    assert!(loads[3].ends_with(&format!(" {}", slot)), "{}", ir);
    assert!(
        lines[call].contains(&format!("{}({})", code, environment)),
        "{}",
        ir
    );
}

/// code-generation: "A writing closure allocates nothing" (D5 of `closures`).
#[test]
fn a_writing_closure_allocates_nothing() {
    let dump = clif_of(
        "writing_closure",
        &[],
        "import /prism/core\nfun repeat(n: Int, f: () -> Unit) { var i = 0; while (i < n) { f(); i += 1 } }\n\
         fun main() { var count = 0; repeat(3) { count += 1 }; println(count) }\n",
    );
    assert!(!dump.contains("prism_rt_allocate"), "{}", dump);
}

/// code-generation: "An owning closure allocates once" (D8 of `escaping-closures`).
#[test]
fn an_owning_closure_allocates_once() {
    let dump = clif_of(
        "owning_closure",
        &[],
        "import /prism/core\nfun make(s: String, n: Int): () -> Int = { s.length + n }\n\
         fun main() { val g = make(\"abc\", 1); println(g() + g()) }\n",
    );
    let make = function_ir(&dump, "main::make");
    assert_eq!(calls_of(make, "prism_rt_allocate").len(), 1, "{}", make);
    let closure = function_ir(&dump, "main::make#closure0");
    assert!(
        calls_of(closure, "prism_rt_allocate").is_empty(),
        "{}",
        closure
    );
}

/// code-generation: "The environment's drop function in the IR dump" (D8 of
/// `escaping-closures`).
#[test]
fn the_environment_s_drop_function_in_the_ir_dump() {
    let dump = clif_of(
        "environment_drop",
        &[],
        "fun make(s: String, n: Int): () -> Int = { s.length + n }\n",
    );
    let headers = function_headers(&dump);
    assert!(
        headers.contains(&"main::make#closure0#drop-environment"),
        "{:?}",
        headers
    );
    let drop = function_ir(&dump, "main::make#closure0#drop-environment");
    assert!(
        calls_directly(drop, "prism_rt_object_release_at"),
        "{}",
        drop
    );
    assert!(calls_directly(drop, "prism_rt_free"), "{}", drop);
    // The descriptor is data: building the closure names it, and its drop entry is the
    // function above, which the run's allocation check exercises.
    let make = function_ir(&dump, "main::make");
    assert!(
        make.contains("symbol %\"main::make#closure0#descriptor\""),
        "{}",
        make
    );
}

/// code-generation: "A handler capturing one handle allocates nothing" (D9 of
/// `escaping-closures`).
#[test]
fn a_handler_capturing_one_handle_allocates_nothing() {
    let dump = clif_of(
        "inline_environment",
        &[],
        "import /prism/core\nstruct Handle : Copy { val id: Int }\n\
         struct Button { val onClick: () -> Int }\n\
         fun button(h: Handle): Button = Button({ h.id * 2 })\n\
         fun main() { val b = button(Handle(21)); println(b.onClick()) }\n",
    );
    assert!(!dump.contains("prism_rt_allocate"), "{}", dump);
    assert!(!dump.contains("drop-environment"), "{}", dump);
}

/// code-generation: "A handler sharing one value allocates nothing" (D5 of
/// `shared-references`, D6 of `object-headers`): the share is the environment word, which the
/// drop entry releases through the runtime, with no glue of the share's type.
#[test]
fn a_handler_sharing_one_value_allocates_nothing() {
    let source = "import /prism/core\nstruct Todo { val n: Int }\n\
         struct Button { val onClick: () -> Int }\n\
         fun button(t: &Rc<Todo>): Button = Button({ t.n * 2 })\n\
         fun main() { val t = Rc(Todo(21)); val b = button(t); println(b.onClick()) }\n";
    let dump = clif_of("inline_share_environment", &[], source);
    let button = function_ir(&dump, "main::button");
    assert!(!button.contains("prism_rt_allocate"), "{}", button);
    let drop = function_ir(&dump, "main::button#closure0#drop-environment");
    assert!(
        calls_directly(drop, "prism_rt_object_release")
            || calls_directly(drop, "prism_rt_object_release_at"),
        "{}",
        drop
    );
    assert!(!drop.contains("#drop("), "it calls no glue:\n{}", drop);
    assert!(!drop.contains("prism_rt_free"), "{}", drop);
    assert!(
        !function_headers(&dump).contains(&"main#drop(Rc<main::Todo>)"),
        "{}",
        dump
    );
    let directory = single_file("inline_share_environment_run", source);
    let run = prism(&["run", "--check-allocations", "main.prism"], &directory);
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "42\n");
    fs::remove_dir_all(&directory).ok();
}

/// code-generation: "A handler copying a field through a borrow allocates nothing"
/// (`path-captures`, D8): the handler owns a copy of `t.id`, held in its environment word.
#[test]
fn a_handler_copying_a_field_through_a_borrow_allocates_nothing() {
    let dump = clif_of(
        "inline_path_environment",
        &[],
        "import /prism/core\nstruct Todo { val id: Int, val count: Int }\n\
         struct Button { val onClick: () -> Int }\n\
         fun button(t: &Todo): Button = Button({ t.id * 2 })\n\
         fun main() { val t = Todo(21, 3); val b = button(t); println(b.onClick()) }\n",
    );
    assert!(!dump.contains("prism_rt_allocate"), "{}", dump);
    assert!(!dump.contains("drop-environment"), "{}", dump);
}

/// code-generation: "An escaping parameter is represented alike" (D3 of `escaping-closures`).
#[test]
fn an_escaping_parameter_is_represented_alike() {
    let dump = clif_of(
        "escaping_signature",
        &[],
        "fun call(f: escaping () -> Int): Int = f()\n",
    );
    let line = signature_line(&dump, "main::call");
    assert!(line.contains("\"main::call\"(i64) -> i32"), "{}", line);
}

/// code-generation: "Symbols of nested and default closures" (D4 of `closures`).
#[test]
fn symbols_of_nested_and_default_closures() {
    let dump = clif_of(
        "closure_symbols",
        &[],
        "import /prism/core\nfun run(f: () -> Int): Int = f()\n\
         fun pick(n: Int, f: () -> Int = { 3 }): Int = n + f()\n\
         fun main() { println(run { run { 1 } }); println(pick(1)) }\n",
    );
    let headers = function_headers(&dump);
    for symbol in [
        "main::main#closure0",
        "main::main#closure0#closure0",
        "main::pick#default(f)#closure0",
    ] {
        assert!(headers.contains(&symbol), "{:?}", headers);
    }
}

/// code-generation: "Drop glue of a function type in the IR dump" (D9 of `closures`).
#[test]
fn drop_glue_of_a_function_type_in_the_ir_dump() {
    let dump = clif_of(
        "function_drop_glue",
        &[],
        "struct Task { val run: () -> Int, val name: String }\nfun f(t: Task) {}\n",
    );
    assert_eq!(
        function_headers(&dump),
        ["main::f", "main#drop(() -> Int)", "main#drop(main::Task)"]
    );
    let task = function_ir(&dump, "main#drop(main::Task)");
    assert!(calls_directly(task, "main#drop(() -> Int)"), "{}", task);
    // The function type's glue calls the drop entry only when it is not null.
    let glue = function_ir(&dump, "main#drop(() -> Int)");
    assert!(
        glue.contains("brif") && glue.contains("call_indirect"),
        "{}",
        glue
    );
}

/// code-generation: "A closure in an instance" (D11 of `closures`).
#[test]
fn a_closure_in_an_instance() {
    let dump = clif_of(
        "instance_closure",
        &["--instances"],
        "import /prism/core\nfun run(g: () -> Int): Int = g()\n\
         fun <T : Copy> count(x: T, f: (T) -> Int): Int = run { f(x) + 1 }\n\
         fun main() { println(count(2) { n -> n * 10 }) }\n",
    );
    let headers = function_headers(&dump);
    let instance = headers.iter().position(|h| *h == "main::count<Int>");
    let closure = headers
        .iter()
        .position(|h| *h == "main::count<Int>#closure0");
    assert!(instance.is_some() && closure > instance, "{:?}", headers);
}

// --- `prism run --watch` (the `hot-reload` spec)

/// execution: "Edits without watching".
#[test]
fn edits_without_watching() {
    let directory = single_file(
        "edits_without_watching",
        "import /prism/core\nfun main() { println(1) }\n",
    );
    write(
        &directory.join("edits"),
        "after exit: edit main.prism main.prism\n",
    );
    let output = prism(&["run", "--edits", "edits", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "", "nothing runs");
    assert!(
        stderr(&output).contains("usage: prism run"),
        "{}",
        stderr(&output)
    );
}

/// hot-reload: "Timing a reload". The times differ from run to run, so the lines are checked by
/// their shape.
#[test]
fn timing_a_reload() {
    let directory = single_file(
        "timing_a_reload",
        "import /prism/core\nfun step(i: Int): Int = i\nfun main() { println(step(1)); println(step(2)) }\n",
    );
    write(
        &directory.join("main.prism.v2"),
        "import /prism/core\nfun step(i: Int): Int = i * 10\nfun main() { println(step(1)); println(step(2)) }\n",
    );
    write(
        &directory.join("edits"),
        "after line 1: edit main.prism main.prism.v2\n",
    );
    let output = prism(
        &[
            "run",
            "--watch",
            "--timings",
            "--edits",
            "edits",
            "main.prism",
        ],
        &directory,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "1\n20\n");
    let stderr = stderr(&output);
    let reloads: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("timing: reload "))
        .collect();
    assert_eq!(reloads.len(), 1, "{}", stderr);
    let stages = [
        "detect",
        "front end",
        "code generation",
        "linking",
        "applied after",
    ];
    let rest = reloads[0].strip_prefix("timing: reload ").unwrap();
    let (total, stages_text) = rest.split_once(" ms (").expect("a total and its stages");
    assert!(total.parse::<f64>().unwrap() >= 0.0);
    let stages_text = stages_text.strip_suffix(')').expect("closed stages");
    let parsed: Vec<(&str, f64)> = stages_text
        .split(", ")
        .map(|stage| {
            let (name, value) = stage
                .strip_suffix(" ms")
                .and_then(|stage| stage.rsplit_once(' '))
                .unwrap_or_else(|| panic!("unexpected stage {:?}", stage));
            (name, value.parse::<f64>().unwrap())
        })
        .collect();
    let names: Vec<&str> = parsed.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, stages, "{}", reloads[0]);
    assert!(parsed.iter().all(|(_, value)| *value >= 0.0));
    assert!(
        stderr.lines().any(|line| line == "timing: live modules 2"),
        "{}",
        stderr
    );
}

/// A `prism run --watch` session on a workspace, with its stderr read line by line. Dropping it
/// kills and reaps the process, so a test that fails or panics leaves no session running: most
/// of these programs loop until they are edited.
struct WatchedProgram {
    child: std::process::Child,
    lines: std::sync::mpsc::Receiver<String>,
    seen: Vec<String>,
    /// The program's stdout line by line, when the session was started to read it.
    output: Option<std::sync::mpsc::Receiver<String>>,
    printed: Vec<String>,
}

/// Sends each line `pipe` gives to a new channel, read by a thread of its own.
fn line_channel(pipe: impl std::io::Read + Send + 'static) -> std::sync::mpsc::Receiver<String> {
    let (sender, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(pipe).lines() {
            let Ok(line) = line else { return };
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    lines
}

impl WatchedProgram {
    fn start(directory: &Path, entry: &str) -> Self {
        Self::spawn(directory, &["run", "--watch", entry])
    }

    /// Starts `prism run --watch --timings` on a program that compiles, and waits until its
    /// first build has read its files and `main` is starting: the session prints its load
    /// timings then. A save from then on is seen whatever the machine's load, by its event or,
    /// when the save came before the watcher registered its directory, by the check the
    /// session makes once it has, so no fixed sleep is needed.
    fn start_running(directory: &Path, entry: &str) -> Self {
        let mut session = Self::spawn(directory, &["run", "--watch", "--timings", entry]);
        session.wait_for(|line| line.starts_with("timing: total to main"));
        session
    }

    fn spawn(directory: &Path, arguments: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_prism"))
            .env(
                "PRISM_CACHE",
                std::env::temp_dir().join("prism_run_cli_build_cache"),
            )
            .args(arguments)
            .current_dir(directory)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("failed to run prism");
        let lines = line_channel(child.stderr.take().unwrap());
        Self {
            child,
            lines,
            seen: Vec::new(),
            output: None,
            printed: Vec::new(),
        }
    }

    /// [`WatchedProgram::spawn`], reading the program's stdout line by line as it is written.
    fn spawn_reading_output(directory: &Path, arguments: &[&str]) -> Self {
        let mut session = Self::spawn(directory, arguments);
        session.output = Some(line_channel(session.child.stdout.take().unwrap()));
        session
    }

    /// Waits up to `limit` for a stdout line satisfying `wanted`, of a session started by
    /// [`WatchedProgram::spawn_reading_output`].
    fn wait_for_output(
        &mut self,
        limit: std::time::Duration,
        wanted: impl Fn(&str) -> bool,
    ) -> String {
        let deadline = std::time::Instant::now() + limit;
        let output = self.output.as_ref().expect("the session's stdout is read");
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match output.recv_timeout(left) {
                Ok(line) => {
                    self.printed.push(line.clone());
                    if wanted(&line) {
                        return line;
                    }
                }
                Err(_) => panic!(
                    "timed out; stdout so far: {:#?}\nstderr so far: {:#?}",
                    self.printed, self.seen
                ),
            }
        }
    }

    /// Waits up to 60 seconds, generous for a loaded machine, for a stderr line satisfying
    /// `wanted`.
    fn wait_for(&mut self, wanted: impl Fn(&str) -> bool) -> String {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    self.seen.push(line.clone());
                    if wanted(&line) {
                        return line;
                    }
                }
                Err(_) => panic!("timed out; stderr so far: {:#?}", self.seen),
            }
        }
    }

    /// Collects the stderr lines written within `duration`.
    fn drain_for(&mut self, duration: std::time::Duration) {
        let deadline = std::time::Instant::now() + duration;
        while let Ok(line) = self
            .lines
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        {
            self.seen.push(line);
        }
    }

    /// Waits up to 60 seconds for the session to end by itself, and gives its exit status. The
    /// session's stderr closes when its process ends, so this reads it to its end under the
    /// deadline rather than ask every few milliseconds whether the process still runs.
    fn wait_for_exit(&mut self) -> Option<i32> {
        use std::sync::mpsc::RecvTimeoutError;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => self.seen.push(line),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    panic!("the session did not end; stderr so far: {:#?}", self.seen)
                }
            }
        }
        self.child.wait().unwrap().code()
    }

    /// Ends the session and gives its stdout and the stderr lines read.
    fn stop(mut self) -> (String, Vec<String>) {
        use std::io::Read;
        let _ = self.child.kill();
        let mut stdout = String::new();
        if let Some(mut pipe) = self.child.stdout.take() {
            let _ = pipe.read_to_string(&mut stdout);
        }
        let _ = self.child.wait();
        (stdout, std::mem::take(&mut self.seen))
    }
}

impl Drop for WatchedProgram {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The `prism` processes running a watch session in `directory`, by their command line and
/// working directory.
fn watch_sessions_in(directory: &Path) -> Vec<u32> {
    let output = Command::new("pgrep")
        .args(["-f", "prism run --watch"])
        .output()
        .expect("pgrep runs");
    let directory = directory.canonicalize().unwrap_or(directory.to_path_buf());
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse::<u32>().ok())
        .filter(|pid| {
            let cwd = Command::new("lsof")
                .args(["-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"])
                .output()
                .map(|output| String::from_utf8_lossy(&output.stdout).to_string())
                .unwrap_or_default();
            cwd.lines()
                .any(|line| line.strip_prefix('n') == Some(&*directory.to_string_lossy()))
        })
        .collect()
}

/// A program whose `main` loops calling `value` until it returns something else than 1.
const LOOPING: &str =
    "import /prism/core\nfun value(): Int = 1\nfun main() { var n = 0; while (value() == 1) { n += 1 }; println(value()) }\n";

/// hot-reload: "Saving an edited body while the program runs".
#[test]
fn saving_an_edited_body_while_the_program_runs() {
    let directory = single_file("watch_saving", LOOPING);
    let mut session = WatchedProgram::start_running(&directory, "main.prism");
    write(
        &directory.join("main.prism"),
        &LOOPING.replace("Int = 1\n", "Int = 2\n"),
    );
    session.wait_for(|line| line == "reload: applied main.prism");
    session.wait_for(|line| line == "watch: main returned with status 0; waiting for changes");
    let (stdout, _) = session.stop();
    assert_eq!(stdout, "2\n");
}

/// hot-reload: "A reload links a library unit first used": the program imports
/// `/prism/text/get_or_null` and calls nothing of it, so its unit is not linked when the
/// program starts; an edit that calls `last` links it with the reload, which reloads
/// `main.prism` alone.
#[test]
fn a_reload_links_a_library_unit_first_used() {
    let program = LOOPING.replace(
        "import /prism/core\n",
        "import /prism/core\nimport /prism/text/get_or_null\n",
    );
    let directory = single_file("watch_first_use", &program);
    let mut session = WatchedProgram::start_running(&directory, "main.prism");
    write(
        &directory.join("main.prism"),
        &program.replace("Int = 1\n", "Int = if (\"ab\".last() == 'b') 2 else 3\n"),
    );
    session.wait_for(|line| line == "reload: applied main.prism");
    session.wait_for(|line| line == "watch: main returned with status 0; waiting for changes");
    let (stdout, _) = session.stop();
    assert_eq!(stdout, "2\n");
}

/// hot-reload: "Saving without changes does nothing": writing the same content reloads
/// nothing, and a real edit afterwards reloads once.
#[test]
fn saving_without_changes_does_nothing() {
    let directory = single_file("watch_unchanged", LOOPING);
    let mut session = WatchedProgram::start_running(&directory, "main.prism");
    write(&directory.join("main.prism"), LOOPING);
    session.drain_for(std::time::Duration::from_millis(500));
    write(
        &directory.join("main.prism"),
        &LOOPING.replace("Int = 1\n", "Int = 2\n"),
    );
    session.wait_for(|line| line == "watch: main returned with status 0; waiting for changes");
    let (_, seen) = session.stop();
    let reloads = seen
        .iter()
        .filter(|line| line.starts_with("reload:"))
        .count();
    assert_eq!(reloads, 1, "{:#?}", seen);
}

/// hot-reload: "An atomic save is seen": an editor writes a temporary file and renames it over
/// the original.
#[test]
fn an_atomic_save_is_seen() {
    let directory = single_file("watch_atomic", LOOPING);
    let mut session = WatchedProgram::start_running(&directory, "main.prism");
    let temporary = directory.join("main.prism.tmp");
    write(&temporary, &LOOPING.replace("Int = 1\n", "Int = 2\n"));
    fs::rename(&temporary, directory.join("main.prism")).unwrap();
    session.wait_for(|line| line == "reload: applied main.prism");
    session.wait_for(|line| line == "watch: main returned with status 0; waiting for changes");
    let (stdout, seen) = session.stop();
    assert_eq!(stdout, "2\n");
    let reloads = seen
        .iter()
        .filter(|line| line.starts_with("reload: applied"))
        .count();
    assert_eq!(reloads, 1, "{:#?}", seen);
}

/// hot-reload: "Removing the workspace root ends the session": a session whose program loops
/// until it is edited ends, rather than run forever unseen.
#[test]
fn removing_the_workspace_root_ends_the_session() {
    let directory = single_file("watch_root_removed", LOOPING);
    let mut session = WatchedProgram::start_running(&directory, "main.prism");
    let root = directory.canonicalize().unwrap();
    fs::remove_dir_all(&directory).unwrap();
    session.wait_for(|line| {
        line == format!(
            "watch: the workspace root {} was removed; the session ends",
            root.display()
        )
    });
    assert_eq!(session.wait_for_exit(), Some(1));
    let (stdout, seen) = session.stop();
    assert_eq!(stdout, "");
    assert!(
        !seen.iter().any(|line| line.starts_with("reload:")),
        "{:#?}",
        seen
    );
}

/// A test that fails while its watch session runs leaves no process behind: dropping the
/// session, as unwinding does, kills and reaps it.
#[test]
fn a_failing_watch_test_leaves_no_session_running() {
    let directory = single_file("watch_failing_test", LOOPING);
    let result = std::panic::catch_unwind(|| {
        let _session = WatchedProgram::start_running(&directory, "main.prism");
        panic!("an induced failure");
    });
    assert!(result.is_err());
    assert_eq!(watch_sessions_in(&directory), Vec::<u32>::new());
}

/// hot-reload: "A syntax error in an imported file at start": the session watches the file in
/// error although no build succeeded, so saving it fixed runs the program.
#[test]
fn a_syntax_error_in_an_imported_file_at_start() {
    let directory = two_files(
        "watch_syntax_error_at_start",
        "public fun twice(n: Int): Int = n *\n",
        "import /prism/core\nfun main() { println(twice(2)) }\n",
    );
    let mut session = WatchedProgram::start(&directory, "app/main.prism");
    session.wait_for(|line| line == "watch: waiting for changes");
    std::thread::sleep(std::time::Duration::from_millis(300));
    write(
        &directory.join("lib/math.prism"),
        "package lib\npublic fun twice(n: Int): Int = n * 2\n",
    );
    session.wait_for(|line| line == "watch: main returned with status 0; waiting for changes");
    let (stdout, _) = session.stop();
    assert_eq!(stdout, "4\n");
}

/// The IR `prism dump-clif` prints for the function `symbol` of the file in `directory`.
fn clif_function(directory: &Path, symbol: &str) -> String {
    let output = prism(&["dump-clif", "main.prism"], directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let dump = stdout(&output);
    let header = format!("function {}\n", symbol);
    let start = dump
        .find(&header)
        .unwrap_or_else(|| panic!("no function {} in\n{}", symbol, dump));
    let rest = &dump[start + header.len()..];
    let end = rest.find("\nfunction ").unwrap_or(rest.len());
    rest[..end].to_string()
}

/// code-generation: "Signature of a composable" and "A call of a composable function value"
/// (`compose-transform`): a composable takes the composer and a change word after its
/// parameters, and a call of a composable function value passes them after the environment.
#[test]
fn composable_signatures_and_calls() {
    let directory = single_file(
        "composable_signatures",
        "compose fun Label(n: Int) {}\ncompose fun Column(content: compose () -> Unit) { content() }\n",
    );
    let label = clif_function(&directory, "main::Label");
    assert!(
        label.contains("function %\"main::Label\"(i32, i64, i64)"),
        "{}",
        label
    );
    let column = clif_function(&directory, "main::Column");
    // The content's environment, then the composer and the change word.
    assert!(
        column.contains("call_indirect sig") && column.contains("(i64, i64, i64) "),
        "{}",
        column
    );
}

/// code-generation: "Signature of a composable taking a borrow" (D8 of
/// `composable-arguments-outlive`): the address of the borrow, the composer and the change word,
/// and no version word.
#[test]
fn signature_of_a_composable_taking_a_borrow() {
    let directory = single_file(
        "borrowed_composable_signature",
        "compose fun Show(s: &String, n: Int) {}\n",
    );
    let show = clif_function(&directory, "main::Show");
    assert!(
        show.contains("function %\"main::Show\"(i64, i32, i64, i64)"),
        "{}",
        show
    );
}

/// code-generation: "The record of a kept borrow" (D8 of `composable-arguments-outlive`):
/// `&String` has a record whose equality entry is the identity glue, which compares the two
/// addresses and calls no glue of `String`, and no drop glue.
#[test]
fn the_record_of_a_kept_borrow() {
    let directory = single_file("kept_borrow_record", "compose fun Show(s: &String) {}\n");
    let output = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let dump = stdout(&output);
    let show = function_ir(&dump, "main::Show");
    assert!(show.contains("symbol %\"main#type(&String)\""), "{}", show);
    // The record compares the kept addresses with the runtime's glue of 8-byte values
    // (`prism_rt_equals_64`): no glue of the unit, and never the strings.
    assert!(!dump.contains("main#identity("), "{}", dump);
    assert!(!dump.contains("main#equals("), "{}", dump);
    assert!(!dump.contains("main#drop(&String)"), "{}", dump);
    assert!(!dump.contains("prism_rt_string_equals"), "{}", dump);
}

/// code-generation: "A restart group in the IR dump" and "Records of a unit"
/// (`compose-transform`).
#[test]
fn restart_groups_and_slot_type_records_in_the_ir_dump() {
    let directory = single_file(
        "restart_group_ir",
        "import /prism/core\nimport /prism/compose/runtime/remember\nstruct Point : Copy { val x: Int }\n\
         compose fun Badge(n: Int) { println(n) }\n\
         compose fun P(n: Int) { val p = remember { Point(n) } }\n",
    );
    let badge = clif_function(&directory, "main::Badge");
    let start = badge
        .find("call fn2(")
        .or_else(|| badge.find("prism_compose_start_restart_group"))
        .expect("the start of the restart group");
    assert!(
        badge.contains("prism_compose_start_restart_group"),
        "{}",
        badge
    );
    assert!(
        badge.contains("prism_compose_end_restart_group"),
        "{}",
        badge
    );
    assert!(start > 0);
    assert!(badge.contains("symbol %\"main#type(Int)\""), "{}", badge);
    let p = clif_function(&directory, "main::P");
    assert!(p.contains("symbol %\"main#type(main::Point)\""), "{}", p);
}

/// code-generation: "Entries of closures" (`compose-transform`): a closure owning only `Copy`
/// captures in an allocated environment has an environment equality and duplicate function,
/// and one owning a `String` has an equality, comparing it by `==`, and no duplicate, since its
/// environment needs a drop (D13 of `strings-as-objects`).
#[test]
fn entries_of_closures() {
    let directory = single_file(
        "closure_entries",
        "import /prism/core\nfun keep(f: escaping () -> Unit) {}\n\
         fun main() { val a = 1L; val b = 2L; keep { println(a + b) }; val s = \"x\" + \"y\"; keep { println(s) } }\n",
    );
    let output = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let dump = stdout(&output);
    assert!(dump.contains("function main::main#closure0#equals-environment\n"));
    assert!(dump.contains("function main::main#closure0#duplicate-environment\n"));
    assert!(dump.contains("function main::main#closure1#equals-environment\n"));
    assert!(!dump.contains("main::main#closure1#duplicate-environment"));
}

/// execution: "Events without headless mode": `--events` needs `--headless`, and nothing runs.
#[test]
fn events_without_headless_mode() {
    let directory = single_file(
        "events_without_headless",
        "import /prism/core\nfun main() { println(\"ran\") }\n",
    );
    write(&directory.join("script"), "dump\n");
    let output = prism(&["run", "--events", "script", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("usage: prism run") && stderr(&output).contains("--headless"),
        "{}",
        stderr(&output)
    );
    assert_eq!(stdout(&output), "");
    let output = prism(&["run", "--headless=wide", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(1), "a size is two numbers");
    fs::remove_dir_all(&directory).ok();
}

/// The counter screen of `ui-toolkit`, with `label` before its count.
fn counter_app(label: &str) -> String {
    format!(
        "import /prism/compose/layout/arrangement\nimport /prism/compose/layout/column\nimport /prism/compose/layout/padding\nimport /prism/compose/material3/button\nimport /prism/compose/material3/text\nimport /prism/compose/runtime/remember\nimport /prism/compose/runtime/state\nimport /prism/compose/ui/dp\nimport /prism/compose/ui/modifier\nimport /prism/compose/ui/run_app\ncompose fun Counter() {{\n    val c = remember {{ mutableStateOf(0) }}\n    \
         Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {{\n        \
         Text(\"{}${{c.value}}\")\n        Button(onClick = {{ c.value += 1 }}) {{ Text(\"+\") }}\n    }}\n}}\n\
         fun main() {{ runApp(width = 400, height = 300) {{ Counter() }} }}\n",
        label
    )
}

/// compose-hot-reload, ui: "Saving a file under a waiting headless app". The app dumps its
/// tree, which `wait reload` flushes as it starts waiting, so the save comes once the app waits.
#[test]
fn saving_a_file_under_a_waiting_headless_app() {
    let directory = single_file("watch_headless_save", &counter_app("Count: "));
    write(&directory.join("events"), "dump\nwait reload\ndump\n");
    let mut session = WatchedProgram::spawn_reading_output(
        &directory,
        &[
            "run",
            "--watch",
            "--headless",
            "--events",
            "events",
            "main.prism",
        ],
    );
    let limit = std::time::Duration::from_secs(20);
    session.wait_for_output(limit, |line| line.contains("\"Count: 0\""));
    write(&directory.join("main.prism"), &counter_app("Clicks: "));
    let text = session.wait_for_output(limit, |line| line.contains("Clicks: "));
    assert!(text.contains("\"Clicks: 0\""), "{}", text);
    session.wait_for(|line| line == "reload: applied main.prism");
    session.stop();
    fs::remove_dir_all(&directory).ok();
}

/// compose-hot-reload, ui: "Timing a UI reload". The times differ from run to run, so the lines
/// are checked by their shape: a `timing: reload` line, then the reload pass with its scopes.
#[test]
fn timing_a_ui_reload() {
    let directory = single_file("watch_ui_timing", &counter_app("Count: "));
    write(&directory.join("main.prism.v2"), &counter_app("Clicks: "));
    write(
        &directory.join("events"),
        "click \"+\"\nedit main.prism main.prism.v2\ndump\n",
    );
    let mut session = WatchedProgram::spawn(
        &directory,
        &[
            "run",
            "--watch",
            "--timings",
            "--headless",
            "--events",
            "events",
            "main.prism",
        ],
    );
    session.wait_for(|line| line == "watch: main returned with status 0; waiting for changes");
    let (stdout, seen) = session.stop();
    assert!(stdout.contains("\"Clicks: 1\""), "{}", stdout);
    let reload = seen
        .iter()
        .position(|line| line.starts_with("timing: reload ") && line.contains("detect"))
        .unwrap_or_else(|| panic!("no reload timing: {:#?}", seen));
    let pass = seen
        .iter()
        .position(|line| line.starts_with("timing: reload pass "))
        .unwrap_or_else(|| panic!("no reload pass timing: {:#?}", seen));
    assert!(reload < pass, "{:#?}", seen);
    let rest = seen[pass].strip_prefix("timing: reload pass ").unwrap();
    let (milliseconds, scopes) = rest.split_once(" ms (").expect("a time and its scopes");
    assert!(
        milliseconds.parse::<f64>().unwrap() >= 0.0,
        "{}",
        seen[pass]
    );
    let scopes = scopes.strip_suffix(" scopes)").expect("a scope count");
    assert!(scopes.parse::<usize>().unwrap() >= 1, "{}", seen[pass]);
    fs::remove_dir_all(&directory).ok();
}

/// The counter screen of `ui`'s "Counter screen", in a 400 × 300 app.
const COUNTER_SCREEN: &str = "import /prism/compose/layout/arrangement\nimport /prism/compose/layout/column\nimport /prism/compose/layout/padding\nimport /prism/compose/material3/button\nimport /prism/compose/material3/text\nimport /prism/compose/runtime/remember\nimport /prism/compose/runtime/state\nimport /prism/compose/ui/dp\nimport /prism/compose/ui/modifier\nimport /prism/compose/ui/run_app\ncompose fun Counter() {
    val c = remember { mutableStateOf(0) }
    Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(\"Count: ${c.value}\")
        Button(onClick = { c.value += 1 }) { Text(\"+\") }
    }
}
fun main() { runApp(width = 400, height = 300) { Counter() } }
";

/// Runs the counter screen headless with `--frame-stats` and the event script `script`, and
/// gives its stderr after checking that it succeeded with empty stdout.
fn counter_frame_stats(test_name: &str, script: &str) -> String {
    let directory = single_file(test_name, COUNTER_SCREEN);
    write(&directory.join("events"), script);
    let output = prism(
        &[
            "run",
            "--frame-stats",
            "--headless",
            "--events",
            "events",
            "main.prism",
        ],
        &directory,
    );
    let _ = fs::remove_dir_all(&directory);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    stderr(&output)
}

/// The report's lines, each without its `frame stats: ` prefix.
fn report_lines(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .map(|line| {
            line.strip_prefix("frame stats: ")
                .unwrap_or_else(|| panic!("not a report line: {}", line))
                .to_string()
        })
        .collect()
}

/// The prefixes of the lines a report holds only where the platform counts what the program
/// thread uses, in the order the report gives them (ui, "The Report Gives the Program
/// Thread's Own Counters").
const THREAD_LINES: [&str; 4] = [
    "frame cpu median ",
    "frame cpu on performance cores ",
    "frame instructions ",
    "frames on efficiency cores ",
];

/// Whether `line` is one of the program thread's own lines.
fn is_thread_line(line: &str) -> bool {
    THREAD_LINES.iter().any(|prefix| line.starts_with(prefix))
}

/// The median, 90th percentile, 99th percentile and maximum of the line `<name> median <a> ms,
/// p90 <b> ms, p99 <c> ms, max <d> ms` of a report.
fn stage_numbers(lines: &[String], name: &str) -> [f64; 4] {
    let prefix = format!("{} median ", name);
    let line = lines
        .iter()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no {} line in {:?}", name, lines));
    let rest = line.strip_prefix(&prefix).unwrap();
    let parts: Vec<&str> = rest.split(", ").collect();
    assert_eq!(parts.len(), 4, "{}", line);
    let number = |part: &str, label: &str| -> f64 {
        part.strip_prefix(label)
            .and_then(|rest| rest.strip_suffix(" ms"))
            .and_then(|number| number.parse().ok())
            .unwrap_or_else(|| panic!("{:?} is not {:?}<number> ms in {}", part, label, line))
    };
    [
        number(parts[0], ""),
        number(parts[1], "p90 "),
        number(parts[2], "p99 "),
        number(parts[3], "max "),
    ]
}

/// execution: "Frame statistics without an app".
#[test]
fn frame_statistics_without_an_app() {
    let directory = single_file(
        "frame_stats_no_app",
        "import /prism/core\nfun main() { println(1) }\n",
    );
    let output = prism(&["run", "--frame-stats", "main.prism"], &directory);
    let _ = fs::remove_dir_all(&directory);
    assert_eq!(stdout(&output), "1\n");
    assert_eq!(stderr(&output), "");
    assert_eq!(output.status.code(), Some(0));
}

/// execution: "Frame statistics of a headless app".
#[test]
fn frame_statistics_of_a_headless_app() {
    let stderr = counter_frame_stats("frame_stats_headless", "click \"+\"\nframe\n");
    assert!(
        stderr.starts_with("frame stats: frames 1, events 2, passes 2, reloads 0, "),
        "{}",
        stderr
    );
    // The lines every platform gives; the thread's own are checked by
    // `processor_time_of_a_counters_frames`.
    let lines: Vec<String> = report_lines(&stderr)
        .into_iter()
        .filter(|line| !is_thread_line(line))
        .collect();
    assert_eq!(lines.len(), 8, "{}", stderr);
}

/// ui: "Two clicks and one frame".
#[test]
fn two_clicks_and_one_frame() {
    let stderr = counter_frame_stats(
        "frame_stats_two_clicks",
        "click \"+\"\nclick \"+\"\nframe\n",
    );
    assert!(
        stderr.starts_with("frame stats: frames 1, events 4, passes 3, reloads 0, "),
        "{}",
        stderr
    );
}

/// ui: "Paced clicks" (`strong-skipping`, `frame-measurement`): a pause sleeps the program
/// thread outside every frame. The report counts the pause with the time the thread slept, at
/// least the pause's, and no frame holds it; a script without a pause has no such line. The
/// sleep is read from the report, not from how long the process took, which a busy machine
/// changes by more than a short pause.
#[test]
fn paced_clicks() {
    let stderr = counter_frame_stats(
        "paced_clicks_with",
        "click \"+\"\nframe\npause 300\nclick \"+\"\nframe\n",
    );
    assert!(
        stderr.starts_with("frame stats: frames 2, events 4, passes 3, "),
        "{}",
        stderr
    );
    let lines = report_lines(&stderr);
    let pauses = lines
        .iter()
        .find(|line| line.starts_with("pauses "))
        .unwrap_or_else(|| panic!("no pauses line in {}", stderr));
    let asleep: f64 = pauses
        .strip_prefix("pauses 1, ")
        .and_then(|rest| rest.strip_suffix(" ms asleep"))
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("not one pause: {}", pauses));
    assert!(asleep >= 300.0, "{}", pauses);
    assert!(stage_numbers(&lines, "frame")[3] < 300.0, "{}", stderr);
    // The pause comes after the thread's lines and before the allocations.
    let position = lines.iter().position(|line| line == pauses).unwrap();
    assert_eq!(position, lines.len() - 3, "{}", stderr);
    let unpaced = counter_frame_stats(
        "paced_clicks_without",
        "click \"+\"\nframe\nclick \"+\"\nframe\n",
    );
    assert!(!unpaced.contains("pauses "), "{}", unpaced);
}

/// ui: "Dumps are not measured".
#[test]
fn dumps_are_not_measured() {
    let dumps = counter_frame_stats("frame_stats_dumps", "frame\ndump\ndump\n");
    let alone = counter_frame_stats("frame_stats_frame_alone", "frame\n");
    for stderr in [&dumps, &alone] {
        assert!(
            stderr.starts_with("frame stats: frames 1, events 0, passes 1, "),
            "{}",
            stderr
        );
    }
    let allocations = |stderr: &str| {
        report_lines(stderr)
            .into_iter()
            .find(|line| line.starts_with("allocations per frame"))
            .unwrap()
    };
    assert_eq!(allocations(&dumps), allocations(&alone));
}

/// ui: "The lines of a report".
#[test]
fn the_lines_of_a_report() {
    let script = "click \"+\"\nframe\n".repeat(10);
    let stderr = counter_frame_stats("frame_stats_lines", &script);
    let lines = report_lines(&stderr);
    let stages = ["events", "recomposition", "layout", "display list", "frame"];
    assert!(lines[0].starts_with("frames 10, "), "{}", stderr);
    for (line, stage) in lines[1..].iter().zip(stages) {
        assert!(
            line.starts_with(&format!("{} median ", stage)),
            "{:?} is not the {} line",
            line,
            stage
        );
        // Median, 90th and 99th percentile and maximum, in order.
        let numbers = stage_numbers(&lines, stage);
        assert!(
            numbers.windows(2).all(|pair| pair[0] <= pair[1]),
            "{}",
            line
        );
    }
    // Then the thread's own lines, those the platform gives, in their order, and the
    // allocations last.
    let rest = &lines[1 + stages.len()..];
    let thread: Vec<&String> = rest.iter().filter(|line| is_thread_line(line)).collect();
    assert_eq!(rest.len(), thread.len() + 2, "{}", stderr);
    let mut order = THREAD_LINES.iter();
    for line in &thread {
        assert!(
            order.any(|prefix| line.starts_with(prefix)),
            "{:?} is out of order in {}",
            line,
            stderr
        );
    }
    assert!(
        rest[thread.len()].starts_with("allocations per frame median "),
        "{}",
        stderr
    );
    assert!(
        rest[thread.len() + 1].starts_with("live allocations after each frame from "),
        "{}",
        stderr
    );
    assert!(
        !lines
            .iter()
            .any(|line| line.starts_with("reload ") || line.starts_with("pauses ")),
        "{}",
        stderr
    );
}

/// ui: "Processor time of a counter's frames". Where the platform has a clock per thread, the
/// report gives the processor time of the frames after their time, and a frame that slept
/// through a script's pause used no more of it for that.
#[test]
fn processor_time_of_a_counters_frames() {
    let script = "click \"+\"\nframe\npause 100\n".repeat(3);
    let stderr = counter_frame_stats("frame_stats_processor_time", &script);
    let lines = report_lines(&stderr);
    let frame = lines
        .iter()
        .position(|line| line.starts_with("frame median "))
        .unwrap();
    if !cfg!(any(target_os = "macos", target_os = "linux")) {
        assert!(!lines.iter().any(|line| is_thread_line(line)), "{}", stderr);
        return;
    }
    assert!(
        lines[frame + 1].starts_with("frame cpu median "),
        "{}",
        stderr
    );
    let cpu = stage_numbers(&lines, "frame cpu");
    assert!(cpu[0] > 0.0, "{}", stderr);
    // Three pauses of 100 ms lie between the frames: none of their time is processor time of
    // a frame, whose largest holds the first composition.
    assert!(cpu[3] < 100.0, "{}", stderr);
}

/// The median of a report's `frame instructions` line, where the platform counts them.
fn frame_instructions(stderr: &str) -> Option<f64> {
    let lines = report_lines(stderr);
    let line = lines
        .iter()
        .find(|line| line.starts_with("frame instructions median "))?;
    let median = line
        .strip_prefix("frame instructions median ")?
        .split(',')
        .next()?;
    Some(
        median
            .parse()
            .unwrap_or_else(|_| panic!("not a count: {}", line)),
    )
}

/// ui: "The same clicks run the same instructions". Where the platform counts a thread's
/// instructions, the median frame of the same clicks runs the same number of them from one
/// run to the next, within a fiftieth, and within a tenth when the clicks come 20 ms apart
/// instead of one after the other: the count is the program's work, whatever the machine does
/// meanwhile. Measured with the machine busy (load average 20), thirty runs each: the runs of
/// one script differ by 0.03 %, and a pause adds 2 to 6 % to a counter's frame, what reading
/// the thread's counters around it costs.
#[test]
fn the_same_clicks_run_the_same_instructions() {
    let together = "click \"+\"\nframe\n".repeat(30);
    let apart = "click \"+\"\nframe\npause 20\n".repeat(30);
    let first = counter_frame_stats("frame_stats_instructions_first", &together);
    let second = counter_frame_stats("frame_stats_instructions_second", &together);
    let paced = counter_frame_stats("frame_stats_instructions_paced", &apart);
    let (Some(first), Some(second), Some(paced)) = (
        frame_instructions(&first),
        frame_instructions(&second),
        frame_instructions(&paced),
    ) else {
        // The platform does not count them: no report has the line.
        for stderr in [&first, &second, &paced] {
            assert!(!stderr.contains("frame instructions"), "{}", stderr);
        }
        return;
    };
    assert!(first > 0.0);
    assert!(
        (second - first).abs() <= first / 50.0,
        "{} against {} instructions, the same script",
        second,
        first
    );
    assert!(
        (paced - first).abs() <= first / 10.0,
        "{} against {} instructions, paced",
        paced,
        first
    );
}

/// ui: "Allocations of a counter".
#[test]
fn allocations_of_a_counter() {
    let stderr = counter_frame_stats("frame_stats_allocations", "frame\nclick \"+\"\nframe\n");
    let lines = report_lines(&stderr);
    let last_two = &lines[lines.len() - 2..];
    assert!(
        last_two[0].starts_with("allocations per frame median "),
        "{}",
        stderr
    );
    assert!(
        last_two[1].starts_with("live allocations after each frame from "),
        "{}",
        stderr
    );
}

/// code-generation: "Frame statistics count a handler's allocations". The handler's strings
/// and its list are allocated and freed by generated code, through the runtime's allocation
/// functions, which reach the pool without the global allocator and count themselves (D3 of
/// `pool-allocator`).
#[test]
fn frame_statistics_count_a_handlers_allocations() {
    let source = "import /prism/collections/list\nimport /prism/collections/list_of\nimport /prism/compose/material3/button\nimport /prism/compose/material3/text\nimport /prism/compose/runtime/snapshot_state_list\nimport /prism/compose/ui/run_app\nimport /prism/core
fun work() {
    var xs = listOf<String>()
    for (i in 0..<1000) { xs.add(\"s\" + i.toString()) }
}
fun main() { runApp(width = 400, height = 300) { Button(onClick = { work() }) { Text(\"go\") } } }
";
    let directory = single_file("frame_stats_handler_allocations", source);
    write(
        &directory.join("events"),
        "frame\nclick \"go\"\nframe\nclick \"go\"\nframe\n",
    );
    let output = prism(
        &[
            "run",
            "--frame-stats",
            "--headless",
            "--events",
            "events",
            "main.prism",
        ],
        &directory,
    );
    let _ = fs::remove_dir_all(&directory);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let stderr = stderr(&output);
    let lines = report_lines(&stderr);
    let allocations = lines
        .iter()
        .find_map(|line| line.strip_prefix("allocations per frame median "))
        .unwrap_or_else(|| panic!("no allocation line: {}", stderr));
    let count = |text: &str| -> u64 {
        text.split(',')
            .next()
            .and_then(|count| count.parse().ok())
            .unwrap_or_else(|| panic!("no count: {}", allocations))
    };
    // Two of the three frames ran the handler: two allocations per string, the number's text
    // and the concatenation, but for the ten numbers of one digit, whose text is a static
    // string (D7 of `strings-as-objects`), and the list's buffers.
    let median = count(allocations);
    let largest = count(allocations.split("max ").nth(1).unwrap());
    assert!((1990..2100).contains(&median), "{}", stderr);
    assert!((1990..2100).contains(&largest), "{}", stderr);
    // The frees are counted as the allocations are: what the handler allocated is not live
    // after its frame.
    let (smallest, most) = live_allocations(&stderr);
    assert!(most - smallest < 100, "{}", stderr);
}

/// The live allocations of a report's last line, smallest and largest.
fn live_allocations(stderr: &str) -> (u64, u64) {
    let line = report_lines(stderr).pop().unwrap();
    let rest = line
        .strip_prefix("live allocations after each frame from ")
        .unwrap();
    let (smallest, largest) = rest.split_once(" to ").unwrap();
    (smallest.parse().unwrap(), largest.parse().unwrap())
}

/// Runs the counter app of `examples/` headless with `--frame-stats` and `script`, from the
/// examples' workspace.
fn example_counter_frame_stats(test_name: &str, script: &str) -> String {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let directory = temporary_directory(test_name);
    write(&directory.join("events"), script);
    let events = directory.join("events");
    let output = prism(
        &[
            "run",
            "--frame-stats",
            "--headless",
            "--events",
            events.to_str().unwrap(),
            "apps/counter/main.prism",
        ],
        &examples,
    );
    let _ = fs::remove_dir_all(&directory);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "");
    stderr(&output)
}

/// example-apps: "Repeated clicks keep the live allocations constant".
#[test]
fn repeated_clicks_keep_the_live_allocations_constant() {
    let stderr = example_counter_frame_stats(
        "frame_stats_repeated_clicks",
        &"click button 1\nframe\n".repeat(10),
    );
    let (smallest, largest) = live_allocations(&stderr);
    assert!(smallest > 0, "{}", stderr);
    assert_eq!(smallest, largest, "{}", stderr);
}

/// example-apps: "Clicking empty space".
#[test]
fn clicking_empty_space() {
    let script = format!("frame\n{}", "click 300 190\nframe\n".repeat(10));
    let stderr = example_counter_frame_stats("frame_stats_empty_space", &script);
    assert!(
        stderr.contains("frame stats: allocations per frame median 0, "),
        "{}",
        stderr
    );
    assert!(stderr.contains("none in 10 of 11 frames"), "{}", stderr);
}

/// ui: "A script's targets and lines are not the app's allocations". Finding the node a text
/// names allocated once per click, and each line's text was freed as the line ran, so that a
/// button whose handler does nothing seemed to allocate in every frame and the live
/// allocations fell by one per click.
#[test]
fn a_scripts_targets_and_lines_are_not_the_apps_allocations() {
    let source = "import /prism/compose/material3/button\nimport /prism/compose/material3/text\nimport /prism/compose/ui/run_app\nfun main() { runApp(width = 400, height = 300) { Button(onClick = { }) { Text(\"go\") } } }
";
    let directory = single_file("frame_stats_script_targets", source);
    write(
        &directory.join("events"),
        &format!(
            "frame\n{}",
            "click \"go\"\nframe\nclick button\nframe\n".repeat(5)
        ),
    );
    let output = prism(
        &[
            "run",
            "--frame-stats",
            "--headless",
            "--events",
            "events",
            "main.prism",
        ],
        &directory,
    );
    let _ = fs::remove_dir_all(&directory);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let stderr = stderr(&output);
    assert!(
        stderr.contains("frame stats: allocations per frame median 0, "),
        "{}",
        stderr
    );
    assert!(stderr.contains("none in 10 of 11 frames"), "{}", stderr);
    let (smallest, largest) = live_allocations(&stderr);
    assert!(smallest > 0, "{}", stderr);
    assert_eq!(smallest, largest, "{}", stderr);
}

/// example-apps: "Typing into the field of a thousand items skips every row" (`strong-skipping`
/// D6): the rows skip without allocating, since the key lambdas borrow the versions they
/// capture and keep their environments in the creating frame. A frame allocates only what the
/// text field's change does, never one environment per row.
#[test]
fn typing_into_the_field_of_a_thousand_items_skips_every_row_without_allocating() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let directory = temporary_directory("typing_allocations");
    let events = directory.join("events");
    write(
        &events,
        &format!(
            "click textfield\nframe\n{}",
            "type \"a\"\nframe\n".repeat(10)
        ),
    );
    let output = prism(
        &[
            "run",
            "--frame-stats",
            "--headless",
            "--events",
            events.to_str().unwrap(),
            "apps/todo/large.prism",
        ],
        &examples,
    );
    let _ = fs::remove_dir_all(&directory);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let stderr = stderr(&output);
    let median: u64 = stderr
        .lines()
        .find_map(|line| line.strip_prefix("frame stats: allocations per frame median "))
        .and_then(|rest| rest.split(',').next())
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("no allocations line in {}", stderr));
    assert!(median < 100, "{}", stderr);
}

/// example-apps: "Resizing a thousand items allocates nothing" (`layout-primitive`): each
/// resize lays out the 1,000-item app in full, through the containers' measure policies and the
/// measurables lent to them, and no frame after the first allocates.
#[test]
fn resizing_a_thousand_items_allocates_nothing() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let directory = temporary_directory("resizing_allocations");
    let events = directory.join("events");
    write(
        &events,
        &format!(
            "frame\n{}",
            "resize 801 600\nframe\nresize 800 600\nframe\n".repeat(10)
        ),
    );
    let output = prism(
        &[
            "run",
            "--frame-stats",
            "--headless",
            "--events",
            events.to_str().unwrap(),
            "apps/todo/large.prism",
        ],
        &examples,
    );
    let _ = fs::remove_dir_all(&directory);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let stderr = stderr(&output);
    assert!(
        stderr.contains("frame stats: allocations per frame median 0, "),
        "{}",
        stderr
    );
    assert!(stderr.contains("none in 20 of 21 frames"), "{}", stderr);
}

/// The declarations of the code-generation scenarios of `operator-conventions`: a `User` whose
/// `equals` compares ids, inside a `Team`.
const USER_WITH_EQUALS: &str = "struct User { val id: Int, val name: String }\n\
     operator fun User.equals(other: &User): Bool = id == other.id\n\
     struct Team { val lead: User, val size: Int }\n";

/// code-generation: "Equality expansion calling equals" (`operator-conventions`): `same`
/// compares `size` inline and calls `User.equals` through its slot for `lead`, and compares no
/// string.
#[test]
fn equality_expansion_calling_equals() {
    let directory = single_file(
        "equality_calling_equals",
        &format!(
            "{}fun same(a: &Team, b: &Team): Bool = a == b\nfun main() {{}}\n",
            USER_WITH_EQUALS
        ),
    );
    let output = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let dump = stdout(&output);
    let same = function_ir(&dump, "main::same");
    assert!(
        same.contains("symbol %\"main::main.User.equals#slot\"") && calls_user_code(same),
        "{}",
        same
    );
    assert!(!same.contains("prism_rt_string_equals"), "{}", same);
    assert!(same.contains("icmp eq"), "{}", same);
}

/// code-generation: "List search calling equals" (`operator-conventions`): the index-of glue of
/// `List<User>` calls `User.equals` for each element.
#[test]
fn list_search_calling_equals() {
    let directory = single_file(
        "list_search_calling_equals",
        &format!(
            "{}fun has(xs: &List<User>, u: &User): Bool = xs.contains(u)\nfun main() {{}}\n",
            USER_WITH_EQUALS
        ),
    );
    let output = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let dump = stdout(&output);
    let glue = function_ir(&dump, "main#indexOf(List<main::User>)");
    assert!(
        glue.contains("symbol %\"main::main.User.equals#slot\"") && calls_user_code(glue),
        "{}",
        glue
    );
    assert!(!glue.contains("prism_rt_string_equals"), "{}", glue);
}

// --- Drop and clone hooks (drop-and-clone-hooks)

/// code-generation: "Drop glue calls the hook through its slot".
#[test]
fn drop_glue_calls_the_hook_through_its_slot() {
    let directory = single_file(
        "drop_hook_slot",
        "struct Session { val id: Int, val name: String }\noperator mut fun Session.drop() {}\nfun f(s: Session) {}\n",
    );
    let output = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let dump = stdout(&output);
    let glue = function_ir(&dump, "main#drop(main::Session)");
    let slot = glue
        .find("symbol %\"main::main.Session.drop#slot\"")
        .unwrap_or_else(|| panic!("no hook slot in\n{}", glue));
    let hook = glue
        .find("call_indirect")
        .or_else(|| {
            let protected = glue.lines().find_map(|line| {
                let (reference, rest) = line.trim().split_once(" = ")?;
                rest.starts_with("%\"prism_rt_protected_call")
                    .then(|| reference.to_string())
            })?;
            glue.find(&format!("call {}(", protected))
        })
        .unwrap_or_else(|| panic!("no hook call in\n{}", glue));
    let reference = glue
        .lines()
        .find_map(|line| {
            let (reference, rest) = line.trim().split_once(" = ")?;
            rest.starts_with("%\"prism_rt_object_release_at\"")
                .then(|| reference.to_string())
        })
        .unwrap_or_else(|| panic!("no string drop declared in\n{}", glue));
    let string = glue
        .find(&format!("call {}(", reference))
        .unwrap_or_else(|| panic!("no string drop in\n{}", glue));
    assert!(slot < hook && hook < string, "{}", glue);
    let f = function_ir(&dump, "main::f");
    assert!(f.contains("%\"main#drop(main::Session)\""), "{}", f);
    assert!(!f.contains("call_indirect"), "{}", f);
}

/// code-generation: "An importer's glue calls the hook of an imported type".
#[test]
fn an_importer_s_glue_calls_the_hook_of_an_imported_type() {
    let directory = temporary_directory("importer_hook_glue");
    write(
        &directory.join("lib/net.prism"),
        "package lib\npublic struct Session(val id: Int)\noperator mut fun Session.drop() {}\n",
    );
    write(
        &directory.join("app/main.prism"),
        "package app\nimport /lib/net\nfun f(s: Session) {}\n",
    );
    let output = prism(&["dump-clif", "app/main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let dump = stdout(&output);
    let glue = function_ir(&dump, "app/main#drop(lib/net::Session)");
    assert!(
        glue.contains("symbol %\"lib/net::lib/net.Session.drop#slot\""),
        "{}",
        glue
    );
    assert!(calls_user_code(glue), "{}", glue);
}

/// code-generation: "Clone glue calls a generic type's clone hook instance".
#[test]
fn clone_glue_calls_a_generic_type_s_clone_hook_instance() {
    let directory = single_file(
        "generic_clone_hook_glue",
        "import /prism/core\nstruct Owned<T> : Clone { val v: T }\noperator fun <T : Clone> Owned<T>.clone(): Owned<T> = Owned(v.clone())\nfun f(o: &Owned<String>): Owned<String> = o.clone()\n",
    );
    let output = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let dump = stdout(&output);
    let glue = function_ir(&dump, "main#clone(main::Owned<String>)");
    assert!(
        glue.contains("symbol %\"main::main.Owned.clone<String>#slot\""),
        "{}",
        glue
    );
    assert!(calls_user_code(glue), "{}", glue);
    let output = prism(&["dump-clif", "--instances", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    function_ir(&stdout(&output), "main::main.Owned.clone<String>");
}

/// execution: "Without the check a top-level value runs no hook".
#[test]
fn without_the_check_a_top_level_value_runs_no_hook() {
    let directory = single_file(
        "top_level_hook_unchecked",
        "import /prism/core\nstruct Noisy { val name: String }\noperator mut fun Noisy.drop() { println(\"drop \" + name) }\nval GLOBAL: Noisy = Noisy(\"global\")\nfun main() { println(GLOBAL.name) }\n",
    );
    let output = prism(&["run", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "global\n");
    assert_eq!(stderr(&output), "");
}

/// compilation-and-abi: "Annotations change the ABI hash" (`compose-library-in-prism` D12):
/// `@Keeper` is part of a library struct's ABI entry, hashed and printed.
#[test]
fn annotations_change_the_abi_hash() {
    let hash_and_text = |name: &str, source: &str| {
        let directory = single_file(name, source);
        let output = prism(&["abi", "main.prism"], &directory);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let text = stdout(&output);
        let hash = text
            .lines()
            .find_map(|line| line.strip_prefix("ABI Hash: "))
            .expect("an ABI hash")
            .to_string();
        (hash, text)
    };
    let (keeper_hash, keeper) = hash_and_text(
        "annotated_keeper",
        "package prism\n@Keeper public struct H(private val n: Int)\n",
    );
    let (plain_hash, plain) = hash_and_text(
        "plain_keeper",
        "package prism\npublic struct H(private val n: Int)\n",
    );
    assert_ne!(keeper_hash, plain_hash);
    assert!(keeper.contains("  @Keeper public struct H"), "{}", keeper);
    assert!(plain.contains("  public struct H"), "{}", plain);
    assert!(!plain.contains("@Keeper"), "{}", plain);
    let (driving_hash, driving) = hash_and_text(
        "annotated_driver",
        "package prism\n@DrivesComposition public fun drive(): Unit {}\n",
    );
    let (_, explicit) = hash_and_text(
        "explicit_groups",
        "package prism\n@ExplicitGroupsComposable public compose fun G(): Unit {}\n",
    );
    let (plain_composable_hash, _) = hash_and_text(
        "plain_composable",
        "package prism\npublic compose fun G(): Unit {}\n",
    );
    let (plain_driver_hash, _) = hash_and_text(
        "plain_driver",
        "package prism\npublic fun drive(): Unit {}\n",
    );
    assert_ne!(driving_hash, plain_driver_hash);
    assert!(
        driving.contains("  @DrivesComposition public fun drive(): Unit"),
        "{}",
        driving
    );
    // `@ExplicitGroupsComposable` changes only its own body's lowering (D5).
    let explicit_hash = explicit
        .lines()
        .find_map(|line| line.strip_prefix("ABI Hash: "))
        .unwrap();
    assert_eq!(explicit_hash, plain_composable_hash);
}

/// code-generation: "The drop glue of a composition calls its hook" (`compose-library-in-prism`
/// D6, D13): `Composition` is disposed by its drop hook, called through its slot from drop glue
/// like any hooked type's, with no special case in the backend.
#[test]
fn the_drop_glue_of_a_composition_calls_its_hook() {
    let directory = single_file(
        "composition_drop_glue",
        "import /prism/compose/runtime/composition\n\nstruct Screen { val c: Composition }\n\nfun f(s: Screen) {}\n",
    );
    let output = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let dump = stdout(&output);
    let glue = |name: &str| {
        let start = dump
            .find(&format!("function {}\n", name))
            .unwrap_or_else(|| panic!("no {} in\n{}", name, dump));
        let rest = &dump[start..];
        rest[..rest.find("\n}\n").unwrap_or(rest.len())].to_string()
    };
    let screen = glue("main#drop(main::Screen)");
    assert!(
        screen.contains("%\"main#drop(prism/compose/runtime/composition::Composition)\""),
        "{}",
        screen
    );
    let composition = glue("main#drop(prism/compose/runtime/composition::Composition)");
    assert!(
        composition.contains("prism/compose/runtime/composition.Composition.drop#slot")
            && calls_user_code(&composition),
        "{}",
        composition
    );
    assert!(!dump.contains("prism_compose_dispose"), "{}", dump);
}

// Words in the IR dump (`uniform-words`).

/// The IR of `symbol` in `dump` from its first block on: the declarations of its imports,
/// which name every function it may call, are left out.
fn function_blocks<'a>(dump: &'a str, symbol: &str) -> &'a str {
    let ir = function_ir(dump, symbol);
    &ir[ir.find("block0").expect("a first block")..]
}

/// The body of the block of `ir` that holds `needle`: from its header to the next blank line.
fn block_holding<'a>(ir: &'a str, needle: &str) -> &'a str {
    let at = ir
        .find(needle)
        .unwrap_or_else(|| panic!("no {} in\n{}", needle, ir));
    let start = ir[..at].rfind("\nblock").map_or(0, |start| start + 1);
    let end = ir[at..].find("\n\n").map_or(ir.len(), |end| at + end);
    &ir[start..end]
}

/// code-generation: "Signatures over words" (D4 of `uniform-words`): an `Any` and an `Any?`
/// are passed and returned by value as 64-bit integers.
#[test]
fn signatures_over_words() {
    let dump = clif_of(
        "word_signatures",
        &[],
        "fun pick(a: Any, b: Any?): Any? = b\n",
    );
    let line = signature_line(&dump, "main::pick");
    assert!(line.contains("\"main::pick\"(i64, i64) -> i64"), "{}", line);
}

/// code-generation: "Boxing in the IR dump" (D6 of `uniform-words`): an immediate kind is
/// shifted and tagged in place, a 64-bit number is boxed by one runtime call that takes a
/// location record, a share is the word, and a nullable with a tag byte gives 0 where its tag
/// is 0.
#[test]
fn boxing_in_the_ir_dump() {
    let dump = clif_of(
        "word_boxing",
        &[],
        "fun b(x: Boolean): Any = x\nfun c(x: Char): Any = x\nfun d(x: Double): Any = x\n\
         fun s(x: Rc<Double>): Any = x\nfun n(x: Char?): Any? = x\n",
    );
    // `b` and `c`: the parameter, extended, shifted left by 32, or the tag; nothing is called
    // but the stack check's cold path.
    for (symbol, tag) in [("main::b", 5), ("main::c", 17)] {
        let ir = function_ir(&dump, symbol);
        assert!(!ir.contains("prism_rt_box"), "{}", ir);
        let tagged = block_holding(function_blocks(&dump, symbol), "ishl");
        assert!(tagged.contains("uextend.i64"), "{}", tagged);
        assert!(tagged.contains("iconst.i64 32"), "{}", tagged);
        assert!(
            tagged.contains(&format!("iconst.i64 {}\n", tag)),
            "{}",
            tagged
        );
        assert!(tagged.contains(" = bor "), "{}", tagged);
        assert!(!tagged.contains("call"), "{}", tagged);
    }
    // `d`: one call of the runtime, with the number and the address of a location record.
    let d = function_ir(&dump, "main::d");
    assert!(calls_directly(d, "prism_rt_box_double"), "{}", d);
    assert!(d.contains("symbol %\"main#location0\""), "{}", d);
    let record = d
        .lines()
        .find_map(|line| {
            let (name, rest) = line.trim().split_once(" = ")?;
            (rest == "symbol %\"main#location0\"").then(|| name.to_string())
        })
        .expect("the location record");
    let call = block_holding(
        function_blocks(&dump, "main::d"),
        &format!("symbol_value.i64 {}", record),
    );
    assert_eq!(
        call.matches(&call_of(d, "prism_rt_box_double")).count(),
        1,
        "{}",
        call
    );
    assert!(!d.contains("prism_rt_box_long"), "{}", d);
    // `s` returns its parameter: a share is the word.
    let s = function_blocks(&dump, "main::s");
    assert!(
        !function_ir(&dump, "main::s").contains("prism_rt_box"),
        "{}",
        s
    );
    assert!(!s.contains("ishl"), "{}", s);
    // `n`: the tag byte is tested, and 0 goes to the join on the path where it is 0.
    let n = function_blocks(&dump, "main::n");
    let test = block_holding(n, "load.i8");
    assert!(test.contains("iconst.i64 0"), "{}", test);
    assert!(test.contains("brif"), "{}", test);
    assert!(n.contains("iconst.i64 17"), "{}", n);
    assert!(
        !function_ir(&dump, "main::n").contains("prism_rt_box"),
        "{}",
        n
    );
}

/// code-generation: "Counting a word in the IR dump" (D10 of `uniform-words`): a clone adds
/// one reference in place, and a drop calls the runtime's release of an object, each on a
/// path taken only when the word is a reference; no unit generates drop or clone glue for
/// `Any`.
#[test]
fn counting_a_word_in_the_ir_dump() {
    let dump = clif_of(
        "word_counts",
        &[],
        "fun f(x: &Any): Any { val y = x.clone(); return y }\nfun g(x: Any) {}\n",
    );
    let f = function_blocks(&dump, "main::f");
    // The test of the word: rotated right by one bit, it is positive only for a reference,
    // whose bit 0 is clear and which is not 0.
    let test = block_holding(f, "rotr");
    assert!(test.contains("icmp sgt"), "{}", test);
    assert!(test.contains("brif"), "{}", test);
    // The count word, 16 bytes before the address, plus one reference, in the block the
    // branch leads to.
    let retain = block_holding(f, "0x0001_0000\n");
    assert!(retain.contains("load.i64 notrap aligned"), "{}", retain);
    assert!(retain.contains("-16"), "{}", retain);
    assert!(retain.contains("iadd"), "{}", retain);
    assert!(retain.contains("store notrap aligned"), "{}", retain);
    assert!(!retain.contains("rotr"), "{}", retain);
    assert!(f.find("rotr").unwrap() < f.find("0x0001_0000\n").unwrap());
    assert!(!function_ir(&dump, "main::f").contains("prism_rt_word_clone_at"));
    // `g`: the same test, then one call of the object release entry with the parameter, in
    // the block the branch leads to. `null` and an immediate take the other branch.
    let g = function_ir(&dump, "main::g");
    assert!(calls_directly(g, "prism_rt_object_release"), "{}", g);
    assert!(!g.contains("prism_rt_word_release"), "{}", g);
    let g_blocks = function_blocks(&dump, "main::g");
    let test = block_holding(g_blocks, "rotr");
    assert!(
        test.contains("icmp sgt") && test.contains("brif"),
        "{}",
        test
    );
    assert!(!test.contains("call"), "{}", test);
    let import = " = %\"prism_rt_object_release\" ";
    let release_entry = g
        .lines()
        .find_map(|line| Some(line.trim().split_once(import)?.0.to_string()))
        .expect("the release entry is imported");
    let release_call = format!("call {}(v", release_entry);
    let release = block_holding(g_blocks, &release_call);
    assert!(!release.contains("rotr"), "{}", release);
    assert_eq!(g_blocks.matches(&release_call).count(), 1, "{}", g);
    let headers = function_headers(&dump);
    assert!(
        !headers
            .iter()
            .any(|header| header.contains("#drop(Any") || header.contains("#clone(Any")),
        "{:?}",
        headers
    );
}

/// code-generation: "Glue of a list of words" (D10 of `uniform-words`): the glue of a list
/// of words calls the runtime's entries for each element, and no glue of `Any`.
#[test]
fn glue_of_a_list_of_words() {
    let dump = clif_of(
        "word_list_glue",
        &[],
        "fun f(xs: List<Any?>): List<Any?> = xs.clone()\n",
    );
    let clone = function_ir(&dump, "main#clone(List<Any?>)");
    assert!(calls_directly(clone, "prism_rt_word_clone_at"), "{}", clone);
    let drop = function_ir(&dump, "main#drop(List<Any?>)");
    assert!(calls_directly(drop, "prism_rt_word_release_at"), "{}", drop);
    for ir in [clone, drop] {
        assert!(!ir.contains("#clone(Any"), "{}", ir);
        assert!(!ir.contains("#drop(Any"), "{}", ir);
    }
    let headers = function_headers(&dump);
    assert_eq!(
        headers
            .iter()
            .filter(|header| header.contains('#'))
            .collect::<Vec<_>>(),
        [&"main#clone(List<Any?>)", &"main#drop(List<Any?>)"],
        "{:?}",
        headers
    );
}

/// code-generation: "Comparing words in the IR dump" (D11 of `uniform-words`): `==` on two
/// words loads them and calls the runtime once, with no glue and no test of its own.
#[test]
fn comparing_words_in_the_ir_dump() {
    let dump = clif_of(
        "word_equality",
        &[],
        "fun f(a: &Any, b: &Any?): Boolean = a == b\n",
    );
    let f = function_ir(&dump, "main::f");
    assert!(calls_directly(f, "prism_rt_word_equals"), "{}", f);
    let compare = block_holding(
        function_blocks(&dump, "main::f"),
        &call_of(f, "prism_rt_word_equals"),
    );
    assert_eq!(
        compare.matches("load.i64 notrap aligned").count(),
        2,
        "{}",
        compare
    );
    assert_eq!(compare.matches("call ").count(), 1, "{}", compare);
    assert!(!compare.contains("brif"), "{}", compare);
    assert!(!f.contains("#equals("), "{}", f);
    assert_eq!(function_headers(&dump), ["main::f"]);
}

/// code-generation: "Unboxing in the IR dump" (D7 of `uniform-words`): an immediate kind is
/// tested by the low half of the word and read by a shift; a box is tested as a reference
/// before its header is loaded, then by the address of the runtime's descriptor; and the cast
/// error is raised from a cold block of its own.
#[test]
fn unboxing_in_the_ir_dump() {
    let dump = clif_of(
        "word_unboxing",
        &[],
        "fun c(x: Any): Char = x as Char\nfun d(x: &Any?): Double = x as Double\n",
    );
    // `c`: the low 32 bits compared with the tag of `Char`, 17, and the word shifted right.
    let c = function_blocks(&dump, "main::c");
    let test = block_holding(c, "ireduce.i32");
    assert!(test.contains("iconst.i32 17"), "{}", test);
    assert!(test.contains("icmp eq"), "{}", test);
    assert!(test.contains("brif"), "{}", test);
    let read = block_holding(c, "ushr");
    assert!(read.contains("iconst.i64 32"), "{}", read);
    // Nothing is loaded through the word to unbox it: it has no header. The count word is
    // read only by the release of the parameter, in line after the word's test for a
    // reference (`kotlin-collections`).
    assert!(!c.contains("-8\n"), "{}", c);
    for block in c.split("\n\n").filter(|block| block.contains("-16\n")) {
        assert!(
            block.contains("icmp uge") || block.contains("iconst.i64 -65536"),
            "{}",
            block
        );
        assert!(
            !block.contains("ireduce.i32") && !block.contains("ushr"),
            "{}",
            block
        );
    }
    assert!(c.find("ireduce.i32").unwrap() < c.find("ushr").unwrap());

    // `d`: the word is loaded from the borrow, tested for a reference (not 0 and bit 0
    // clear: positive once rotated right by one bit), and only then is the descriptor word,
    // 8 bytes before the address, loaded and compared with the runtime's descriptor.
    let d_ir = function_ir(&dump, "main::d");
    assert!(
        d_ir.contains("symbol %\"prism_rt_double_descriptor\""),
        "{}",
        d_ir
    );
    let d = function_blocks(&dump, "main::d");
    let test = block_holding(d, "rotr");
    assert!(test.contains("icmp sgt"), "{}", test);
    assert!(test.contains("brif"), "{}", test);
    assert!(!test.contains("-8"), "{}", test);
    let header = block_holding(d, "-8\n");
    assert!(header.contains("load.i64 notrap aligned"), "{}", header);
    assert!(header.contains("symbol_value.i64"), "{}", header);
    assert!(header.contains("icmp eq"), "{}", header);
    assert!(!header.contains("rotr"), "{}", header);
    let number = block_holding(d, "load.f64");
    assert!(
        !number.contains("rotr") && !number.contains("-8"),
        "{}",
        number
    );
    assert!(d.find("rotr").unwrap() < d.find("-8\n").unwrap());
    assert!(d.find("-8\n").unwrap() < d.find("load.f64").unwrap());

    // Each raises the cast error only from a cold block of its own, which ends in a trap (D9
    // of `error-unwinding`).
    let entry = "prism_rt_raise_class_cast";
    for symbol in ["main::c", "main::d"] {
        let ir = function_ir(&dump, symbol);
        assert!(calls_directly(ir, entry), "{}", ir);
        let call = call_of(ir, entry);
        let blocks = function_blocks(&dump, symbol);
        let failure = block_holding(blocks, &call);
        assert!(
            failure.lines().next().unwrap().ends_with("cold:"),
            "{}",
            failure
        );
        assert!(failure.contains("trap user1"), "{}", failure);
        assert_eq!(blocks.matches(&call).count(), 1, "{}", blocks);
    }
}

/// code-generation: "Casting to a share in the IR dump" (D7 of `uniform-words`): the header's
/// descriptor word is compared with the unit's own descriptor of the contents, the runtime is
/// asked only where they differ, and the word itself is the share: no count changes. The
/// operand is a call's result, since a word place is shared before it is cast (D10 of
/// `generic-classes`).
#[test]
fn casting_to_a_share_in_the_ir_dump() {
    let dump = clif_of(
        "word_share_cast",
        &[],
        "struct Todo { val id: Int }\nfun make(): Any = Rc(Todo(1))\nfun f(): Rc<Todo> = make() as Rc<Todo>\n",
    );
    let f_ir = function_ir(&dump, "main::f");
    assert!(
        f_ir.contains("symbol %\"main#type(main::Todo)\""),
        "{}",
        f_ir
    );
    assert!(calls_directly(f_ir, "prism_rt_word_is"), "{}", f_ir);
    let f = function_blocks(&dump, "main::f");
    // The test for a reference, then the descriptor word against the unit's own record.
    let header = block_holding(f, "-8\n");
    assert!(header.contains("symbol_value.i64"), "{}", header);
    assert!(header.contains("icmp eq"), "{}", header);
    assert!(f.find("rotr").unwrap() < f.find("-8\n").unwrap());
    // The out-of-line test: a cold block, reached from the comparison alone.
    let test = call_of(f_ir, "prism_rt_word_is");
    let other = block_holding(f, &test);
    assert!(
        other.lines().next().unwrap().ends_with("cold:"),
        "{}",
        other
    );
    assert_eq!(f.matches(&test).count(), 1, "{}", f);
    assert!(f.find("icmp eq").unwrap() < f.find(&test).unwrap());
    // The parameter is returned, and no count word is written, on the path that does not
    // fail.
    assert!(!hot(f_ir).contains("0x0001_0000"), "{}", f);
    assert!(!hot(f_ir).contains("store"), "{}", f);
    assert!(
        calls_of(hot(f_ir), "prism_rt_object_release").is_empty(),
        "{}",
        f_ir
    );
    assert!(!f_ir.contains("prism_rt_object_retain"), "{}", f_ir);
}

/// code-generation: "A safe cast in the IR dump" (D7 of `uniform-words`): a failed safe cast
/// releases the word it consumed and gives 0; it never raises the cast error.
#[test]
fn a_safe_cast_in_the_ir_dump() {
    let dump = clif_of(
        "word_safe_cast",
        &[],
        "struct Todo { val id: Int }\nfun make(): Any = Rc(Todo(1))\nfun f(): Rc<Todo>? = make() as? Rc<Todo>\n",
    );
    let f_ir = function_ir(&dump, "main::f");
    assert!(calls_directly(f_ir, "prism_rt_object_release"), "{}", f_ir);
    assert!(!f_ir.contains("prism_rt_raise_class_cast"), "{}", f_ir);
    let f = function_blocks(&dump, "main::f");
    // The path where the test fails: the release of the parameter, when it is a reference,
    // then 0 to the join.
    let release = f_ir
        .lines()
        .find_map(|line| {
            let (name, _) = line.trim().split_once(" = %\"prism_rt_object_release\" ")?;
            Some(name.to_string())
        })
        .expect("the release entry");
    // Released in line, the runtime called on the cold path where the count was one
    // (`kotlin-collections`), then 0 to the join.
    let call = format!("call {}(", release);
    assert_eq!(f.matches(&call).count(), 1, "{}", f);
    assert_eq!(hot(f).matches(&call).count(), 0, "{}", f);
    let after = &f[f.find(&call).unwrap()..];
    assert!(after.contains("iconst.i64 0"), "{}", after);
    // The word is tested twice: for the share, and for a reference before its release.
    assert_eq!(hot(f).matches("rotr").count(), 2, "{}", f);
    // The other path gives the parameter itself.
    assert!(!f.contains("0x0001_0000"), "{}", f);
}

/// code-generation: "Signatures over every number type" (D1 of `numeric-tower`).
#[test]
fn signatures_over_every_number_type() {
    let directory = single_file(
        "number-signatures",
        "fun h(b: Byte, s: Short, l: Long, x: Float): Long = l\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let h = function_ir(&dump, "main::h");
    // Calls carry no error (D2 of `error-unwinding`).
    let results = "i64";
    assert!(
        h.starts_with(&format!(
            "function %\"main::h\"(i8 uext, i16, i64, f32) -> {} ",
            results
        )),
        "{}",
        h
    );
}

/// code-generation: "A Byte printed through the 64-bit entry" (D10 of `numeric-tower`): the
/// backend sign-extends what it passes `prism_rt_print_int`.
#[test]
fn a_byte_printed_through_the_64_bit_entry() {
    let directory = single_file(
        "byte-print",
        "import /prism/core\nfun main() { val b: Byte = -3; println(b) }\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let main = function_ir(&dump, "main::main");
    let extended = main
        .lines()
        .find(|line| line.contains("sextend.i64"))
        .and_then(|line| line.trim().split(' ').next())
        .unwrap_or_else(|| panic!("nothing is sign-extended in\n{}", main));
    assert!(
        main.lines()
            .any(|line| line.contains("call ") && line.contains(&format!("({})", extended))),
        "{} is not passed to a call in\n{}",
        extended,
        main
    );
    let run = prism(&["run", "main.prism"], &directory);
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "-3\n");
}

/// code-generation: "A virtual call in the IR dump" (D9 of `interfaces-and-inheritance`).
#[test]
fn a_virtual_call_in_the_ir_dump() {
    let directory = single_file(
        "virtual-call-ir",
        "public open class Shape { open fun area(): Int = 0; fun fixed(): Int = 1 }\nfun f(s: Shape): Int = s.area() + s.fixed()\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let f = function_ir(&dump, "main::f");
    let lines: Vec<&str> = f.lines().map(str::trim).collect();
    let header = lines
        .iter()
        .position(|line| line.ends_with("-8") && line.contains("load.i64"))
        .unwrap_or_else(|| panic!("no load of the descriptor in\n{}", f));
    assert!(
        lines[header + 1].contains("load.i64") && lines[header + 1].ends_with("+216"),
        "{}",
        f
    );
    assert!(lines[header + 2].contains("load.i64"), "{}", f);
    assert!(lines[header + 3].contains("call_indirect"), "{}", f);
    assert!(f.contains("main.Shape.fixed#slot"), "{}", f);
    assert!(!f.contains("main.Shape.area#slot"), "{}", f);
}

/// code-generation: "Tests in the IR dump" (D16 of `interfaces-and-inheritance`): a class
/// value's test reads its display, a word's tests the word first, and none calls the runtime.
#[test]
fn tests_in_the_ir_dump() {
    let directory = single_file(
        "tests-ir",
        "interface Named\nopen class Shape\nclass Circle : Shape(), Named\nfun f(s: Shape, a: Any?): Boolean = s is Circle || a is Shape || a is Named\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let f = function_ir(&dump, "main::f");
    let lines: Vec<&str> = f.lines().map(str::trim).collect();
    // The test of `s`: its descriptor, entry 1 of the display, one comparison.
    let header = lines
        .iter()
        .position(|line| line.ends_with("-8") && line.contains("load.i64"))
        .unwrap_or_else(|| panic!("no load of a descriptor in\n{}", f));
    assert!(lines[header + 1].ends_with("+136"), "{}", f);
    assert!(lines[header + 2].contains("iconst.i64"), "{}", f);
    assert!(lines[header + 3].contains("icmp eq"), "{}", f);
    // The tests of `a` test the word before loading through it.
    assert!(f.contains("rotr"), "no test of bit 0 in\n{}", f);
    assert!(
        !f.contains("call fn") || !f.contains("prism_rt_class_is"),
        "{}",
        f
    );
    assert!(!dump.contains("prism_rt_word_is"), "{}", f);
}

/// code-generation: "Equality in the IR dump" (D15 of `interfaces-and-inheritance`): `==` on
/// a final class without an override compares words; on an open class it reads the equality
/// entry and calls position 0 where it is set.
#[test]
fn equality_in_the_ir_dump() {
    let directory = single_file(
        "equality-ir",
        "class Leaf(val id: Int)\npublic open class Node(val id: Int)\nfun f(a: Leaf, b: Leaf, c: Node, d: Node): Boolean = a == b || c == d\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let f = &without_shadow_frame(function_ir(&dump, "main::f"));
    assert_eq!(
        f.matches("+32").count(),
        1,
        "one load of an equality entry in\n{}",
        f
    );
    assert_eq!(
        f.matches("+192").count(),
        1,
        "one load of position 0 in\n{}",
        f
    );
    // The override is called through the protected call (D10 of `error-unwinding`), and an
    // error it raises is raised again (D9 of `kotlin-collections`).
    let protected = f
        .lines()
        .find(|line| line.contains("= %\"prism_rt_protected_call2\""))
        .and_then(|line| line.split_whitespace().next())
        .map_or(0, |function| {
            f.matches(&format!("call {}(", function)).count()
        });
    assert_eq!(f.matches("call_indirect").count() + protected, 1, "{}", f);
    assert!(f.contains("icmp eq"), "{}", f);
}

/// code-generation: "An interface call in the IR dump" (D9 of `interfaces-and-inheritance`).
#[test]
fn an_interface_call_in_the_ir_dump() {
    let directory = single_file(
        "interface-call-ir",
        "public interface Named { fun id(): Int }\nfun f(n: Named): Int = n.id()\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let f = function_ir(&dump, "main::f");
    assert!(f.contains("+56"), "no directory word in\n{}", f);
    assert!(f.contains("call_indirect"), "{}", f);
    // The descriptor of an immediate and the failed cast are reached from cold blocks only.
    let cold_only: Vec<String> = f
        .lines()
        .map(str::trim)
        .filter(|line| {
            line.contains("prism_rt_word_descriptor") || line.contains("prism_rt_raise_class_cast")
        })
        .filter_map(|line| line.split(' ').next().map(|name| format!("call {}(", name)))
        .collect();
    assert_eq!(cold_only.len(), 2, "{}", f);
    let mut cold = false;
    for line in f.lines().map(str::trim) {
        if line.starts_with("block") {
            cold = line.contains("cold");
        }
        if cold_only.iter().any(|call| line.contains(call.as_str())) {
            assert!(cold, "a call outside a cold block: {}\n{}", line, f);
        }
    }
}

/// generics: "No instance of a generic class" (D2, D11 and D17 of `generic-classes`): a generic
/// class used at `Int`, `Long`, `String`, a class and a nullable has one compiled body per
/// member and one descriptor, and no instance names it.
#[test]
fn no_instance_of_a_generic_class() {
    let directory = single_file(
        "generic_class_once",
        "import /prism/core\nclass Box<T>(val value: T) { fun get(): T = value }\nclass Pet(val id: Int)\nfun main() { println(Box(4).get() + 1); println(Box(5L).value * 2L); val n: Box<Int?> = Box(null); println(n.value ?: 7); println(Box(Pet(3)).get().id); println(Box(\"hi\").value.length) }\n",
    );
    let instances = prism(&["dump-clif", "--instances", "main.prism"], &directory);
    assert_eq!(instances.status.code(), Some(0), "{}", stderr(&instances));
    assert!(
        !stdout(&instances).contains("Box"),
        "an instance names Box:\n{}",
        stdout(&instances)
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let text = stdout(&dump);
    let bodies = text
        .lines()
        .filter(|line| line.starts_with("function main::main.Box.get"))
        .count();
    assert_eq!(bodies, 1, "{}", text);
    let constructors = text
        .lines()
        .filter(|line| {
            *line == "function main::Box" || line.starts_with("function main#drop(main::Box")
        })
        .count();
    // One constructor and one drop glue, whatever the arguments.
    assert_eq!(constructors, 2, "{}", text);
}

/// code-generation: "An override in the generic form" and "A thunk between a class and a
/// generic interface" (D9 of `generic-classes`): an override of a member declared with a type
/// parameter takes words, and a class that joins two forms has a thunk taking the words.
#[test]
fn an_override_in_the_generic_form() {
    let directory = single_file(
        "override_generic_form",
        "fun interface Comparator<in T> { fun compare(a: T, b: T): Int }\nclass Descending : Comparator<Int> { override fun compare(a: Int, b: Int): Int = b - a }\nopen class IntOrder { open fun compare(a: Int, b: Int): Int = a - b }\nopen class Reversed : IntOrder(), Comparator<Int> { override fun compare(a: Int, b: Int): Int = b - a }\nfun main() {}\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let text = stdout(&dump);
    let signature = |symbol: &str| {
        text.lines()
            .find(|line| line.starts_with(&format!("function %\"{}\"(", symbol)))
            .unwrap_or_else(|| panic!("no {} in:\n{}", symbol, text))
            .to_string()
    };
    assert!(
        signature("main::main.Descending.compare").contains("(i64, i64, i64) -> i32"),
        "{}",
        signature("main::main.Descending.compare")
    );
    assert!(
        signature("main::main.Reversed.compare").contains("(i64, i32, i32) -> i32"),
        "{}",
        signature("main::main.Reversed.compare")
    );
    assert!(
        signature("main::main.Reversed.compare#as(Comparator)").contains("(i64, i64, i64) -> i32"),
        "{}",
        signature("main::main.Reversed.compare#as(Comparator)")
    );
    assert!(!text.contains("Descending.compare#as"), "{}", text);
}

/// code-generation: "Equality of data objects in the IR dump" (`data-enum-sealed` D2): `==` of
/// two values of a data class calls its generated `equals` through its slot, in its lent form
/// compiled from the layout (the descriptors, the `Int` inline, the strings in the runtime);
/// the member `equals` calls the runtime's entry with the class's table; nothing calls the
/// runtime's word equality, and the unit compiles neither `copy` nor `componentK`.
#[test]
fn equality_of_data_objects_in_the_ir_dump() {
    let dump = clif_of(
        "data_class_equality",
        &[],
        "import /prism/core\ndata class P(val x: Int, val s: String)\nfun same(a: P, b: P): Boolean = a == b\nfun main() { val p = P(1, \"a\"); val (a, b) = p.copy(x = 2); println(same(p, P(a, b))) }\n",
    );
    let same = function_ir(&dump, "main::same");
    assert!(same.contains("call_indirect"), "{}", same);
    assert!(!same.contains("protected_call"), "{}", same);
    let lent = function_ir(&dump, "main::main.P.equals#lent");
    assert!(lent.contains("prism_rt_string_equals"), "{}", lent);
    assert!(lent.contains("icmp eq"), "{}", lent);
    let equals = function_ir(&dump, "main::main.P.equals");
    assert!(equals.contains("prism_rt_data_equals_owned"), "{}", equals);
    assert!(equals.contains("data-table(P)"), "{}", equals);
    assert!(!dump.contains("prism_rt_word_equals"), "{}", dump);
    assert!(!dump.contains("P.copy"), "{}", dump);
    assert!(!dump.contains("P.component1"), "{}", dump);
    let hash = function_ir(&dump, "main::main.P.hashCode");
    assert!(hash.contains("prism_rt_data_hash_owned"), "{}", hash);
}

/// classes: "Identity Is Not Tested on a Data Class of Values" (`data-enum-sealed` D5): the
/// error's headline is Kotlin's, not a type mismatch between a type and itself.
#[test]
fn identity_of_a_value_has_kotlins_headline() {
    let directory = single_file(
        "identity_of_a_value",
        "import /prism/core\ndata class Point(val x: Int)\nfun same(a: Point, b: Point): Boolean = a === b\nfun text(a: String, b: String): Boolean = a !== b\nfun main() {}\n",
    );
    let output = prism(&["check", "main.prism"], &directory);
    let errors = stderr(&output);
    assert!(
        errors.contains("error[E4002]: identity equality '===' for arguments of types 'Point' and 'Point' is prohibited"),
        "{}",
        errors
    );
    assert!(
        errors.contains(
            "identity equality '!==' for arguments of types 'String' and 'String' is prohibited"
        ),
        "{}",
        errors
    );
    assert!(
        errors.contains("compare values with 'a == b'"),
        "{}",
        errors
    );
    assert!(!errors.contains("type mismatch"), "{}", errors);
}

/// code-generation: "Reading an object in a loop" (D10 of `data-enum-sealed`): a member of an
/// object is read and written in its instance, after the storage's state test, without a share.
#[test]
fn reading_an_object_in_a_loop() {
    let directory = single_file(
        "object_read",
        "object Counter { var n: Int = 0 }\nfun bump() { Counter.n += 1 }\nfun main() { bump() }\n",
    );
    let dump = prism(&["dump-clif", "main.prism"], &directory);
    assert_eq!(dump.status.code(), Some(0), "{}", stderr(&dump));
    let dump = stdout(&dump);
    let bump = function_ir(&dump, "main::bump");
    // The instance is read through its storage's accessor, which tests its state byte.
    assert!(bump.contains("Counter$object#get#slot"), "{}", bump);
    assert!(
        !bump.contains("retain") && !bump.contains("release"),
        "{}",
        bump
    );
}
