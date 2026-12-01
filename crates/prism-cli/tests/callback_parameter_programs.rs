//! The family of programs around a composable's callback parameter (references, "The
//! Composition Keeps No Unmarked Function-Typed Parameter"): each program is written twice,
//! with the parameter declared as Kotlin writes it (`onPick: () -> Unit`) and as a function
//! reference (`onPick: &() -> Unit`), and run headless under the allocation check with a
//! script that clicks the callback, recomposes the screen, and clicks it again.
//!
//! The programs cross what the callee does with the parameter (calls it, captures it in a
//! closure given to a child or to a modifier or an effect, gives it whole to a child, passes
//! it on by value or by reference, through locals, twice, nullable), what the caller's lambda
//! captures (nothing, a state, a `Copy` local, a `var`, a string, a remembered or a local class
//! object) and where the callee is called (plainly, in a branch, a `key` and a loop, under a
//! composable that restarts alone or is skipped).
//!
//! Before `shared-function-values`, a callee that let the composition keep an unmarked callback
//! parameter was rejected (`E5007`). With `shared-function-values` Group 5 (D10), every `() ->
//! Unit` callback parameter is a shared, keepable function value: every `() -> Unit` form in
//! this family MUST compile and run to exit status 0 under `--check-allocations` and print its
//! exact expected output, while the legacy `&() -> Unit` form stays sound (no crash or leak).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

const IMPORTS: &str = "import /prism/compose/foundation/clickable
import /prism/compose/layout/box
import /prism/compose/layout/column
import /prism/compose/layout/size
import /prism/compose/material3/button
import /prism/compose/material3/text
import /prism/compose/runtime/effects
import /prism/compose/runtime/key
import /prism/compose/runtime/remember
import /prism/compose/runtime/state
import /prism/compose/ui/dp
import /prism/compose/ui/modifier
import /prism/compose/ui/run_app
import /prism/core
";

const EVENTS: &str =
    "click \"pick\"\nclick \"tick\"\nclick \"tick\"\nclick \"pick\"\nclick \"tick\"\nclick \"pick\"\n";

/// What the callee does with its parameter: its name, its declarations (`{P}` for the
/// parameter's type, `{N}` for the nullable one), and whether its body calls the callback while
/// it runs, so that the callback form, which never skips, may print more.
const SHAPES: &[(&str, &str, bool)] = &[
    (
        "lambda-to-child",
        "@Composable\nfun Row(onPick: {P}) {\n    Button(onClick = { onPick() }) { Text(\"pick\") }\n}",
        false,
    ),
    (
        "direct-to-child",
        "@Composable\nfun Row(onPick: {P}) {\n    Button(onClick = onPick) { Text(\"pick\") }\n}",
        false,
    ),
    (
        "called-in-body",
        "@Composable\nfun Row(onPick: {P}) {\n    onPick()\n    Button(onClick = { println(\"pressed\") }) { Text(\"pick\") }\n}",
        true,
    ),
    (
        "forward-by-value",
        "@Composable\nfun Inner(onPick: {P}) {\n    Button(onClick = { onPick() }) { Text(\"pick\") }\n}\n@Composable\nfun Row(onPick: {P}) {\n    Inner(onPick)\n}",
        false,
    ),
    (
        "forward-by-reference",
        "@Composable\nfun Inner(onPick: &() -> Unit) {\n    Button(onClick = { onPick() }) { Text(\"pick\") }\n}\n@Composable\nfun Row(onPick: {P}) {\n    Inner(onPick)\n}",
        false,
    ),
    (
        "forward-two-levels",
        "@Composable\nfun Inner(onPick: {P}) {\n    Button(onClick = { onPick() }) { Text(\"pick\") }\n}\n@Composable\nfun Middle(onPick: {P}) {\n    Inner(onPick)\n}\n@Composable\nfun Row(onPick: {P}) {\n    Middle(onPick)\n}",
        false,
    ),
    (
        "remembered",
        "@Composable\nfun Row(onPick: {P}) {\n    val f = remember { onPick }\n    Button(onClick = { f() }) { Text(\"pick\") }\n}",
        false,
    ),
    (
        "clickable-lambda",
        "@Composable\nfun Row(onPick: {P}) {\n    Box(modifier = Modifier.size(40.dp).clickable { onPick() }) { Text(\"pick\") }\n}",
        false,
    ),
    (
        "clickable-direct",
        "@Composable\nfun Row(onPick: {P}) {\n    Box(modifier = Modifier.size(40.dp).clickable(onClick = onPick)) { Text(\"pick\") }\n}",
        false,
    ),
    (
        "captured-twice",
        "@Composable\nfun Row(onPick: {P}) {\n    Button(onClick = { onPick() }) { Text(\"pick\") }\n    Button(onClick = { onPick() }) { Text(\"pick2\") }\n}",
        false,
    ),
    (
        "through-local-val",
        "@Composable\nfun Row(onPick: {P}) {\n    val f = onPick\n    Button(onClick = { f() }) { Text(\"pick\") }\n}",
        false,
    ),
    (
        "through-local-closure",
        "@Composable\nfun Row(onPick: {P}) {\n    val g = { onPick() }\n    Button(onClick = g) { Text(\"pick\") }\n}",
        false,
    ),
    (
        "in-content-lambda",
        "@Composable\nfun Row(onPick: {P}) {\n    Box { Button(onClick = { onPick() }) { Text(\"pick\") } }\n}",
        false,
    ),
    (
        "side-effect",
        "@Composable\nfun Row(onPick: {P}) {\n    SideEffect { onPick() }\n    Button(onClick = { println(\"pressed\") }) { Text(\"pick\") }\n}",
        true,
    ),
    (
        "nullable",
        "@Composable\nfun Row(onPick: {N}) {\n    Button(onClick = { if (onPick != null) { onPick() } }) { Text(\"pick\") }\n}",
        false,
    ),
];

/// What the caller's lambda captures: a name, the screen's declarations it needs, and the
/// lambda's body.
const CAPTURES: &[(&str, &str, &str)] = &[
    ("nothing", "", "println(\"pick\")"),
    (
        "state",
        "",
        "count.value += 1; println(\"pick ${count.value}\")",
    ),
    ("copy-local", "    val n = 7\n", "println(\"pick $n\")"),
    (
        "var-local",
        "    var v = 3\n",
        "v += 1; println(\"pick $v\")",
    ),
    (
        "string-local",
        "    val s = \"a\" + \"b\"\n",
        "println(\"pick $s\")",
    ),
    (
        "class-remembered",
        "    val m = remember { Model() }\n",
        "m.n += 1; println(\"pick ${m.n}\")",
    ),
    (
        "class-local",
        "    val m = Model()\n",
        "m.n += 1; println(\"pick ${m.n}\")",
    ),
];

/// Where `Row` is called, besides plainly: in a branch the script hides and shows again, in a
/// `key` that changes, in a loop, and under a composable that restarts alone or is skipped.
const CONTEXTS: &[&str] = &["if", "key", "loop", "restart-alone", "skipped"];

/// The shapes and captures each context is crossed with.
const CONTEXT_SHAPES: &[&str] = &[
    "lambda-to-child",
    "direct-to-child",
    "forward-by-value",
    "forward-by-reference",
    "clickable-lambda",
    "through-local-closure",
];
const CONTEXT_CAPTURES: &[&str] = &["state", "string-local", "nothing"];

struct Case {
    shape: usize,
    capture: usize,
    context: &'static str,
}

impl Case {
    fn name(&self) -> String {
        format!(
            "{}__{}__{}",
            SHAPES[self.shape].0, CAPTURES[self.capture].0, self.context
        )
    }

    /// The program, with the callback parameter declared as Kotlin writes it or as a function
    /// reference.
    fn program(&self, reference: bool) -> String {
        let (parameter, nullable) = if reference {
            ("&() -> Unit", "(&() -> Unit)?")
        } else {
            ("() -> Unit", "(() -> Unit)?")
        };
        let callee = SHAPES[self.shape]
            .1
            .replace("{P}", parameter)
            .replace("{N}", nullable);
        let (_, setup, body) = CAPTURES[self.capture];
        let call = format!("Row {{ {} }}", body);
        let screen = match self.context {
            "restart-alone" | "skipped" => {
                let reads = if self.context == "restart-alone" {
                    "    Text(\"t ${tick.value}\")\n"
                } else {
                    ""
                };
                let screen_reads = if self.context == "skipped" {
                    "        Text(\"s ${tick.value}\")\n"
                } else {
                    ""
                };
                format!(
                    "@Composable\nfun Holder(tick: State<Int>, count: MutableState<Int>) {{\n{setup}{reads}    {call}\n}}\n\
                     @Composable\nfun Screen() {{\n    val tick = remember {{ mutableStateOf(0) }}\n    val count = remember {{ mutableStateOf(0) }}\n    Column {{\n        Button(onClick = {{ tick.value += 1 }}) {{ Text(\"tick\") }}\n{screen_reads}        Holder(tick, count)\n    }}\n}}\n"
                )
            }
            context => {
                let placed = match context {
                    "plain" => format!("        {call}\n"),
                    "if" => {
                        format!("        if (tick.value != 1) {{\n            {call}\n        }}\n")
                    }
                    "key" => {
                        format!("        key(tick.value) {{\n            {call}\n        }}\n")
                    }
                    "loop" => {
                        format!("        for (i in 0..0) {{\n            {call}\n        }}\n")
                    }
                    other => panic!("unknown context {other}"),
                };
                format!(
                    "@Composable\nfun Screen() {{\n    val tick = remember {{ mutableStateOf(0) }}\n    val count = remember {{ mutableStateOf(0) }}\n{setup}    Column {{\n        Button(onClick = {{ tick.value += 1 }}) {{ Text(\"tick\") }}\n        Text(\"t ${{tick.value}}\")\n{placed}    }}\n}}\n"
                )
            }
        };
        format!(
            "{IMPORTS}\nclass Model {{\n    var n: Int = 0\n}}\n\n{callee}\n\n{screen}\nfun main() {{ runApp(width = 400, height = 600) {{ Screen() }} }}\n"
        )
    }
}

fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for shape in 0..SHAPES.len() {
        for capture in 0..CAPTURES.len() {
            cases.push(Case {
                shape,
                capture,
                context: "plain",
            });
        }
    }
    for context in CONTEXTS {
        for name in CONTEXT_SHAPES {
            for capture_name in CONTEXT_CAPTURES {
                cases.push(Case {
                    shape: SHAPES.iter().position(|shape| shape.0 == *name).unwrap(),
                    capture: CAPTURES
                        .iter()
                        .position(|capture| capture.0 == *capture_name)
                        .unwrap(),
                    context,
                });
            }
        }
    }
    cases
}

/// What a run of a program gave: its exit status, `None` for a signal, and its two streams.
struct Outcome {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(directory: &Path, cache: &Path, source: &str) -> Outcome {
    fs::create_dir_all(directory).unwrap();
    fs::write(directory.join("main.prism"), source).unwrap();
    fs::write(directory.join("events.txt"), EVENTS).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(directory)
        .env("PRISM_CACHE", cache)
        .args([
            "run",
            "--check-allocations",
            "--headless",
            "--events",
            "events.txt",
            "main.prism",
        ])
        .output()
        .expect("failed to execute prism CLI");
    Outcome {
        status: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    }
}

/// Whether a run ended soundly: it ran to the end (0), ended with a runtime error (101) or did
/// not compile (1, with a diagnostic), never by a signal or by failing the allocation check.
fn sound(outcome: &Outcome) -> bool {
    match outcome.status {
        Some(0) | Some(101) => true,
        Some(1) => outcome.stderr.contains("error["),
        _ => false,
    }
}

/// The exact expected stdout of the `() -> Unit` callback form of `case` under [`EVENTS`].
fn expected_callback_stdout(case: &Case) -> String {
    let calls_while_composing = SHAPES[case.shape].2;
    let capture = CAPTURES[case.capture].0;
    let pick_line = |call_number: usize| -> String {
        match capture {
            "nothing" => "pick".to_string(),
            "state" | "class-remembered" | "class-local" => format!("pick {call_number}"),
            "copy-local" => "pick 7".to_string(),
            "var-local" => format!("pick {}", 3 + call_number),
            "string-local" => "pick ab".to_string(),
            other => panic!("unknown capture {other}"),
        }
    };
    let mut lines = Vec::new();
    if calls_while_composing {
        // `Row(onPick)` runs once on the initial pass, then skips on subsequent ticks because
        // `onPick` is memoized and keepable (D10); the 3 clicks press `Button`.
        lines.push(pick_line(1));
        lines.push("pressed".to_string());
        lines.push("pressed".to_string());
        lines.push("pressed".to_string());
    } else {
        // Three clicks of `"pick"` in `EVENTS`.
        for n in 1..=3 {
            lines.push(pick_line(n));
        }
    }
    lines.push(String::new());
    lines.join("\n")
}

/// The failure of `case`, if its callback form fails to run or prints unexpected lines, or if
/// its reference form ends unsoundly.
fn check(case: &Case, root: &Path, cache: &Path) -> Option<String> {
    let directory = root.join(case.name());
    let callback = run(&directory.join("callback"), cache, &case.program(false));
    let reference = run(&directory.join("reference"), cache, &case.program(true));
    let describe = |form: &str, outcome: &Outcome| {
        format!(
            "{} form: status {:?}\nstdout:\n{}\nstderr:\n{}",
            form, outcome.status, outcome.stdout, outcome.stderr
        )
    };
    // `called-in-body` with `state` writes `count.value += 1` synchronously during composition,
    // which raises `state written during composition` cleanly with zero leaks (status 101).
    let writes_state_in_composition =
        SHAPES[case.shape].0 == "called-in-body" && CAPTURES[case.capture].0 == "state";
    if writes_state_in_composition {
        if callback.status != Some(101)
            || !callback.stderr.contains("state written during composition")
        {
            return Some(format!(
                "{} callback form did not raise 'state written during composition'\n{}",
                directory.display(),
                describe("callback", &callback),
            ));
        }
    } else {
        if callback.status != Some(0) || !callback.stderr.is_empty() {
            return Some(format!(
                "{} callback form did not run cleanly\n{}",
                directory.display(),
                describe("callback", &callback),
            ));
        }
        let expected = expected_callback_stdout(case);
        if callback.stdout != expected {
            return Some(format!(
                "{} callback form printed unexpected lines\nexpected:\n{}\n{}",
                directory.display(),
                expected,
                describe("callback", &callback),
            ));
        }
    }
    if !sound(&reference) {
        return Some(format!(
            "{} reference form ended unsoundly\n{}",
            directory.display(),
            describe("reference", &reference),
        ));
    }
    None
}

#[test]
fn callback_parameters_are_sound_in_every_shape() {
    let root = std::env::temp_dir().join(format!(
        "prism_callback_parameter_programs_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    let queue = Arc::new(Mutex::new(cases().into_iter()));
    let failures = Arc::new(Mutex::new(Vec::new()));
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let handles: Vec<_> = (0..workers)
        .map(|worker| {
            let (queue, failures) = (Arc::clone(&queue), Arc::clone(&failures));
            let root: PathBuf = root.clone();
            std::thread::spawn(move || {
                let cache = root.join(format!("cache-{}", worker));
                loop {
                    let Some(case) = queue.lock().unwrap().next() else {
                        break;
                    };
                    if let Some(failure) = check(&case, &root, &cache) {
                        failures.lock().unwrap().push(failure);
                    }
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let failures = std::mem::take(&mut *failures.lock().unwrap());
    if failures.is_empty() {
        let _ = fs::remove_dir_all(&root);
    }
    assert!(
        failures.is_empty(),
        "{} of the family's programs are unsound:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}
