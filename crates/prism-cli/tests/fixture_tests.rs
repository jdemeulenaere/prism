//! Data-driven spec fixtures for the whole `prism check` pipeline.
//!
//! Each case is a directory `tests/fixtures/<spec>/<scenario-slug>[--<form>]/`, where `<spec>`
//! is a capability under `openspec/specs/` and the slug names the `#### Scenario:` it exercises
//! (kebab-case). A scenario whose WHEN has several forms gets one case per form, named
//! `<scenario-slug>--<form>`. A directory per case lets a case hold several files and package
//! directories; the case directory is the workspace root.
//!
//! ## One test per case
//!
//! This target has its own `main` (`harness = false`, libtest-mimic) and lists its tests at run
//! time, so that the cases run on every core, a failure names its case, and a filter selects
//! cases by name:
//!
//! - a test per case, named `<spec>/<case>` (`execution/a-closure-in-a-default-value`), which
//!   checks its codes, its snapshots and, for an executable case, its cold and warm runs;
//! - a test per app session, named `example_app_sessions/<session>`, and
//!   `example_app_sessions_exist` for the sessions the scenarios name;
//! - a test per check over the whole corpus or over `examples/` (`CORPUS_CHECKS`), such as
//!   `fixture_names_match_spec_scenarios` and `fixture_codes_match_the_diagnostics_catalog`.
//!
//! ```text
//! cargo test -p prism-cli --test fixture_tests                       every test
//! cargo test -p prism-cli --test fixture_tests execution/            the cases of one spec
//! cargo test -p prism-cli --test fixture_tests a-closure-in         the cases a name matches
//! cargo test -p prism-cli --test fixture_tests -- --exact <name>     one test
//! cargo test -p prism-cli --test fixture_tests -- --list             the names
//! ```
//!
//! The tests share no state: each executable case and each session runs `prism` on a build
//! cache directory of its own (`PRISM_CACHE`), edit scripts change files in memory only, and
//! `PRISM_BLESS=1` writes only the snapshots of the cases the filter selects. A case whose
//! header does not read fails as its own test, with the reason, and is left out of the
//! corpus-wide checks.
//!
//! ## Header convention
//!
//! Exactly one `.prism` file per case carries the expectation, in `//` comment lines:
//!
//! ```text
//! // expect: ok                 the case must pass `prism check`
//! // expect: E4002              the case must fail with exactly this set of codes
//! // expect: E4002 E4004        several codes: space or comma separated, order and repeats ignored
//! // entry: app/main.prism      optional: what to check, relative to the case directory
//! ```
//!
//! Without `// entry:` the header file itself is checked, so a single-file case is just
//! `main.prism`. An entry that is a directory (`// entry: .`) runs `prism check <dir>`.
//!
//! A case that exposes behaviour the spec does not settle uses `// expect-current: <codes>`
//! instead of `// expect:`, to pin today's behaviour, and must also carry a
//! `// FIXME(decision): <the open question>` line. When the decision is made the line becomes
//! `// expect:`.
//!
//! Every case name must start with the slug of an existing `#### Scenario:` heading of its spec
//! (lower-cased, runs of non-alphanumerics replaced by `-`), which keeps the fixtures traceable to
//! the scenarios they exercise. The scenarios of an active change's delta spec count too, so a
//! change's fixtures can land before it is archived.
//!
//! ## Typed-tree snapshots
//!
//! A case may also hold `typed-tree.snap` beside its `.prism` files: the expected output of
//! `prism dump-typed-tree` on its entry (`prism_cli::dump_typed_tree`), which the runner
//! compares with the actual dump. Every case of the `typed-tree` spec, and every case whose name
//! starts with `typed-tree`, must hold one. `PRISM_BLESS=1 cargo test -p prism-cli --test
//! fixture_tests` writes the actual dumps instead, of the cases a filter selects when one is
//! given; read each against its scenario's THEN before committing it.
//!
//! ## MIR snapshots
//!
//! Likewise, a case may hold `mir.snap`: the expected output of `prism dump-mir` on its entry
//! (`prism_cli::dump_mir`), which needs an entry without type errors. Every case of the `mir`
//! spec, and every case whose name starts with `mir`, must hold one.
//!
//! A case may also hold `elaborated-mir.snap`: the expected output of `prism dump-mir
//! --elaborated` on its entry (`prism_cli::dump_elaborated_mir`), which needs an entry without
//! type or borrow errors. Every `mir` case of the scenarios of "Drops Are Elaborated After Borrow
//! Checking" (`ELABORATED_SCENARIOS`) must hold one. `PRISM_BLESS=1` writes every kind of
//! snapshot.
//!
//! A case may also hold `composed-mir.snap`: the expected output of `prism dump-mir
//! --composed` on its entry (`prism_cli::dump_composed_mir`), its elaborated MIR through the
//! compose transform. Every `mir` case of the scenarios of "Composed MIR", "Skippable Bodies
//! Keep, Compare and Skip", "Root Content Adapters" and "Composed MIR Dump"
//! (`COMPOSED_SCENARIOS`) must hold one (D19 of `compose-transform`).
//!
//! A case may also hold `counted-mir.snap`: the expected output of `prism dump-mir --counted`
//! on its entry in the default counting mode (`prism_cli::dump_counted_mir`), its composed MIR
//! through the count pass. Every `mir` case of the scenarios whose THEN describes counted MIR
//! (`COUNTED_SCENARIOS`) must hold one (`count-optimizer`).
//!
//! A case may also hold `naive-counted-mir.snap`, the same dump in the naive counting mode
//! (`PRISM_COUNTS=naive`), the reference under the conventions with every removal off: the cases
//! of the scenarios that describe it (`NAIVE_COUNTED_SCENARIOS`) must.
//!
//! A case may also hold `instances-mir.snap`: the expected output of `prism dump-mir
//! --instances` on its entry (`prism_cli::dump_instance_mir`), the elaborated MIR of every
//! instance of a generic the program from that entry needs, which needs a program without type
//! or borrow errors. Every `mir` case of the scenarios of "Instances Are Substituted Bodies",
//! "Nullable Arguments Flatten Instances" and "Instance MIR Dump" (`INSTANCE_SCENARIOS`) must hold
//! one, which pins substitution and flattening as `mir.snap` pins lowering (D11 of
//! `monomorphization`).
//!
//! ## Layout snapshots
//!
//! A case may also hold `layout.snap`: the expected output of `prism dump-layout` on its entry
//! (`prism_cli::dump_layout`), which needs an entry without type or borrow errors. Every
//! `code-generation` case of the layout scenarios (`LAYOUT_SCENARIOS`) must hold one.
//!
//! ## Executable cases
//!
//! A case whose header also has a `// run: <status>` line is a program: the runner spawns
//! `prism run --check-allocations <entry>` with the case directory as working directory (so
//! diagnostics show paths relative to it) and compares the exit status with `<status>` (`0` when
//! `main` returns, `101` after a runtime error, `1` when the program does not compile, `102` when
//! the allocation check fails), and stdout and stderr
//! with `stdout.snap` and `stderr.snap`, an absent file meaning empty output (D21 of
//! `codegen-core`). `PRISM_BLESS=1` writes both, removing the file of an empty output; read each
//! against its scenario's THEN before committing it. The `// expect:` line still states what
//! `prism check` reports, which is `ok` for a program the backend rejects. The `E6xxx` codes in a
//! case's `stderr.snap` count as exercised for the catalog check. Every case of the `execution`
//! spec must be executable. Since every program runs under the allocation check (D13 of
//! `runtime-strings-and-drops`), each one also asserts that no allocation outlives its owner and
//! none is freed twice: a leak or an invalid free changes its status to `102`.
//!
//! ## Injected errors
//!
//! Every executable case and app session also runs with an error injected at function entries
//! (D19 of `error-returns`, D20 of `error-unwinding`), and fails when an injected run reports a
//! leak, an invalid free or an internal error, or ends on a signal. A case whose header says
//!
//! ```text
//! // injection: leaves a cycle
//! ```
//!
//! may leak, in an injected run, a reference cycle that the code the error skips would have
//! broken, and nothing else. The headers `// run-returns:` and `// error-returns: only`, and
//! the `.returns.snap` snapshots, of the time errors could be fatal or raised (D16 of
//! `error-unwinding`) are rejected.
//!
//! ## Library cases
//!
//! A case whose header has a `// library: <dir>` line adds test modules to the bundled library
//! (D13 of `standard-library`): each `<dir>/prism/<name>.prism` of the case becomes the library
//! module `prism/<name>`, `<name>` including its subdirectories (`compose/ui`), checked
//! in-process with the library of `Library::with_modules`, so the diagnostics of library files
//! (`E4029`, library imports, locations in library files) have real-source cases. The entry file is a workspace file reaching them, by an import of
//! `/prism/<name>`. In such a case, `typed-tree.snap`, `mir.snap` and `composed-mir.snap` hold
//! the dumps of the injected modules, in name order, rather than the entry's. Library cases cannot be executable:
//! the `prism` command line never injects modules, so the runner rejects a `// run:` line.
//!
//! ## Headless cases
//!
//! An executable case whose header has a `// events: <script>` line, a `// headless:
//! <width>x<height>` line or both runs its apps headless (D16 of `ui-toolkit`): either line adds
//! `--headless`, the second with `=<width>x<height>`, and the first adds `--events <script>`,
//! relative to the case directory, to the case's `prism run --check-allocations`. A script with a
//! syntax error is a case with `// run: 1`.
//!
//! ## Watch cases
//!
//! An executable case whose header also has a `// watch: <script>` line runs under a watch
//! session driven by the edit script `<script>`, relative to the case directory (D16 of
//! `hot-reload`): the runner spawns `prism run --check-allocations --watch --edits <script>
//! <entry>` and compares the session's exit status with `// run:` and its stdout and stderr with
//! the snapshots, as for any executable case, cold and warm. The script's replacement files end
//! in `.prism.v<k>`, which neither `prism check` nor the runner reads as sources. Every case of
//! the `hot-reload` spec is a watch case, except the scenarios whose WHEN is a Rust test or a
//! real file save (`UNSCRIPTED_HOT_RELOAD_SCENARIOS`), which have Rust tests instead.
//!
//! A watch case may also be a headless case (D12 of `compose-hot-reload`): with `// events:`,
//! `// headless:` or both, the runner spawns `prism run --check-allocations --watch --edits
//! <script> --headless[=<width>x<height>] --events <events> <entry>`. Its event script may then
//! hold `edit <target> <replacement>` commands, which reload between two events, and its edit
//! script may hold only comments, so that the session watches no file and ends when the app's
//! `main` returns.
//!
//! ## App sessions
//!
//! The example apps are not copied into fixtures: their sessions live beside them, in a
//! `sessions` directory of `examples/` (D4 of `reactive-app-verification`). A session is an event
//! script `<name>.events` whose leading comment lines name its entry, `# entry: <path>` relative
//! to the script, and optionally its window, `# headless: <width>x<height>`. The test
//! `example_app_sessions/<name>` spawns `prism run --check-allocations
//! --headless[=<width>x<height>] --events <script> <entry>` with `examples/` as working
//! directory, adding `--watch --edits <sessions>/scripted.edits` when the script has an `edit`
//! line, and compares the status with 0 and stdout and stderr with `<name>.stdout.snap` and
//! `<name>.stderr.snap` beside the script, an absent file meaning empty output; `PRISM_BLESS=1`
//! writes them. Every session's name must be the slug of an `example-apps` scenario, and every
//! `example-apps` scenario whose WHEN names "the session `<name>`" must have one
//! (`example_app_sessions_exist`). An `edit` line's replacement is `<name>.<file>.v<k>` beside
//! the script, its target the app's file, `../<file>`.
//!
//! The runner uses the same pipeline as the CLI (`prism_cli::check_path`) and takes the codes from
//! the rendered diagnostics (`error[E4002]: ...`). It also checks the fixtures against the
//! catalog in `openspec/specs/diagnostics/spec.md`: every expected code must be a live catalog
//! code, and every live code must be exercised by some case, except those in `UNFIXTURED_CODES`.

use libtest_mimic::{Arguments, Failed, Trial};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

/// Codes that no fixture can produce, with the reason. Each has a Rust test elsewhere.
const UNFIXTURED_CODES: &[(&str, &str)] = &[
    (
        "E1005",
        "needs a symlink leaving the workspace, which cannot be committed portably; see cli_workspace_tests.rs",
    ),
    (
        "E2002",
        "needs input nested more than 256 levels deep; see parser_tests.rs",
    ),
    (
        "E4011",
        "Phase 1 reports E3001 first for an exported expression body without a return type, in workspace and library files alike, so only the type checker run alone reaches it (unit-return-inference D4); see checker.rs's test_exported_function_missing_return_type_e4011",
    ),
    (
        "E6005",
        "needs a wrong external in the library, which only an injected module has, and library cases cannot run; see externals.rs and library_tests.rs",
    ),
];

struct Case {
    dir: PathBuf,
    name: String,
    header: PathBuf,
    expected: BTreeSet<String>,
    pinned_current: bool,
    /// The exit status `prism run` must give, for an executable case.
    run_status: Option<i32>,
    /// The edit script of a watch case, relative to the case directory.
    watch_script: Option<String>,
    /// The directory of a library case's test modules, relative to the case directory.
    library: Option<String>,
    /// The event script of a headless case, relative to the case directory.
    events: Option<String>,
    /// The window size of a headless case, `<width>x<height>`.
    headless: Option<String>,
    /// `--inject-error=<value>` for its runs (`// inject: <n>` or `// inject: count`).
    inject: Option<String>,
    /// Whether an injected error may leave a reference cycle that the code it skips breaks
    /// (`// injection: leaves a cycle`): the cycle is the program's, and no cleanup can free
    /// it until the collector does.
    injection_leaves_cycle: bool,
}

/// The scenarios of the `hot-reload` spec whose WHEN is a Rust test or a save on disk, tested in
/// `run_cli_tests.rs`, `crates/prism-codegen/tests/reload_tests.rs` and `watch.rs` rather than by
/// watch cases.
const UNSCRIPTED_HOT_RELOAD_SCENARIOS: &[&str] = &[
    "saving-an-edited-body-while-the-program-runs",
    "two-saves-before-the-program-calls-anything",
    "an-atomic-save-is-seen",
    "saving-without-changes-does-nothing",
    "a-deferred-reload-is-applied-at-the-reload-point",
    "timing-a-reload",
];

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn prism_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        // The examples that import a Rust crate need it compiled, which these in-process
        // sweeps never do (D9 of `rust-packages`): `rust_modules.rs` runs them.
        if path.ends_with("examples/rust") {
            continue;
        }
        if path.is_dir() {
            prism_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "prism") {
            out.push(path);
        }
    }
}

fn parse_codes(list: &str, header: &Path) -> Result<BTreeSet<String>, String> {
    let mut codes = BTreeSet::new();
    for word in list.split(|c: char| c.is_whitespace() || c == ',') {
        if word.is_empty() || word == "ok" {
            continue;
        }
        let looks_like_code = word.len() == 5
            && word.starts_with('E')
            && word[1..].chars().all(|c| c.is_ascii_digit());
        if !looks_like_code {
            return Err(format!("{}: bad code '{}'", header.display(), word));
        }
        codes.insert(word.to_string());
    }
    Ok(codes)
}

/// The fixture corpus: the cases whose headers read, and the names of those whose headers do
/// not, each with the reason. A malformed case fails as a test of its own instead of stopping
/// every other case from running.
struct Corpus {
    cases: Vec<Case>,
    malformed: Vec<(String, String)>,
}

fn load_corpus() -> Corpus {
    let root = fixtures_root();
    let mut corpus = Corpus {
        cases: Vec::new(),
        malformed: Vec::new(),
    };
    for spec in sorted_dirs(&root) {
        for dir in sorted_dirs(&spec) {
            let name = format!(
                "{}/{}",
                spec.file_name().unwrap().to_string_lossy(),
                dir.file_name().unwrap().to_string_lossy()
            );
            match load_case(&name, dir) {
                Ok(case) => corpus.cases.push(case),
                Err(problem) => corpus.malformed.push((name, problem)),
            }
        }
    }
    corpus
}

/// The case `name` in `dir`, read from the header of its one file that carries an expectation.
fn load_case(name: &str, dir: PathBuf) -> Result<Case, String> {
    let mut files = Vec::new();
    prism_files(&dir, &mut files);
    let headers: Vec<_> = files
        .iter()
        .filter(|f| {
            fs::read_to_string(f)
                .unwrap()
                .lines()
                .any(|l| l.starts_with("// expect:") || l.starts_with("// expect-current:"))
        })
        .collect();
    if headers.len() != 1 {
        return Err(format!(
            "{}: exactly one file must carry an `// expect:` header, found {:?}",
            name, headers
        ));
    }
    let header = headers[0].clone();
    let text = fs::read_to_string(&header).unwrap();
    let mut expected = BTreeSet::new();
    let mut pinned_current = false;
    let mut run_status = None;
    let mut watch_script = None;
    let mut library = None;
    let mut events = None;
    let mut headless = None;
    let mut inject = None;
    let mut injection_leaves_cycle = false;
    for line in text.lines() {
        if line.trim() == "// injection: leaves a cycle" {
            injection_leaves_cycle = true;
        }
        if let Some(rest) = line.strip_prefix("// inject:") {
            inject = Some(rest.trim().to_string());
        }
        // The headers of the time errors could be fatal or raised (D16 of `error-unwinding`).
        if line.starts_with("// run-returns:") || line.starts_with("// error-returns:") {
            return Err(format!(
                "{}: `{}` is gone: errors are always raised",
                name,
                line.trim()
            ));
        }
        if let Some(rest) = line.strip_prefix("// events:") {
            events = Some(rest.trim().to_string());
        }
        if let Some(rest) = line.strip_prefix("// headless:") {
            headless = Some(rest.trim().to_string());
        }
        if let Some(rest) = line.strip_prefix("// library:") {
            library = Some(rest.trim().to_string());
        }
        if let Some(rest) = line.strip_prefix("// watch:") {
            watch_script = Some(rest.trim().to_string());
        }
        if let Some(rest) = line.strip_prefix("// run:") {
            let status = rest
                .trim()
                .parse::<i32>()
                .map_err(|_| format!("{}: bad run status '{}'", name, rest.trim()))?;
            run_status = Some(status);
        }
        if let Some(rest) = line.strip_prefix("// expect:") {
            expected.extend(parse_codes(rest, &header)?);
        } else if let Some(rest) = line.strip_prefix("// expect-current:") {
            pinned_current = true;
            expected.extend(parse_codes(rest, &header)?);
        }
    }
    let require = |holds: bool, rule: &str| {
        if holds {
            Ok(())
        } else {
            Err(format!("{}: {}", name, rule))
        }
    };
    require(
        !pinned_current || text.lines().any(|l| l.starts_with("// FIXME(decision):")),
        "`expect-current` needs a `// FIXME(decision):` line",
    )?;
    require(
        run_status.is_some() || !name.starts_with("execution/"),
        "every case of the execution spec needs a `// run:` line",
    )?;
    require(
        library.is_none() || run_status.is_none(),
        "a `// library:` case cannot be executable: the command line never injects library modules",
    )?;
    require(
        watch_script.is_none() || run_status.is_some(),
        "a `// watch:` case needs a `// run:` line for its status",
    )?;
    require(
        (events.is_none() && headless.is_none()) || run_status.is_some(),
        "an `// events:` or `// headless:` case needs a `// run:` line",
    )?;
    if let Some(case) = name.strip_prefix("hot-reload/") {
        require(
            watch_script.is_some()
                || UNSCRIPTED_HOT_RELOAD_SCENARIOS
                    .iter()
                    .any(|scenario| case.starts_with(scenario)),
            "every case of the hot-reload spec needs a `// watch:` line",
        )?;
    }
    Ok(Case {
        dir,
        name: name.to_string(),
        header,
        expected,
        pinned_current,
        run_status,
        watch_script,
        library,
        events,
        headless,
        inject,
        injection_leaves_cycle,
    })
}

fn sorted_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

fn entry_of(case: &Case) -> PathBuf {
    let text = fs::read_to_string(&case.header).unwrap();
    match text.lines().find_map(|l| l.strip_prefix("// entry:")) {
        Some(rel) => case.dir.join(rel.trim()),
        None => case.header.clone(),
    }
}

/// The set of `E####` codes in rendered diagnostics (`error[E4002]: ...`).
fn codes_in(rendered: &str) -> BTreeSet<String> {
    let mut codes = BTreeSet::new();
    let mut rest = rendered;
    while let Some(i) = rest.find("error[E") {
        let after = &rest[i + "error[".len()..];
        if let Some(end) = after.find(']') {
            codes.insert(after[..end].to_string());
        }
        rest = &rest[i + "error[".len()..];
    }
    codes
}

/// The test modules of a library case, as `(module path, source)` pairs in name order.
fn library_modules(case: &Case) -> Vec<(String, String)> {
    let Some(dir) = &case.library else {
        return Vec::new();
    };
    let root = case.dir.join(dir).join("prism");
    let mut files = Vec::new();
    prism_files(&root, &mut files);
    files
        .iter()
        .map(|file| {
            // `<dir>/prism/compose/ui.prism` is the module `prism/compose/ui`.
            let relative = file.strip_prefix(&root).unwrap().with_extension("");
            let segments: Vec<String> = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().to_string())
                .collect();
            (
                format!("prism/{}", segments.join("/")),
                fs::read_to_string(file).unwrap(),
            )
        })
        .collect()
}

/// The options a case is checked with: its injected library modules, if any.
fn case_options(case: &Case) -> prism_cli::CheckOptions {
    prism_cli::CheckOptions {
        library: std::sync::Arc::new(prism_library::Library::with_modules(library_modules(case))),
        ..prism_cli::CheckOptions::default()
    }
}

fn run(case: &Case) -> Result<(), String> {
    let entry = entry_of(case);
    let (actual, rendered) = match prism_cli::check_path_with(&entry, &case_options(case)) {
        Ok(_) => (BTreeSet::new(), String::new()),
        Err(err) => {
            let rendered = err.render();
            let codes = codes_in(&rendered);
            if codes.is_empty() {
                // The diagnostics spec requires every reported error to carry a code.
                return Err(format!(
                    "{}: error without a code:\n{}",
                    case.name, rendered
                ));
            }
            (codes, rendered)
        }
    };
    if actual != case.expected {
        return Err(format!(
            "{}: expected {:?}, got {:?}\n{}",
            case.name, case.expected, actual, rendered
        ));
    }
    check_snapshot(case, &entry)?;
    check_run(case, &entry)
}

/// Runs an executable case with `prism run --check-allocations` and compares its exit status and
/// output, so that every program also asserts it leaks nothing and frees nothing twice. Each
/// case runs twice on a fresh build cache of its own: cold, then warm on the entries the cold run
/// wrote, which must give the same output and status and write no entry (the `execution`
/// scenario "Every executable fixture runs warm as cold", D9 of `instance-cache`).
fn check_run(case: &Case, entry: &Path) -> Result<(), String> {
    if case.run_status.is_none() {
        return Ok(());
    }
    let mut problems = Vec::new();
    if let Err(problem) = check_output(case, entry) {
        // A case that fails in the default counting mode is rerun naive; if that passes, the
        // removal that makes the difference is found and named (D9 of `count-optimizer`).
        problems.push(problem);
        if let Some(named) = name_the_removal(case, entry) {
            problems.push(named);
        }
    } else if in_naive_sample(case) {
        // One executable case in four also runs naive against its expected output, so that
        // the reference mode cannot rot (D9 of `count-optimizer`).
        if let Err(problem) = check_naive(case, entry) {
            problems.push(problem);
        }
    }
    // Every executable case balances under injection (D19 of `error-returns`).
    if let Err(problem) = check_injection(case, entry) {
        problems.push(problem);
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Whether `case` is in the naive sample: one executable case in four, chosen by the hash of
/// its name (D9 of `count-optimizer`). `PRISM_COUNTS_SAMPLE=all` takes every case, and `none`
/// none (to measure what the sample costs).
fn in_naive_sample(case: &Case) -> bool {
    if case.watch_script.is_some() {
        return false;
    }
    match std::env::var("PRISM_COUNTS_SAMPLE").as_deref() {
        Ok("all") => return true,
        Ok("none") => return false,
        _ => {}
    }
    let hash = case
        .name
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
    hash % 4 == 0
}

/// One run of `case` in the counting mode `counts`, under `limit` when given, logging its
/// removal decisions to `log` when given, with no build cache (a run under a limit uses none).
fn run_counted(
    case: &Case,
    entry: &Path,
    counts: &str,
    limit: Option<u64>,
    log: Option<&Path>,
    environment: &[(&str, &str)],
) -> Result<std::process::Output, String> {
    let mut command = case_command(case, entry, Path::new("off"), case.inject.as_deref());
    command
        .env("PRISM_CACHE", "off")
        .env("PRISM_COUNTS", counts);
    command.envs(environment.iter().copied());
    if let Some(limit) = limit {
        command.env("PRISM_COUNTS_LIMIT", limit.to_string());
    }
    if let Some(log) = log {
        command.env("PRISM_COUNTS_LOG", log);
    }
    command
        .output()
        .map_err(|error| format!("{}: cannot run prism: {}", case.name, error))
}

/// Whether `output` is what `case` expects: its status and its snapshots.
fn behaves_as_expected(case: &Case, output: &std::process::Output) -> bool {
    let expected = |file: &str| fs::read_to_string(case.dir.join(file)).unwrap_or_default();
    output.status.code() == case.run_status
        && String::from_utf8_lossy(&output.stdout) == expected("stdout.snap")
        && String::from_utf8_lossy(&output.stderr) == expected("stderr.snap")
}

/// The naive run of a case of the sample, against its expected output.
fn check_naive(case: &Case, entry: &Path) -> Result<(), String> {
    let output = run_counted(case, entry, "naive", None, None, &[])?;
    if behaves_as_expected(case, &output) {
        return Ok(());
    }
    Err(format!(
        "{} (naive counts): status {:?}\n--- stdout\n{}--- stderr\n{}",
        case.name,
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

/// The first of `decisions` numbered decisions whose application makes `passes` fail, given
/// that `passes(0)` holds and `passes(decisions)` does not, and the number of runs it took: a
/// binary search over the limit, about 17 runs for 100,000 decisions.
fn first_failing_decision(decisions: u64, mut passes: impl FnMut(u64) -> bool) -> (u64, u32) {
    // `passes(low)` holds and `passes(high)` does not.
    let (mut low, mut high, mut runs) = (0u64, decisions, 0u32);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        runs += 1;
        if passes(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    (high, runs)
}

/// For a case that fails in the default mode: its naive run, and when that passes, the
/// removal whose application makes the difference, as `counts: removal <k> (<rule>) in <body>
/// at <file>:<line>:<column>: <statement>`, found by bisection over `PRISM_COUNTS_LIMIT`.
fn name_the_removal(case: &Case, entry: &Path) -> Option<String> {
    name_the_removal_with(case, entry, &[])
}

/// [`name_the_removal`], every run with `environment` (a planted fault).
fn name_the_removal_with(
    case: &Case,
    entry: &Path,
    environment: &[(&str, &str)],
) -> Option<String> {
    if case.watch_script.is_some() {
        return None;
    }
    let naive = run_counted(case, entry, "naive", None, None, environment).ok()?;
    if !behaves_as_expected(case, &naive) {
        return Some(format!(
            "{}: the naive run fails too, so no removal is to blame",
            case.name
        ));
    }
    let log = std::env::temp_dir().join(format!(
        "prism_counts_log_{}_{}",
        std::process::id(),
        case.name.replace('/', "_")
    ));
    let _ = fs::remove_file(&log);
    let all = run_counted(case, entry, "all", None, Some(&log), environment).ok()?;
    let lines: Vec<String> = fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    let _ = fs::remove_file(&log);
    if behaves_as_expected(case, &all) || lines.is_empty() {
        return Some(format!(
            "{}: the naive run passes, and the default mode's failure did not repeat with its decisions logged",
            case.name
        ));
    }
    let (first, runs) = first_failing_decision(lines.len() as u64, |limit| {
        run_counted(case, entry, "all", Some(limit), None, environment)
            .is_ok_and(|output| behaves_as_expected(case, &output))
    });
    Some(format!(
        "{} ({} runs of the bisection)\n{}; PRISM_COUNTS_LIMIT={} passes",
        case.name,
        runs,
        lines[first as usize - 1],
        first - 1
    ))
}

/// execution: "A wrong removal is named" (task 3.4 of `count-optimizer`). A debug build whose
/// fusion rule ignores calls in its window (`PRISM_COUNTS_FAULT=fusion-ignores-calls`) fuses
/// the share of a `var` string property lent to a callee across a call that replaces it; the
/// harness finds the naive run passing and names the removal, its rule, body and location.
/// (Before the lent convention, `replace(h, h.child)` moves its share into the call, which no
/// rule removes, so a borrowed string is the program the fault shows on.)
fn a_wrong_removal_is_named(_: &[Case]) {
    if !cfg!(debug_assertions) {
        return;
    }
    let dir = std::env::temp_dir().join(format!("prism_wrong_removal_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("main.prism"),
        "// expect: ok\n// run: 0\nimport /prism/core\n\nclass Holder(var name: String)\n\nfun show(s: &String, n: Int): Int = s.length * 10 + n\n\nfun change(h: Holder): Int {\n    h.name = \"x\" + \"yz\" + \"w\"\n    return 1\n}\n\nfun main() {\n    val h = Holder(\"ab\" + \"c\")\n    println(show(h.name, change(h)))\n}\n",
    )
    .unwrap();
    fs::write(dir.join("stdout.snap"), "31\n").unwrap();
    let case = load_case("execution/a-wrong-removal-is-named", dir.clone()).unwrap();
    let entry = entry_of(&case);
    let fault = [("PRISM_COUNTS_FAULT", "fusion-ignores-calls")];
    // Without the fault, the default mode keeps the count across the call.
    let sound = run_counted(&case, &entry, "all", None, None, &[]).unwrap();
    assert!(
        behaves_as_expected(&case, &sound),
        "{}",
        String::from_utf8_lossy(&sound.stderr)
    );
    let faulty = run_counted(&case, &entry, "all", None, None, &fault).unwrap();
    assert!(
        !behaves_as_expected(&case, &faulty),
        "the planted fault changed nothing: {}{}",
        String::from_utf8_lossy(&faulty.stdout),
        String::from_utf8_lossy(&faulty.stderr)
    );
    let named = name_the_removal_with(&case, &entry, &fault).expect("a removal named");
    println!("{}", named);
    let _ = fs::remove_dir_all(&dir);
    assert!(
        named.contains("counts: removal ")
            && named.contains(" (fusion) in main::main at main.prism:16:")
            && named.contains("share (*_")
            && named.contains("; PRISM_COUNTS_LIMIT="),
        "{}",
        named
    );
}

/// The bisection finds the first failing decision of 100,000 in at most 17 runs (task 1.6 of
/// `count-optimizer`).
fn the_bisection_finds_the_first_failing_decision(_: &[Case]) {
    for wrong in [1u64, 2, 777, 54_321, 99_999, 100_000] {
        let mut runs = 0;
        let (found, counted) = first_failing_decision(100_000, |limit| {
            runs += 1;
            limit < wrong
        });
        assert_eq!(found, wrong);
        assert_eq!(counted, runs);
        assert!(runs <= 17, "{} runs for decision {}", runs, wrong);
    }
}

/// The command that runs `case`'s entry under the allocation check with its options, from the
/// case's directory, on the build cache `cache`.
fn case_command(
    case: &Case,
    entry: &Path,
    cache: &Path,
    inject: Option<&str>,
) -> std::process::Command {
    let relative = entry.strip_prefix(&case.dir).unwrap_or(entry);
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_prism"));
    command.arg("run").arg("--check-allocations");
    if let Some(inject) = inject {
        command.arg(format!("--inject-error={}", inject));
    }
    if let Some(script) = &case.watch_script {
        command.arg("--watch").arg("--edits").arg(script);
    }
    match &case.headless {
        Some(size) => command.arg(format!("--headless={}", size)),
        None if case.events.is_some() => command.arg("--headless"),
        None => &mut command,
    };
    if let Some(script) = &case.events {
        command.arg("--events").arg(script);
    }
    command
        .arg(relative)
        .current_dir(&case.dir)
        .env("PRISM_CACHE", cache);
    command
}

/// Runs `case` with an error injected at its first function entry, at its last and at two
/// chosen from its name, or at every entry up to 2,000 with `PRISM_INJECT=all`, under the
/// allocation check: a run that reports a leak, an invalid free or an internal error, or
/// ends on a signal, fails the case, whatever its status and output (the `execution`
/// scenario "Every executable fixture balances under injection").
fn check_injection(case: &Case, entry: &Path) -> Result<(), String> {
    // A watch session runs `main` again and again, and a case that injects is its own test. A
    // case that leaks by design, or drives compositions through the protocol's `Int` handles,
    // which its code disposes by hand, leaks on an error path whatever the mechanism does.
    let source = fs::read_to_string(&case.header).unwrap_or_default();
    if case.watch_script.is_some()
        || case.inject.is_some()
        || matches!(case.run_status, Some(1) | Some(102))
        || source.contains("import /prism/composer\n")
    {
        return Ok(());
    }
    let cache = std::env::temp_dir().join(format!(
        "prism_fixture_cache_{}_{}_inject",
        std::process::id(),
        case.name.replace('/', "_")
    ));
    let _ = fs::remove_dir_all(&cache);
    let counted = case_command(case, entry, &cache, Some("count"))
        .output()
        .map_err(|error| format!("{}: cannot run prism: {}", case.name, error))?;
    let stderr = String::from_utf8_lossy(&counted.stderr);
    let Some(count) = stderr.lines().rev().find_map(|line| {
        line.strip_prefix("inject: ")?
            .strip_suffix(" function entries")?
            .parse::<u64>()
            .ok()
    }) else {
        // A run that ended with a fatal error or a misuse never reaches the count.
        let _ = fs::remove_dir_all(&cache);
        return Ok(());
    };
    let mut entries: BTreeSet<u64> = BTreeSet::new();
    if std::env::var_os("PRISM_INJECT").is_some_and(|value| value == "all") {
        entries.extend(1..=count.min(2000));
    } else if count > 0 {
        let hash = case
            .name
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            });
        entries.extend([1, count, 1 + hash % count, 1 + (hash >> 32) % count]);
    }
    // `PRISM_INJECT_LOG=<file>` appends each case's count of entries and of injected runs, for
    // the sweep's report.
    if let Some(log) = std::env::var_os("PRISM_INJECT_LOG") {
        use std::io::Write;
        if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(log) {
            let _ = writeln!(file, "{} {} {}", case.name, count, entries.len());
        }
    }
    let mut problems = Vec::new();
    for at in entries {
        let output = case_command(case, entry, &cache, Some(&at.to_string()))
            .output()
            .map_err(|error| format!("{}: cannot run prism: {}", case.name, error))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        let signal = output.status.code().is_none();
        // A leak of a reference cycle alone, in a case whose injected errors may skip the code
        // that breaks it, is the program's.
        let only_a_cycle = case.injection_leaves_cycle && leaks_only_cycles(&stderr);
        // An internal error (a raise that would leave a frame of the runtime, a walk that
        // does not reach its protected call) fails the run whatever else it reports (task 5.5
        // of `error-unwinding`).
        if signal
            || stderr.contains("internal error")
            || reports_misuse(&stderr)
            || (stderr.contains("allocation check:") && !only_a_cycle)
        {
            problems.push(format!(
                "an error injected at entry {} of {}: status {:?}\n--- stderr\n{}",
                at,
                count,
                output.status.code(),
                stderr
            ));
        }
    }
    let _ = fs::remove_dir_all(&cache);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} (injection): {}",
            case.name,
            problems.join("\n")
        ))
    }
}

/// Whether `stderr` reports a misuse of the composition or of the UI runtime: an injected error
/// that the program's boundary reports must leave the runtimes usable, and a misuse after it
/// ends the program without cleanup, which the allocation check never sees (a case that ends
/// with a misuse by itself never reaches injection; review R1 of `error-unwinding`).
fn reports_misuse(stderr: &str) -> bool {
    stderr.contains("panic: ui misuse:") || stderr.contains("panic: composition misuse:")
}

/// Whether the allocation check's report in `stderr` is a leak of reference cycles and
/// nothing else: no invalid free, no write to freed memory, and every object still live a
/// member of a cycle the report names (`// injection: leaves a cycle`).
fn leaks_only_cycles(stderr: &str) -> bool {
    if stderr.contains(prism_runtime::INVALID_FREE_MESSAGE)
        || stderr.contains(prism_runtime::FREED_MEMORY_WRITTEN_MESSAGE)
    {
        return false;
    }
    let lines: Vec<&str> = stderr.lines().collect();
    let Some(cycles_at) = lines
        .iter()
        .position(|line| line.starts_with("allocation check: reference cycles:"))
    else {
        return false;
    };
    // The cycles' members, as `<type> (<site>)`. A function type name itself contains ` -> `
    // (`() -> Int`), so split only on arrows that follow a `<site>` token `(<file>:<line>:<col>)`
    // (or `(the runtime)` / `(foreign code)`).
    let mut members = Vec::new();
    for line in &lines[cycles_at + 1..] {
        let Some(path) = line.strip_prefix("  ") else {
            break;
        };
        if path.starts_with("... and ") {
            return false;
        }
        members.extend(split_cycle_path(path).into_iter().map(str::to_string));
    }
    let has_state_member = members.iter().any(|member| {
        member.starts_with("prism/compose/runtime/state::SnapshotMutableStateImpl (")
    });
    // Every line `  <type>, created at <site>: <count>` of the objects still live names a
    // member.
    let Some(objects_at) = lines
        .iter()
        .position(|line| line.starts_with("allocation check: objects still live at exit:"))
    else {
        return false;
    };
    let mut objects = 0;
    for line in &lines[objects_at + 1..] {
        let Some(object) = line.strip_prefix("  ") else {
            break;
        };
        // A runtime array (`WordArray`, `IntArray`) is held by a collection, the cycle's member
        // or reached from one: what the objects with a creation site say is what counts.
        if object.contains(", made by the runtime: ") {
            continue;
        }
        let Some((name, rest)) = object.split_once(", created at ") else {
            return false;
        };
        // A `SnapshotMutableStateImpl` on the cycle retains its `SnapshotMutationPolicy` object
        // (for example `StructuralEqualityPolicy`), a leaf held only by that state.
        if has_state_member && name.starts_with("prism/compose/runtime/snapshot_mutation_policy::")
        {
            continue;
        }
        let site = rest.rsplit_once(": ").map_or(rest, |(site, _)| site);
        if !members.contains(&format!("{} ({})", name, site)) {
            return false;
        }
        objects += 1;
    }
    objects > 0
}

fn split_cycle_path(path: &str) -> Vec<&str> {
    fn strip_property(entry: &str) -> &str {
        match entry.rsplit_once(" .") {
            Some((prefix, prop)) if !prop.contains(' ') && prefix.ends_with(')') => prefix,
            _ => entry,
        }
    }
    let mut parts = Vec::new();
    let mut start = 0;
    for (idx, _) in path.match_indices(" -> ") {
        let candidate = strip_property(&path[start..idx]);
        let ends_with_site = candidate
            .strip_suffix(')')
            .and_then(|without_close| without_close.rsplit_once(" ("))
            .is_some_and(|(_, site)| is_cycle_site(site));
        if ends_with_site {
            parts.push(candidate);
            start = idx + " -> ".len();
        }
    }
    parts.push(strip_property(&path[start..]));
    parts
}

fn is_cycle_site(site: &str) -> bool {
    if site == "the runtime" || site == "foreign code" {
        return true;
    }
    let Some((rest, col)) = site.rsplit_once(':') else {
        return false;
    };
    let Some((_, line)) = rest.rsplit_once(':') else {
        return false;
    };
    !line.is_empty()
        && line.bytes().all(|b| b.is_ascii_digit())
        && !col.is_empty()
        && col.bytes().all(|b| b.is_ascii_digit())
}

/// The cold and warm runs of [`check_run`], against the case's status and snapshots.
fn check_output(case: &Case, entry: &Path) -> Result<(), String> {
    let Some(expected_status) = case.run_status else {
        return Ok(());
    };
    let cache = std::env::temp_dir().join(format!(
        "prism_fixture_cache_{}_{}",
        std::process::id(),
        case.name.replace('/', "_"),
    ));
    let _ = fs::remove_dir_all(&cache);
    let run = || {
        case_command(case, entry, &cache, case.inject.as_deref())
            .output()
            .map_err(|error| format!("{}: cannot run prism: {}", case.name, error))
    };
    let cold = run()?;
    // The entries of checks, records and code: the compiler's executable hash, which a run
    // records apart once the executable is a few seconds old (D16 of `instance-cache`), is no
    // output of the run.
    let entries = cache_entries(&cache.join(format!("v{}", prism_cli::cache::FORMAT_VERSION)));
    let warm = run()?;
    let warm_entries = cache_entries(&cache.join(format!("v{}", prism_cli::cache::FORMAT_VERSION)));
    let _ = fs::remove_dir_all(&cache);
    let stdout = String::from_utf8_lossy(&cold.stdout).to_string();
    let stderr = String::from_utf8_lossy(&cold.stderr).to_string();
    let status = cold.status.code();
    let bless = std::env::var_os("PRISM_BLESS").is_some();
    let mut problems = Vec::new();
    if status != Some(expected_status) {
        problems.push(format!(
            "exit status {:?}, expected {}",
            status, expected_status
        ));
    }
    if (warm.status.code(), &warm.stdout, &warm.stderr) != (status, &cold.stdout, &cold.stderr) {
        problems.push(format!(
            "the warm run differs from the cold one: status {:?}\n--- stdout\n{}--- stderr\n{}",
            warm.status.code(),
            String::from_utf8_lossy(&warm.stdout),
            String::from_utf8_lossy(&warm.stderr)
        ));
    }
    if warm_entries != entries {
        problems.push(format!(
            "the warm run wrote {} new cache entries",
            warm_entries.difference(&entries).count()
        ));
    }
    for (file, actual) in [("stdout.snap", &stdout), ("stderr.snap", &stderr)] {
        let path = case.dir.join(file);
        if case
            .dir
            .join(file.replace(".snap", ".returns.snap"))
            .exists()
        {
            problems.push(format!(
                "{} is gone: errors are always raised",
                file.replace(".snap", ".returns.snap")
            ));
        }
        if bless {
            if actual.is_empty() {
                let _ = fs::remove_file(&path);
            } else {
                fs::write(&path, actual).unwrap();
            }
            continue;
        }
        let expected = fs::read_to_string(&path).unwrap_or_default();
        if expected != *actual {
            problems.push(format!(
                "stale {} (re-bless with PRISM_BLESS=1):\n--- expected\n{}--- actual\n{}",
                path.file_name().unwrap().to_string_lossy(),
                expected,
                actual
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("{}: {}", case.name, problems.join("\n")))
    }
}

/// Every entry file under the build cache `directory`, with its modification time, so that an
/// entry rewritten in place counts as written.
fn cache_entries(directory: &Path) -> BTreeSet<(PathBuf, Option<std::time::SystemTime>)> {
    let mut entries = BTreeSet::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let modified = entry.metadata().ok().and_then(|m| m.modified().ok());
                entries.insert((path, modified));
            }
        }
    }
    entries
}

/// A text snapshot a case may hold: its file name, and the dump it records.
struct Snapshot {
    file: &'static str,
    /// Whether a case, by its spec and its directory name, must hold one.
    required_for: fn(&str, &str) -> bool,
    /// The dump of an entry, or its rendered errors.
    dump: fn(&Path) -> Result<String, String>,
}

/// The scenarios of the `mir` spec whose cases must hold an `elaborated-mir.snap`: those of
/// "Drops Are Elaborated After Borrow Checking", and those whose THEN describes elaborated MIR.
const ELABORATED_SCENARIOS: &[&str] = &[
    "a-moved-value-is-not-dropped",
    "a-conditionally-moved-value-is-dropped-under-a-flag",
    "assigning-over-a-possibly-moved-variable",
    "reinitialization-after-a-move-drops-nothing",
    "deterministic-scope-exit-cleanup",
    "drop-of-a-declaration-that-a-continue-skipped",
    "a-borrowed-fallback-temporary-lives-until-the-end-of-the-statement",
    "borrowed-temporaries-in-the-branches-of-a-val-initializer",
    "capture-modes-in-elaborated-mir",
    "captured-paths-are-capture-locals",
    "copied-paths-in-mir",
    "elaborated-drops-of-a-generic-body",
];

/// The scenarios of the `mir` spec whose cases must hold an `instances-mir.snap`: those of
/// "Instances Are Substituted Bodies", "Nullable Arguments Flatten Instances" and "Instance MIR
/// Dump" (D11 of `monomorphization`).
const INSTANCE_SCENARIOS: &[&str] = &[
    "instances-of-a-generic-function",
    "a-call-inside-an-instance-names-its-instance",
    "wrapping-and-unwrapping-a-nullable-argument",
    "dumping-the-instances-of-a-program",
    "dumping-an-instance-that-reads-another-file-s-class",
    "a-closure-inside-a-generic-body",
    "instances-of-a-generic-composable",
];

/// The scenarios of the `mir` spec whose cases must hold a `counted-mir.snap`, the counted MIR
/// in the default counting mode (`count-optimizer`): those whose THEN describes counted MIR.
const COUNTED_SCENARIOS: &[&str] = &[
    "a-var-property-read-and-used-at-once",
    "a-call-between-the-read-and-the-use-keeps-the-count",
    "a-naive-caller-and-a-lent-callee",
    "single-owner-values-keep-their-drops",
    "the-phase-and-the-marks",
    "a-val-path-from-a-parameter-is-lent",
    "a-local-written-in-the-argument-list-is-retained",
    "a-local-stored-at-its-last-use",
    "a-last-use-in-a-branch-keeps-its-share",
    "throwing-a-lent-parameter-retains-it",
];

/// The scenarios of the `mir` spec whose cases must hold a `naive-counted-mir.snap`, the
/// counted MIR in the naive mode (`count-optimizer` D4): those whose THEN describes it.
const NAIVE_COUNTED_SCENARIOS: &[&str] = &["a-naive-caller-and-a-lent-callee"];

/// The scenarios of the `mir` spec whose cases must hold a `composed-mir.snap`: those of
/// "Composed MIR", "Skippable Bodies Keep, Compare and Skip", "Root Content Adapters" and
/// "Composed MIR Dump" (D19 of `compose-transform`).
const COMPOSED_SCENARIOS: &[&str] = &[
    "composer-passed-to-composable-calls",
    "a-skippable-body-keeping-a-borrow",
    "a-template-and-a-closure-kept-for-a-call",
    "a-composable-lambda-takes-the-composer",
    "a-skippable-body-and-its-restart-closure",
    "a-composition-started-in-mir",
    "dumping-composed-mir",
    "composed-remember-of-a-state",
    "a-toolkit-composable-calls-its-node-function",
    "the-composer-read-in-a-composable",
    "a-node-function-s-body",
];

/// The scenarios of the `code-generation` spec whose cases must hold a `layout.snap`: those of
/// the requirements on struct, enum, nullable and generic instance layouts, and "A type without
/// a layout yet".
const LAYOUT_SCENARIOS: &[&str] = &[
    "a-thunk-between-a-class-and-a-generic-interface",
    "dumping-the-layout-of-a-generic-class",
    "layout-of-a-composition",
    "layout-of-a-state-handle",
    "value-struct-definition",
    "fields-ordered-by-alignment",
    "fields-of-every-width",
    "payload-free-enum",
    "recursive-enum-with-heap-indirection",
    "a-small-payload-follows-the-tag",
    "a-nullable-integer",
    "an-optional-borrow-is-one-pointer",
    "a-generic-struct-at-concrete-types",
    "a-type-without-a-layout-yet",
    "a-struct-holding-a-string",
    "a-nullable-string",
    "a-struct-holding-a-list",
    "layout-of-a-struct-holding-a-function-value",
    "the-layout-of-words",
    "dumping-the-layout-of-a-class",
    "dumping-the-tables-of-a-class",
];

const SNAPSHOTS: &[Snapshot] = &[
    Snapshot {
        file: "typed-tree.snap",
        required_for: |spec, dir| spec == "typed-tree" || dir.starts_with("typed-tree"),
        dump: |entry| {
            prism_cli::dump_typed_tree(entry)
                .map(|dump| dump.text)
                .map_err(|err| err.render())
        },
    },
    Snapshot {
        file: "mir.snap",
        required_for: |spec, dir| spec == "mir" || dir.starts_with("mir"),
        dump: |entry| {
            prism_cli::dump_mir(entry)
                .map(|dump| dump.text)
                .map_err(|err| err.render())
        },
    },
    Snapshot {
        file: "elaborated-mir.snap",
        required_for: |spec, dir| {
            spec == "mir"
                && ELABORATED_SCENARIOS
                    .iter()
                    .any(|scenario| dir.split("--").next() == Some(scenario))
        },
        dump: |entry| {
            prism_cli::dump_elaborated_mir(entry)
                .map(|dump| dump.text)
                .map_err(|err| err.render())
        },
    },
    Snapshot {
        file: "composed-mir.snap",
        required_for: |spec, dir| {
            spec == "mir"
                && COMPOSED_SCENARIOS
                    .iter()
                    .any(|scenario| dir.split("--").next() == Some(scenario))
        },
        dump: |entry| {
            prism_cli::dump_composed_mir(entry)
                .map(|dump| dump.text)
                .map_err(|err| err.render())
        },
    },
    Snapshot {
        file: "counted-mir.snap",
        required_for: |spec, dir| {
            spec == "mir"
                && COUNTED_SCENARIOS
                    .iter()
                    .any(|scenario| dir.split("--").next() == Some(scenario))
        },
        dump: |entry| {
            prism_cli::dump_counted_mir(entry)
                .map(|dump| dump.text)
                .map_err(|err| err.render())
        },
    },
    Snapshot {
        file: "naive-counted-mir.snap",
        required_for: |spec, dir| {
            spec == "mir"
                && NAIVE_COUNTED_SCENARIOS
                    .iter()
                    .any(|scenario| dir.split("--").next() == Some(scenario))
        },
        dump: |entry| {
            prism_cli::dump_counted_mir_in(entry, &prism_mir::counts::Mode::naive())
                .map(|dump| dump.text)
                .map_err(|err| err.render())
        },
    },
    Snapshot {
        file: "instances-mir.snap",
        required_for: |spec, dir| {
            spec == "mir"
                && INSTANCE_SCENARIOS
                    .iter()
                    .any(|scenario| dir.split("--").next() == Some(scenario))
        },
        dump: |entry| prism_cli::dump_instance_mir(entry).map_err(|err| err.render()),
    },
    Snapshot {
        file: "layout.snap",
        required_for: |spec, dir| {
            spec == "code-generation"
                && LAYOUT_SCENARIOS
                    .iter()
                    .any(|scenario| dir.split("--").next() == Some(scenario))
        },
        dump: |entry| prism_cli::dump_layout(entry).map_err(|err| err.render()),
    },
];

/// Whether `case` must hold `snapshot`.
fn needs_snapshot(case: &Case, snapshot: &Snapshot) -> bool {
    let (spec, dir) = case.name.split_once('/').unwrap();
    (snapshot.required_for)(spec, dir)
}

/// Compares each dump of `entry` with the case's snapshot, or writes it with `PRISM_BLESS`.
fn check_snapshot(case: &Case, entry: &Path) -> Result<(), String> {
    for snapshot in SNAPSHOTS {
        check_one_snapshot(case, entry, snapshot)?;
    }
    Ok(())
}

/// The typed trees, or with `mir` the MIR, of the injected modules of a library case, in name
/// order.
fn library_dump(case: &Case, entry: &Path, mir: bool) -> Result<String, String> {
    let options = case_options(case);
    let mut text = String::new();
    for (module, _) in library_modules(case) {
        let (tree, lowered) = prism_cli::dump_library_module(entry, &options.library, &module)
            .map_err(|err| err.render())?;
        match (mir, lowered) {
            (false, _) => text.push_str(&tree.text),
            (true, Some(lowered)) => text.push_str(&lowered.text),
            (true, None) => {
                return Err(tree
                    .type_errors
                    .map(|errors| errors.render())
                    .unwrap_or_default())
            }
        }
    }
    Ok(text)
}

/// The composed MIR of the injected modules of a library case, in name order.
fn library_composed_dump(case: &Case, entry: &Path) -> Result<String, String> {
    let options = case_options(case);
    let mut text = String::new();
    for (module, _) in library_modules(case) {
        let dump = prism_cli::dump_library_module_composed(entry, &options.library, &module)
            .map_err(|err| err.render())?;
        text.push_str(&dump.text);
    }
    Ok(text)
}

fn check_one_snapshot(case: &Case, entry: &Path, snapshot: &Snapshot) -> Result<(), String> {
    let path = case.dir.join(snapshot.file);
    if !path.exists() && !needs_snapshot(case, snapshot) {
        return Ok(());
    }
    let dumped = match (&case.library, snapshot.file) {
        (Some(_), "typed-tree.snap") => library_dump(case, entry, false),
        (Some(_), "mir.snap") => library_dump(case, entry, true),
        (Some(_), "composed-mir.snap") => library_composed_dump(case, entry),
        (Some(_), file) => Err(format!("a library case holds no {}", file)),
        (None, _) => (snapshot.dump)(entry),
    };
    let actual = match dumped {
        Ok(text) => text,
        Err(err) => {
            return Err(format!(
                "{}: nothing to compare with {}:\n{}",
                case.name, snapshot.file, err
            ))
        }
    };
    if std::env::var_os("PRISM_BLESS").is_some() {
        fs::write(&path, &actual).unwrap();
        return Ok(());
    }
    match fs::read_to_string(&path) {
        Ok(expected) if expected == actual => Ok(()),
        Ok(expected) => Err(format!(
            "{}: stale {} (re-bless with PRISM_BLESS=1):\n--- expected\n{}--- actual\n{}",
            case.name, snapshot.file, expected, actual
        )),
        Err(_) => Err(format!(
            "{}: missing {} (write it with PRISM_BLESS=1):\n{}",
            case.name, snapshot.file, actual
        )),
    }
}

/// `(code, retired)` rows of the catalog tables in the diagnostics spec.
fn catalog() -> Vec<(String, bool)> {
    let spec =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../openspec/specs/diagnostics/spec.md");
    let text = fs::read_to_string(spec).unwrap();
    text.lines()
        .filter_map(|l| {
            let rest = l.strip_prefix("| `E")?;
            let code = format!("E{}", &rest[..4]);
            Some((code, l.contains("(retired)")))
        })
        .collect()
}

fn fixture_codes_match_the_diagnostics_catalog(cases: &[Case]) {
    let catalog = catalog();
    assert!(catalog.len() > 20, "catalog not parsed");
    let live: BTreeSet<_> = catalog
        .iter()
        .filter(|(_, retired)| !retired)
        .map(|(c, _)| c.clone())
        .collect();

    let mut used = BTreeSet::new();
    for case in cases {
        // The diagnostics `prism run` reports count as exercised (D21 of `codegen-core`).
        if case.run_status.is_some() {
            let stderr = fs::read_to_string(case.dir.join("stderr.snap")).unwrap_or_default();
            for code in codes_in(&stderr) {
                assert!(
                    live.contains(&code),
                    "{}: `{}` in stderr.snap is not a live code in the diagnostics catalog",
                    case.name,
                    code
                );
                used.insert(code);
            }
        }
        for code in &case.expected {
            assert!(
                live.contains(code),
                "{}: `{}` is not a live code in the diagnostics catalog",
                case.name,
                code
            );
            if !case.pinned_current {
                used.insert(code.clone());
            }
        }
    }

    let exempt: BTreeSet<_> = UNFIXTURED_CODES
        .iter()
        .map(|(c, _)| c.to_string())
        .collect();
    let uncovered: Vec<_> = live
        .iter()
        .filter(|c| !used.contains(*c) && !exempt.contains(*c))
        .collect();
    assert!(
        uncovered.is_empty(),
        "catalog codes with no fixture (add one or an UNFIXTURED_CODES entry): {:?}",
        uncovered
    );
    for code in &exempt {
        assert!(
            !used.contains(code),
            "{} now has a fixture; drop it from UNFIXTURED_CODES",
            code
        );
    }
}

fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The text of capability `spec`'s main spec, the implemented behaviour, if it exists. Checks
/// that *demand* something of the code (a session a scenario names, for instance) read only
/// this: a proposed change that is not implemented yet must never break the test suite.
fn main_spec_text(spec: &str) -> Option<String> {
    let openspec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../openspec");
    fs::read_to_string(openspec.join("specs").join(spec).join("spec.md")).ok()
}

/// The texts of capability `spec`: its main spec, and the delta spec of every active (not yet
/// archived) change that touches it, so a change's fixtures can name its new scenarios before
/// the change is archived into the main specs. Only checks that *permit* a name may read the
/// deltas; demands come from `main_spec_text`, since an active change may be merely proposed.
fn spec_texts(spec: &str) -> Vec<String> {
    let openspec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../openspec");
    let mut paths = vec![openspec.join("specs").join(spec).join("spec.md")];
    if let Ok(changes) = fs::read_dir(openspec.join("changes")) {
        let mut changes: Vec<_> = changes
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "archive"))
            .collect();
        changes.sort();
        paths.extend(
            changes
                .into_iter()
                .map(|c| c.join("specs").join(spec).join("spec.md")),
        );
    }
    paths
        .iter()
        .filter_map(|p| fs::read_to_string(p).ok())
        .collect()
}

/// Scenarios removed when `kotlin-collections` replaced the built-in single-owner `List<T>`
/// with Kotlin's shared collection interfaces. Per `collections` ("Scenarios Written Before
/// Lists Were Shared"), their fixtures keep their original names and pin Kotlin's output.
const RETIRED_LIST_SCENARIOS: &[(&str, &str)] = &[
    ("code-generation", "a-struct-holding-a-list"),
    (
        "code-generation",
        "empty-lists-and-lists-of-zero-sized-elements-allocate-nothing",
    ),
    ("code-generation", "growing-during-a-million-adds"),
    ("collections", "a-list-of-handlers"),
    ("collections", "a-non-integer-index-rejected"),
    ("collections", "a-recursive-type-through-a-list"),
    ("collections", "a-sum-past-the-largest-int-wraps"),
    (
        "collections",
        "adding-to-a-list-while-iterating-it-rejected",
    ),
    ("collections", "an-extension-on-lists"),
    ("collections", "any-stops-early"),
    ("collections", "arguments-are-moved-into-the-list"),
    (
        "collections",
        "arguments-read-the-list-before-a-mutating-call",
    ),
    (
        "collections",
        "borrows-and-wrong-arity-in-the-element-type-rejected",
    ),
    ("collections", "calling-the-size-rejected"),
    (
        "collections",
        "changing-a-list-by-index-during-an-indexed-loop",
    ),
    ("collections", "cloning-lists"),
    ("collections", "comparing-lists-and-searching-them"),
    (
        "collections",
        "comparing-lists-of-a-type-parameter-rejected",
    ),
    (
        "collections",
        "conflicting-or-missing-element-types-rejected",
    ),
    ("collections", "counting-and-finding"),
    ("collections", "destructuring-a-list-rejected"),
    (
        "collections",
        "element-types-from-arguments-joins-and-expected-types",
    ),
    (
        "collections",
        "extensions-named-like-built-in-members-rejected",
    ),
    ("collections", "filter-consumes-its-list"),
    ("collections", "filtering-strings-frees-the-rest"),
    ("collections", "helpers-over-a-list-of-structs"),
    ("collections", "holding-an-element-across-an-add-rejected"),
    ("collections", "iterating-a-list-of-scalars"),
    ("collections", "iterating-a-temporary-list"),
    ("collections", "iterating-elements-that-own-storage"),
    ("collections", "iterating-mutably"),
    ("collections", "lists-are-invariant"),
    ("collections", "lists-in-signatures-and-fields"),
    ("collections", "markers-of-types-holding-lists"),
    ("collections", "matching-a-list"),
    ("collections", "members-through-implicit-this"),
    ("collections", "membership-in-a-list"),
    (
        "collections",
        "membership-in-a-list-of-a-type-parameter-rejected",
    ),
    ("collections", "moving-an-element-out-rejected"),
    (
        "collections",
        "mutating-a-list-that-is-not-a-mutable-place-rejected",
    ),
    ("collections", "nested-lists"),
    ("collections", "reading-a-list-iterated-mutably-rejected"),
    ("collections", "reading-and-changing-a-list"),
    ("collections", "reading-borrowing-and-writing-elements"),
    ("collections", "reading-the-size"),
    ("collections", "removing-gives-the-element-by-move"),
    (
        "collections",
        "replacing-moving-or-dropping-a-list-while-an-element-is-borrowed-rejected",
    ),
    ("collections", "returning-an-element-borrow"),
    ("collections", "running-the-mapping-helpers"),
    ("collections", "searching-borrows-the-element"),
    ("collections", "spreading-a-list-into-listof"),
    ("collections", "storing-a-borrowing-closure-rejected"),
    (
        "collections",
        "storing-a-closure-that-copies-through-a-borrow",
    ),
    ("collections", "the-name-list-is-built-in"),
    ("collections", "two-elements-borrowed-mutably-rejected"),
    ("collections", "visiting-with-indices"),
    (
        "collections",
        "writing-a-field-of-an-element-of-a-shared-list",
    ),
    (
        "collections",
        "writing-an-element-of-a-list-that-is-not-mutable-rejected",
    ),
    (
        "collections",
        "writing-through-a-shared-loop-variable-rejected",
    ),
    ("collections", "wrong-element-types-rejected"),
    ("execution", "a-list-index-out-of-range"),
    ("execution", "a-list-of-handlers"),
    ("execution", "a-tree-of-nodes-with-child-lists"),
    ("execution", "building-and-changing-a-list"),
    ("execution", "cloning-a-list-is-deep"),
    ("execution", "closures-as-vararg-elements"),
    ("execution", "comparing-and-searching"),
    ("execution", "handlers-that-own-their-captures"),
    ("execution", "iterating-a-temporary-list-of-strings"),
    ("execution", "lists-in-generic-code-and-top-level-values"),
    ("execution", "lists-in-structs-and-nested-lists"),
    ("execution", "lists-of-enums-and-boxes"),
    ("execution", "lists-of-strings"),
    ("execution", "negative-indices-and-bad-removals"),
    ("execution", "reading-a-list"),
    ("execution", "strings-moved-into-a-vararg-are-freed-once"),
    ("execution", "summing-skipping-and-stopping"),
    ("execution", "taking-an-element-out-of-a-vararg"),
    ("execution", "updating-elements-in-a-loop"),
    ("mir", "borrowing-an-element-of-a-list-behind-a-reference"),
    ("mir", "built-in-list-calls"),
    ("mir", "for-loop-over-a-list"),
    ("mir", "reading-and-writing-elements"),
    (
        "standard-library",
        "an-intrinsic-s-operator-flag-must-match-the-catalog",
    ),
    ("standard-library", "helpers-are-imported"),
    ("standard-library", "listof-is-written-in-prism"),
    ("standard-library", "the-list-membership-operator"),
    ("typed-tree", "built-in-list-calls-and-element-places"),
    ("typed-tree", "vararg-arguments-in-the-typed-tree"),
    ("vararg-parameters", "a-borrowed-element-type-rejected"),
    ("vararg-parameters", "closures-as-elements"),
    ("vararg-parameters", "forwarding-a-list"),
    ("vararg-parameters", "spreading-a-borrowed-list-rejected"),
    ("vararg-parameters", "taking-elements-out-of-the-list"),
];

/// Scenarios removed when `shared-function-values` (D-025) replaced `escaping`, `&F`,
/// inline/allocated closure environments, and closure durability with Kotlin's shared function
/// values. Per `shared-function-values` Task 7.1, their fixtures keep their original names and
/// pin shared function-value behavior.
const RETIRED_FUNCTION_VALUE_SCENARIOS: &[(&str, &str)] = &[
    (
        "code-generation",
        "a-closure-built-in-an-earlier-iteration-still-runs",
    ),
    (
        "code-generation",
        "a-handler-capturing-one-handle-allocates-nothing",
    ),
    (
        "code-generation",
        "a-handler-copying-a-field-through-a-borrow-allocates-nothing",
    ),
    ("code-generation", "a-writing-closure-allocates-nothing"),
    (
        "code-generation",
        "an-escaping-parameter-is-represented-alike",
    ),
    ("code-generation", "an-owning-closure-allocates-once"),
    (
        "code-generation",
        "dropping-a-struct-holding-a-function-value",
    ),
    (
        "code-generation",
        "the-environment-s-drop-function-in-the-ir-dump",
    ),
    ("compilation-and-abi", "escaping-parameters-round-trip"),
    ("ownership", "a-borrowed-var-capture-is-unaffected"),
    (
        "ownership",
        "a-field-of-an-enclosing-closure-s-capture-is-copied",
    ),
    ("ownership", "capturing-a-field-of-a-var-by-value"),
    ("ownership", "capturing-a-var-by-value"),
    ("ownership", "capturing-a-written-var-by-value"),
    ("ownership", "capturing-what-the-closure-cannot-take"),
    (
        "references",
        "a-callback-declared-as-a-function-reference-is-kept",
    ),
    (
        "references",
        "a-callback-parameter-called-during-the-call-runs",
    ),
    (
        "references",
        "a-callback-parameter-kept-by-the-composition-rejected",
    ),
    ("references", "a-closure-bound-to-a-local-first"),
    (
        "references",
        "a-closure-capturing-an-element-of-a-state-s-list-rejected",
    ),
    ("references", "a-closure-kept-past-a-block"),
    ("references", "a-closure-passed-to-an-escaping-parameter"),
    (
        "references",
        "a-closure-passed-to-an-unmarked-parameter-keeps-borrowing",
    ),
    (
        "references",
        "a-closure-returning-its-implicit-reference-parameter",
    ),
    (
        "references",
        "a-closure-stored-outside-a-binding-s-block-owns-it",
    ),
    ("references", "a-closure-without-captures-may-escape"),
    (
        "references",
        "a-conflict-does-not-make-a-closure-own-its-capture",
    ),
    ("references", "a-handler-that-captures-a-local-string"),
    (
        "references",
        "a-helper-forwarding-a-callback-into-a-modifier",
    ),
    (
        "references",
        "a-modifier-given-by-reference-is-moved-into-the-composition",
    ),
    (
        "references",
        "a-modifier-holding-a-local-s-callback-rejected",
    ),
    (
        "references",
        "a-modifier-made-through-a-function-value-rejected",
    ),
    (
        "references",
        "a-modifier-s-callback-in-a-composable-body-is-kept",
    ),
    ("references", "a-nested-closure-captured-by-an-escaping-one"),
    (
        "references",
        "a-remembered-modifier-with-a-callback-rejected",
    ),
    ("references", "a-row-s-callbacks-capture-their-item"),
    ("references", "an-escaping-closure-capturing-a-reference"),
    (
        "references",
        "an-escaping-closure-copies-the-field-it-reads",
    ),
    (
        "references",
        "an-escaping-closure-copying-through-a-reference",
    ),
    (
        "references",
        "an-implicit-function-typed-parameter-escapes-only-when-escaping",
    ),
    ("references", "an-unmarked-parameter-cannot-escape"),
    (
        "references",
        "boxed-and-generic-closures-own-their-captures",
    ),
    ("references", "escaping-closures-own-their-captures"),
    ("references", "escaping-through-an-escaping-parameter"),
    ("references", "only-the-outlived-capture-is-owned"),
    (
        "references",
        "paths-that-a-closure-cannot-copy-keep-the-reference",
    ),
    ("references", "storing-an-escaping-parameter"),
    ("references", "what-a-row-s-callbacks-capture"),
    ("syntax", "escaping-on-another-type-rejected"),
    ("syntax", "escaping-parameters"),
    ("type-system", "a-callback-forwarded-and-shared"),
    (
        "type-system",
        "a-closure-s-parameters-take-the-expected-flags",
    ),
    ("type-system", "a-function-name-given-as-a-callback"),
    ("type-system", "escaping-types-in-diagnostics-and-dumps"),
    (
        "type-system",
        "unmarked-parameters-convert-to-escaping-ones",
    ),
];

fn fixture_names_match_spec_scenarios(cases: &[Case]) {
    let mut unknown = Vec::new();
    let retired: BTreeSet<(&str, &str)> = RETIRED_LIST_SCENARIOS
        .iter()
        .chain(RETIRED_FUNCTION_VALUE_SCENARIOS.iter())
        .copied()
        .collect();
    let mut used_retired: BTreeSet<(&str, &str)> = BTreeSet::new();
    // The scenario slugs of each spec, read once per spec rather than once per case.
    let mut slugs_of: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for case in cases {
        let (spec, dir) = case.name.split_once('/').unwrap();
        let slugs = slugs_of.entry(spec).or_insert_with(|| {
            let texts = spec_texts(spec);
            assert!(
                !texts.is_empty(),
                "no spec named '{}' for fixture {}",
                spec,
                case.name
            );
            scenario_slugs(&texts)
        });
        let scenario = dir.split("--").next().unwrap();
        if slugs.contains(scenario) {
            assert!(
                !retired.contains(&(spec, scenario)),
                "retired scenario allowlist contains active scenario '{}/{}'",
                spec,
                scenario
            );
        } else if retired.contains(&(spec, scenario)) {
            used_retired.insert((spec, scenario));
        } else {
            unknown.push(case.name.clone());
        }
    }
    assert!(
        unknown.is_empty(),
        "fixtures whose name does not start with a scenario slug of their spec: {:#?}",
        unknown
    );
    let unused_retired: Vec<_> = retired.difference(&used_retired).copied().collect();
    assert!(
        unused_retired.is_empty(),
        "retired scenario allowlist entries with no fixture on disk: {:#?}",
        unused_retired
    );
}

/// typed-tree: "Error-free trees". Builds the typed tree of the entry file of every case that
/// reaches Phase 2 and checks its structural invariants (`TypedFile::validate`), with the
/// error-free invariants when the entry has no type error.
fn fixture_typed_trees_are_well_formed(cases: &[Case]) {
    let mut violations = Vec::new();
    let mut validated = 0;
    for case in cases {
        let entry = entry_of(case);
        if !entry.is_file() {
            continue;
        }
        let Ok(dump) = prism_cli::dump_typed_tree(&entry) else {
            continue;
        };
        validated += 1;
        let error_free = dump.type_errors.is_none();
        if case.expected.is_empty() {
            assert!(
                error_free,
                "{}: expected ok, but has type errors",
                case.name
            );
        }
        for violation in dump.tree.validate(error_free) {
            violations.push(format!("{}: {}", case.name, violation));
        }
    }
    assert!(validated > 200, "only {} trees validated", validated);
    assert!(
        violations.is_empty(),
        "{} typed-tree violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// typed-tree: "Error-free trees", over `examples/`. Every example, the UI apps and the tour
/// included, builds a well-formed, error-free typed tree (`example-apps`, "Every Example Checks,
/// Is Formatted and Runs").
fn example_typed_trees_are_well_formed() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files = Vec::new();
    prism_files(&examples, &mut files);
    assert!(!files.is_empty(), "no examples found");
    let mut violations = Vec::new();
    for file in &files {
        let dump = match prism_cli::dump_typed_tree(file) {
            Ok(dump) => dump,
            Err(err) => panic!("{}: no typed tree:\n{}", file.display(), err.render()),
        };
        let error_free = dump.type_errors.is_none();
        assert!(
            error_free,
            "{}: type errors:\n{}",
            file.display(),
            dump.type_errors.map(|e| e.render()).unwrap_or_default()
        );
        for violation in dump.tree.validate(error_free) {
            violations.push(format!("{}: {}", file.display(), violation));
        }
    }
    assert!(
        violations.is_empty(),
        "{} typed-tree violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// mir: "Error-free MIR". Lowers the entry file of every case whose entry typechecks and checks
/// the MIR's structural invariants (`MirFile::validate`), reporting every violation and every
/// lowering crash at once.
fn fixture_mir_is_well_formed(cases: &[Case]) {
    let mut violations = Vec::new();
    let mut validated = 0;
    for case in cases {
        let entry = entry_of(case);
        if !entry.is_file() {
            continue;
        }
        let Ok(dump) = prism_cli::dump_typed_tree(&entry) else {
            continue;
        };
        if dump.type_errors.is_some() {
            continue;
        }
        validated += 1;
        match std::panic::catch_unwind(|| prism_mir::lower_file(&dump.tree)) {
            Ok(mir) => {
                for violation in mir.validate() {
                    violations.push(format!("{}: {}", case.name, violation));
                }
            }
            Err(panic) => violations.push(format!(
                "{}: lowering panicked: {:?}",
                case.name,
                panic_message(&panic)
            )),
        }
    }
    assert!(validated > 300, "only {} files lowered", validated);
    assert!(
        violations.is_empty(),
        "{} MIR violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// mir: "Error-free MIR", over `examples/`: every example lowers to well-formed MIR.
fn example_mir_is_well_formed() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files = Vec::new();
    prism_files(&examples, &mut files);
    let mut violations = Vec::new();
    for file in &files {
        let mir = match prism_cli::dump_mir(file) {
            Ok(dump) => dump.mir,
            Err(err) => panic!("{}: no MIR:\n{}", file.display(), err.render()),
        };
        for violation in mir.validate() {
            violations.push(format!("{}: {}", file.display(), violation));
        }
    }
    assert!(
        violations.is_empty(),
        "{} MIR violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// mir: "Error-free MIR", after borrow checking. Elaborates the entry file of every case that
/// passes `prism check` and checks the elaborated MIR's structural invariants
/// (`MirFile::validate`) and its drops (`prism_borrowck::verify_elaborated`), reporting every
/// violation and every crash at once.
fn fixture_elaborated_mir_is_well_formed(cases: &[Case]) {
    let mut violations = Vec::new();
    let mut verified = 0;
    for case in cases {
        // A library case's program needs its injected modules, which the dumps do not take.
        if !case.expected.is_empty() || case.library.is_some() {
            continue;
        }
        let entry = entry_of(case);
        if !entry.is_file() {
            continue;
        }
        verified += 1;
        let elaborate = || {
            prism_cli::dump_elaborated_mir(&entry)
                .map(|dump| dump.mir)
                .map_err(|err| err.render())
        };
        match std::panic::catch_unwind(elaborate) {
            Ok(Ok(mir)) => {
                for violation in mir.validate() {
                    violations.push(format!("{}: {}", case.name, violation));
                }
                for violation in prism_borrowck::verify_elaborated(&mir) {
                    violations.push(format!("{}: {}", case.name, violation));
                }
                // Its composed MIR is well formed too (D19 of `compose-transform`).
                let composed = std::panic::catch_unwind(|| prism_cli::compose_file(mir.clone()));
                match composed {
                    Ok(composed) => {
                        for violation in composed.validate() {
                            violations.push(format!("{} (composed): {}", case.name, violation));
                        }
                    }
                    Err(panic) => violations.push(format!(
                        "{}: the compose transform panicked: {}",
                        case.name,
                        panic_message(&panic)
                    )),
                }
            }
            Ok(Err(rendered)) => {
                violations.push(format!("{}: no elaborated MIR:\n{}", case.name, rendered))
            }
            Err(panic) => violations.push(format!(
                "{}: elaboration panicked: {:?}",
                case.name,
                panic_message(&panic)
            )),
        }
    }
    assert!(verified > 200, "only {} files elaborated", verified);
    assert!(
        violations.is_empty(),
        "{} elaborated MIR violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// mir: "Error-free MIR", after borrow checking, over `examples/`: every example elaborates to
/// well-formed MIR whose drops verify.
fn example_elaborated_mir_is_well_formed() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files = Vec::new();
    prism_files(&examples, &mut files);
    let mut violations = Vec::new();
    for file in &files {
        let mir = match prism_cli::dump_elaborated_mir(file) {
            Ok(dump) => dump.mir,
            Err(err) => panic!("{}: no elaborated MIR:\n{}", file.display(), err.render()),
        };
        for violation in mir.validate() {
            violations.push(format!("{}: {}", file.display(), violation));
        }
        for violation in prism_borrowck::verify_elaborated(&mir) {
            violations.push(format!("{}: {}", file.display(), violation));
        }
    }
    assert!(
        violations.is_empty(),
        "{} elaborated MIR violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// The violations of the counted MIR of `units` (composed files), in the naive mode and with
/// every rule (task 1.5 of `count-optimizer`): `MirFile::validate` over the counted file, and
/// `prism_mir::counts::verify_counted` over each body the backend lowers, its holdings at raise
/// sites checked against the records the shadow frame may hold.
fn counted_violations(
    label: &str,
    units: &[prism_mir::MirFile],
    violations: &mut Vec<String>,
) -> CountTally {
    use prism_mir::counts::{
        body_counts_in, continued_blocks, count_file, verify_counted, Decisions, Mode,
    };
    let mut tally = CountTally::default();
    for mode in [Mode::naive(), Mode::all()] {
        let decisions = Decisions::default();
        let in_place_decisions = Decisions::default();
        for unit in units {
            let counted = count_file(unit, &mode, &decisions);
            if mode == Mode::all() {
                tally.add(unit, &counted);
            }
            // What the validator says of the counted file and not of the composed one: the
            // library's files, which no other test validates, have violations of their own
            // (boxes of `Any?` into `Any` in `ArrayList`), which the pass does not cause.
            let composed: std::collections::HashSet<String> = unit.validate().into_iter().collect();
            for violation in counted.validate() {
                if !composed.contains(&violation) {
                    violations.push(format!("{} ({}): {}", label, mode.key(), violation));
                }
            }
            for (id, body) in counted.bodies.iter() {
                if !body.type_parameters.is_empty() {
                    continue;
                }
                let recorded = prism_codegen::record_candidates(body, &counted.types);
                // The backend reads lent locals and R3 hand-ons in place on the composed body:
                // verify that it makes the same lent and shadow-record decisions as `count_file`.
                let composed_body = &unit.bodies[id];
                let continued = continued_blocks(composed_body);
                let counts = body_counts_in(unit, id, &continued, &mode, &in_place_decisions);
                let in_place_recorded = prism_codegen::record_candidates_with_counts(
                    composed_body,
                    &unit.types,
                    &counts,
                );
                if in_place_recorded != recorded[..composed_body.locals.len()] {
                    violations.push(format!(
                        "{} ({}): in-place shadow records disagree with count_body in {}",
                        label,
                        mode.key(),
                        unit.body_name(id)
                    ));
                }
                for violation in verify_counted(
                    &counted,
                    id,
                    Some(&recorded),
                    &prism_codegen::external_raises,
                ) {
                    violations.push(format!("{} ({}): {}", label, mode.key(), violation));
                }
            }
        }
        if in_place_decisions.made() != decisions.made() {
            violations.push(format!(
                "{} ({}): in-place decision count ({}) disagrees with count_file ({})",
                label,
                mode.key(),
                in_place_decisions.made(),
                decisions.made()
            ));
        }
    }
    tally
}

/// What the count pass removed from a set of units in the default mode (`count-optimizer`):
/// the shares and counted drops of the composed MIR, and the shares fused, the immediates and
/// the elements made lent.
#[derive(Default)]
struct CountTally {
    shares: usize,
    counted_drops: usize,
    fused_shares: usize,
    lent: usize,
}

impl CountTally {
    fn add(&mut self, composed: &prism_mir::MirFile, counted: &prism_mir::MirFile) {
        use prism_mir::{Rvalue, StatementKind, TerminatorKind};
        let shares = |file: &prism_mir::MirFile| {
            file.bodies
                .iter()
                .filter(|(_, body)| body.type_parameters.is_empty())
                .flat_map(|(_, body)| body.blocks.iter())
                .flat_map(|(_, block)| block.statements.iter())
                .filter(|statement| {
                    matches!(&statement.kind, StatementKind::Assign(_, rvalue)
                        if matches!(**rvalue, Rvalue::Share(_)))
                })
                .count()
        };
        let before = shares(composed);
        self.shares += before;
        // The conventions add a share where a lent argument is moved into an owned position
        // (D3 of `count-optimizer`), so the difference is a floor of what fusion removed.
        self.fused_shares += before.saturating_sub(shares(counted));
        for (_, body) in composed.bodies.iter() {
            if !body.type_parameters.is_empty() {
                continue;
            }
            for (_, block) in body.blocks.iter() {
                if let TerminatorKind::Drop { place, .. } = &block.terminator.kind {
                    if place.projections.is_empty()
                        && prism_mir::counts::is_counted(&body.locals[place.local].ty)
                    {
                        self.counted_drops += 1;
                    }
                }
            }
        }
        self.lent += counted
            .bodies
            .iter()
            .map(|(_, body)| body.lent_locals.iter().filter(|lent| **lent).count())
            .sum::<usize>();
    }

    fn describe(&self) -> String {
        format!(
            "{} shares and {} counted drops; {} shares fused, {} locals lent (fused shares, immediates and elements), so {} releases removed",
            self.shares, self.counted_drops, self.fused_shares, self.lent, self.lent
        )
    }
}

/// mir: "Counted MIR". The counted MIR of the entry file of every case that passes `prism
/// check`, in both counting modes, balances: every owned counted local is released or moved
/// once after each write on every path, has a record wherever it may be held across a raise
/// site, and every lent local meets its rule (`prism_mir::counts::verify_counted`).
fn fixture_counted_mir_is_balanced(cases: &[Case]) {
    let mut violations = Vec::new();
    let mut tally = CountTally::default();
    let mut verified = 0;
    for case in cases {
        // A library case's program needs its injected modules, which the dumps do not take.
        if !case.expected.is_empty() || case.library.is_some() {
            continue;
        }
        let entry = entry_of(case);
        if !entry.is_file() {
            continue;
        }
        let composed = match prism_cli::dump_composed_mir(&entry) {
            Ok(dump) => dump.mir,
            Err(_) => continue,
        };
        verified += 1;
        let check = || {
            let mut found = Vec::new();
            let tally = counted_violations(&case.name, std::slice::from_ref(&composed), &mut found);
            (found, tally)
        };
        match std::panic::catch_unwind(check) {
            Ok((found, found_tally)) => {
                violations.extend(found);
                tally.shares += found_tally.shares;
                tally.counted_drops += found_tally.counted_drops;
                tally.fused_shares += found_tally.fused_shares;
                tally.lent += found_tally.lent;
            }
            Err(panic) => violations.push(format!(
                "{}: the count pass or its checker panicked: {}",
                case.name,
                panic_message(&panic)
            )),
        }
    }
    assert!(verified > 200, "only {} files counted", verified);
    println!(
        "counted MIR of the fixtures' entry files: {}",
        tally.describe()
    );
    assert!(
        violations.is_empty(),
        "{} counted MIR violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// mir: "Counted MIR", over the programs of `examples/`: every unit the backend lowers for each
/// example entry (its files, the library files it reaches, compiled from their sources, and its
/// instances) balances in both counting modes.
fn example_counted_mir_is_balanced() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files = Vec::new();
    prism_files(&examples, &mut files);
    let mut violations = Vec::new();
    let mut programs = 0;
    for file in &files {
        let source = fs::read_to_string(file).unwrap_or_default();
        if !source.contains("fun main(") {
            continue;
        }
        let units = match prism_cli::program_composed_mir(file) {
            Ok(units) => units,
            Err(err) => panic!("{}: no composed MIR:\n{}", file.display(), err.render()),
        };
        programs += 1;
        let tally = counted_violations(&file.display().to_string(), &units, &mut violations);
        println!("counted MIR of {}: {}", file.display(), tally.describe());
    }
    assert!(programs >= 4, "only {} example programs counted", programs);
    assert!(
        violations.is_empty(),
        "{} counted MIR violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// code-generation: "Symbols Derive from Declaration Paths". Every body of the elaborated MIR of
/// every passing case's entry gets a symbol, and no two bodies of a file share one.
fn fixture_symbols_are_distinct(cases: &[Case]) {
    let mut files = 0;
    for case in cases {
        if !case.expected.is_empty() {
            continue;
        }
        let entry = entry_of(case);
        if !entry.is_file() {
            continue;
        }
        let Ok(dump) = prism_cli::dump_composed_mir(&entry) else {
            continue;
        };
        files += 1;
        let mut seen = BTreeSet::new();
        for (_, body) in dump.mir.bodies.iter() {
            let symbol = prism_codegen::symbols::symbol_of(body, &dump.mir);
            assert!(
                seen.insert(symbol.clone()),
                "{}: two bodies named {}",
                case.name,
                symbol
            );
        }
    }
    assert!(files > 200, "only {} files named", files);
}

/// code-generation: "Unsupported Constructs Are Rejected Before Code Generation". The backend
/// compiles every body of every passing case that its support check accepts, without an internal
/// error or a crash: what the check accepts, the lowering handles. Each entry is compiled alone,
/// its imports' slots left unlinked.
fn supported_fixtures_compile(cases: &[Case]) {
    let mut compiled = 0;
    let mut failures = Vec::new();
    for case in cases {
        if !case.expected.is_empty() {
            continue;
        }
        let entry = entry_of(case);
        if !entry.is_file() {
            continue;
        }
        let Ok(dump) = prism_cli::dump_composed_mir(&entry) else {
            continue;
        };
        if prism_codegen::check_file(&dump.mir).is_err() {
            continue;
        }
        compiled += 1;
        let mir = dump.mir;
        match std::panic::catch_unwind(move || prism_codegen::Program::compile(&[mir]).map(|_| ()))
        {
            Ok(Ok(())) => {}
            // The entry's unit alone does not link when it reads a property of a class of
            // another unit: its offset cells are filled from that unit's layout (D18 of
            // `classes`). The case's own run links the whole program.
            Ok(Err(error))
                if error
                    .to_string()
                    .contains("whose layout no unit of the program gives") => {}
            Ok(Err(error)) => failures.push(format!("{}: {}", case.name, error)),
            Err(panic) => failures.push(format!(
                "{}: code generation panicked: {}",
                case.name,
                panic_message(&panic)
            )),
        }
    }
    assert!(compiled > 100, "only {} files compiled", compiled);
    assert!(
        failures.is_empty(),
        "{} files failed to compile:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn panic_message(panic: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = panic.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = panic.downcast_ref::<&str>() {
        message.to_string()
    } else {
        "<panic>".to_string()
    }
}

/// The passing `loops` cases that use a construct the Tier 1 backend rejects, and the construct.
const LOOPS_BEYOND_THE_BACKEND: &[(&str, &str)] = &[];

/// code-generation: "Unsupported Constructs Are Rejected Before Code Generation". Every passing
/// case of the `loops` spec that uses only scalars, strings, nullables and ranges passes the backend's
/// support check; the others are rejected naming the construct they use.
fn scalar_loop_fixtures_are_supported(cases: &[Case]) {
    let mut supported = 0;
    for case in cases {
        if !case.name.starts_with("loops/") || !case.expected.is_empty() {
            continue;
        }
        let entry = entry_of(case);
        let mir = match prism_cli::dump_elaborated_mir(&entry) {
            Ok(dump) => dump.mir,
            Err(err) => panic!("{}: no elaborated MIR:\n{}", case.name, err.render()),
        };
        let beyond = LOOPS_BEYOND_THE_BACKEND
            .iter()
            .find(|(name, _)| *name == case.name);
        match (prism_codegen::check_file(&mir), beyond) {
            (Ok(()), None) => supported += 1,
            (Err(errors), Some((_, construct))) => {
                let expected = format!("the Tier 1 backend does not support {} yet", construct);
                assert!(
                    errors.iter().all(|error| error.message == expected),
                    "{}: {:?}",
                    case.name,
                    errors
                );
            }
            (Ok(()), Some(_)) => panic!("{} is now supported; drop it from the list", case.name),
            (Err(errors), None) => panic!("{} is rejected: {:?}", case.name, errors),
        }
    }
    assert!(supported >= 11, "only {} loops cases supported", supported);
}

/// The `.events` files of every `sessions` directory under `dir`, in path order.
fn session_scripts(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if !path.is_dir() {
            continue;
        }
        if path.file_name().is_some_and(|name| name == "sessions") {
            let mut scripts: Vec<_> = fs::read_dir(&path)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == "events"))
                .collect();
            scripts.sort();
            out.extend(scripts);
        } else {
            session_scripts(&path, out);
        }
    }
}

/// `path` with its `.` and `..` components resolved lexically.
fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The value of a session script's leading `# <name>: <value>` header line.
fn session_header(script: &str, name: &str) -> Option<String> {
    let prefix = format!("# {}:", name);
    script
        .lines()
        .take_while(|line| line.trim_start().starts_with('#') || line.trim().is_empty())
        .find_map(|line| {
            line.trim()
                .strip_prefix(&prefix)
                .map(|v| v.trim().to_string())
        })
}

/// The slugs of the `#### Scenario:` headings of `texts`.
fn scenario_slugs(texts: &[String]) -> BTreeSet<String> {
    texts
        .iter()
        .flat_map(|text| text.lines())
        .filter_map(|l| l.strip_prefix("#### Scenario:"))
        .map(|t| slug(t.trim()))
        .collect()
}

/// `examples/`, where the sessions run.
fn examples_root() -> PathBuf {
    normalized(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples"))
}

/// The name of the session `script`: its file name without `.events`.
fn session_name(script: &Path) -> String {
    script.file_stem().unwrap().to_string_lossy().to_string()
}

/// example-apps: "Running every session" and "A session named after no scenario". Runs the
/// session `script` of an example app headless under the allocation check, and under a watch
/// session when it edits files, and compares its status and output with the snapshots beside
/// it.
///
/// A session may be named after a scenario of the main spec or of an active change's delta (so
/// a change's sessions can land before it is archived).
fn run_session(script: &Path) -> Result<(), String> {
    let examples = examples_root();
    let texts = spec_texts("example-apps");
    assert!(!texts.is_empty(), "no example-apps spec");
    let name = session_name(script);
    let relative = script.strip_prefix(&examples).unwrap().to_path_buf();
    if !scenario_slugs(&texts).contains(&name) {
        return Err(format!(
            "{}: the session `{}` is named after no example-apps scenario",
            relative.display(),
            name
        ));
    }
    let text = fs::read_to_string(script).unwrap();
    let Some(entry) = session_header(&text, "entry") else {
        return Err(format!("{}: no `# entry:` header", relative.display()));
    };
    let sessions = relative.parent().unwrap();
    let entry = normalized(&sessions.join(entry));
    let watching = text
        .lines()
        .any(|line| line.trim_start().starts_with("edit "));
    let cache = std::env::temp_dir().join(format!(
        "prism_session_cache_{}_{}",
        std::process::id(),
        name,
    ));
    let _ = fs::remove_dir_all(&cache);
    let session = |inject: Option<String>| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_prism"));
        command.arg("run").arg("--check-allocations");
        if let Some(inject) = &inject {
            command.arg(format!("--inject-error={}", inject));
        }
        if watching {
            command
                .arg("--watch")
                .arg("--edits")
                .arg(sessions.join("scripted.edits"));
        }
        match session_header(&text, "headless") {
            Some(size) => command.arg(format!("--headless={}", size)),
            None => command.arg("--headless"),
        };
        command
            .arg("--events")
            .arg(&relative)
            .arg(&entry)
            .current_dir(&examples)
            .env("PRISM_CACHE", &cache)
            .output()
            .expect("prism runs")
    };
    let output = session(None);
    // A session also balances with an error injected at its first entry, its last and two
    // between, or at every one up to 2,000 with `PRISM_INJECT=all` (D19 of `error-returns`).
    let mut injected = Vec::new();
    if !watching {
        let counted = session(Some("count".to_string()));
        let count = String::from_utf8_lossy(&counted.stderr)
            .lines()
            .rev()
            .find_map(|line| {
                line.strip_prefix("inject: ")?
                    .strip_suffix(" function entries")?
                    .parse::<u64>()
                    .ok()
            })
            .unwrap_or(0);
        let mut entries: BTreeSet<u64> = BTreeSet::new();
        if std::env::var_os("PRISM_INJECT").is_some_and(|value| value == "all") {
            entries.extend(1..=count.min(2000));
        } else if count > 0 {
            entries.extend([1, count, 1 + count / 3, 1 + 2 * count / 3]);
        }
        if let Some(log) = std::env::var_os("PRISM_INJECT_LOG") {
            use std::io::Write;
            if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(log) {
                let _ = writeln!(file, "{} {} {}", relative.display(), count, entries.len());
            }
        }
        for at in entries {
            let output = session(Some(at.to_string()));
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            if output.status.code().is_none()
                || stderr.contains("allocation check:")
                || stderr.contains("internal error")
                || reports_misuse(&stderr)
            {
                injected.push(format!(
                    "{}: an error injected at entry {} of {}: status {:?}\n--- stderr\n{}",
                    relative.display(),
                    at,
                    count,
                    output.status.code(),
                    stderr
                ));
            }
        }
    }
    let _ = fs::remove_dir_all(&cache);
    let bless = std::env::var_os("PRISM_BLESS").is_some();
    let mut problems = injected;
    if output.status.code() != Some(0) {
        problems.push(format!(
            "{}: exit status {:?}, expected 0\n--- stderr\n{}",
            relative.display(),
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    for (suffix, actual) in [
        ("stdout.snap", &output.stdout),
        ("stderr.snap", &output.stderr),
    ] {
        let actual = String::from_utf8_lossy(actual).to_string();
        let path = script.with_file_name(format!("{}.{}", name, suffix));
        if bless {
            if actual.is_empty() {
                let _ = fs::remove_file(&path);
            } else {
                fs::write(&path, &actual).unwrap();
            }
            continue;
        }
        let expected = fs::read_to_string(&path).unwrap_or_default();
        if expected != actual {
            problems.push(format!(
                "{}: stale {} (re-bless with PRISM_BLESS=1):\n--- expected\n{}--- actual\n{}",
                relative.display(),
                suffix,
                expected,
                actual
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// example-apps: "Running every session": every session the scenarios of the main spec name,
/// "the session `<name>`" in a WHEN, exists among `scripts`.
///
/// Only the main spec's scenarios demand that the sessions they name exist: a proposed packet
/// whose tasks are unticked names sessions nobody has written yet, and must not fail the suite
/// (its scenarios still permit the sessions that exist, in `run_session`).
fn example_app_sessions_exist(scripts: &[PathBuf]) {
    assert!(!scripts.is_empty(), "no sessions found under examples/");
    let texts = spec_texts("example-apps");
    let main = main_spec_text("example-apps").expect("the example-apps spec");
    let named: BTreeSet<String> = main
        .lines()
        .filter(|l| l.starts_with("- **WHEN**"))
        .filter_map(|l| l.split("the session `").nth(1))
        .filter_map(|rest| rest.split('`').next())
        .map(str::to_string)
        .collect();
    let found: BTreeSet<String> = scripts.iter().map(|script| session_name(script)).collect();
    let mut problems = Vec::new();
    for missing in named.difference(&found) {
        // An active change that renames a session says so in a migration ("`<old>` is renamed
        // `<new>`"); the main spec names the old session until the change is archived.
        let renamed = format!("`{}` is renamed", missing);
        if texts.iter().any(|text| text.contains(&renamed)) {
            continue;
        }
        problems.push(format!(
            "the example-apps scenarios name the session `{}`, which does not exist",
            missing
        ));
    }
    assert!(
        problems.is_empty(),
        "{} session problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// example-apps: "The examples' composables take no state" (`hoisted-state`): no composable
/// declared under `examples/` takes a `State` or a `MutableState`, in a parameter, its receiver
/// or its context. Composables take values and callbacks; states live in state
/// holders that ordinary functions write, as Compose hoists state. The sessions' reload copies
/// (`<name>.prism.v<n>`) are example sources too, so they are read with the `.prism` files.
fn the_examples_composables_take_no_state() {
    fn reload_copies(dir: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                reload_copies(&path, out);
            } else if name.contains(".prism.v") {
                out.push(path);
            }
        }
    }
    let names_a_state_type = |text: &str| {
        text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| word == "State" || word == "MutableState")
    };
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files = Vec::new();
    prism_files(&examples, &mut files);
    let sources = files.len();
    reload_copies(&examples, &mut files);
    assert!(
        files.len() > sources,
        "no reload copy found under {}",
        examples.display()
    );
    let mut composables = 0;
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        let parsed = prism_parser::parse_source(&source)
            .unwrap_or_else(|error| panic!("{} does not parse: {:?}", file.display(), error));
        for declaration in &parsed.declarations {
            let prism_ast::Declaration::Function(function) = declaration else {
                continue;
            };
            if !function.is_compose {
                continue;
            }
            composables += 1;
            let mut types: Vec<String> = function
                .params
                .iter()
                .map(|parameter| parameter.ty.to_string())
                .collect();
            types.extend(
                function
                    .receiver
                    .iter()
                    .map(|receiver| receiver.ty.to_string()),
            );
            types.extend(
                function
                    .context
                    .iter()
                    .map(|context| context.ty.to_string()),
            );
            for text in types {
                assert!(
                    !names_a_state_type(&text),
                    "{}: the composable {} takes a state ({}): hoist it into a state holder and \
                     pass its value and a callback",
                    file.display(),
                    function.name,
                    text
                );
            }
        }
    }
    assert!(composables > 10, "only {} composables found", composables);
}

/// example-apps: "The examples' models" (`examples-with-model-objects`): the examples keep
/// their state in model objects with methods, constructed with field defaults, as Kotlin code
/// would write them: the counter's `CounterModel` and the todo app's `Todo` and `TodoList`. The
/// todo item is a class, todo.kt's `TodoItem`, whose `done` is a property's initializer
/// (`kotlin-collections` task 5.2); the others are structs until stage 4.
fn the_examples_models() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    // Each model: its file, its struct, the field whose default makes the model and that
    // default as written, and the methods declared on it in the same file.
    let models: [(&str, &str, &str, &str, &[&str]); 3] = [
        (
            "apps/counter/main.prism",
            "CounterModel",
            "count",
            "mutableStateOf(0)",
            &["inc", "reset"],
        ),
        (
            "apps/todo/model.prism",
            "Todo",
            "done",
            "mutableStateOf(initialDone)",
            &["toggle"],
        ),
        (
            "apps/todo/model.prism",
            "TodoList",
            "items",
            "mutableStateListOf()",
            &["add", "remove"],
        ),
    ];
    for (file, model, field, default, methods) in models {
        let path = examples.join(file);
        let source = fs::read_to_string(&path).unwrap();
        let parsed = prism_parser::parse_source(&source)
            .unwrap_or_else(|error| panic!("{} does not parse: {:?}", path.display(), error));
        // A struct's field default, or a class's property initializer.
        let written = parsed
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                prism_ast::Declaration::Struct(structure) if structure.name == model => Some(
                    structure
                        .fields
                        .iter()
                        .find(|candidate| candidate.name == field)
                        .and_then(|found| found.default.as_ref())
                        .map(|value| value.span),
                ),
                prism_ast::Declaration::Class(class) if class.name == model => Some(
                    class
                        .constructor
                        .as_ref()
                        .and_then(|constructor| {
                            constructor
                                .params
                                .iter()
                                .find(|param| param.property.is_some() && param.param.name == field)
                                .and_then(|param| param.param.default_value.as_ref())
                                .map(|value| value.span)
                        })
                        .or_else(|| {
                            class.members.iter().find_map(|member| match member {
                                prism_ast::ClassMember::Property(property)
                                    if property.name == field =>
                                {
                                    property
                                        .initializer
                                        .as_ref()
                                        .or_else(|| {
                                            property
                                                .delegate
                                                .as_ref()
                                                .map(|delegate| &delegate.expr)
                                        })
                                        .map(|value| value.span)
                                }
                                _ => None,
                            })
                        }),
                ),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{} declares no model {}", path.display(), model))
            .map(|span| source[span.start..span.end].to_string());
        assert_eq!(
            written.as_deref(),
            Some(default),
            "{}: the field {}.{} defaults to {}",
            path.display(),
            model,
            field,
            default
        );
        for method in methods {
            let declared = parsed.declarations.iter().any(|declaration| {
                matches!(declaration, prism_ast::Declaration::Function(function)
                    if function.name == *method
                        && function
                            .receiver
                            .as_ref()
                            .is_some_and(|receiver| receiver.ty.to_string() == model))
            });
            assert!(
                declared,
                "{} declares no method {}.{}",
                path.display(),
                model,
                method
            );
        }
    }
}

/// typed-tree: "A tree without tests has no smart cast". A fact is about a value that may be
/// `null`, so a case whose sources name neither `null` nor a nullable type learns none: its
/// tree holds no smart cast node. (That it is the tree built before smart casts existed is what
/// the snapshots of those cases check.)
fn a_tree_without_tests_has_no_smart_cast(cases: &[Case]) {
    let mut checked = 0;
    for case in cases {
        let entry = entry_of(case);
        if !entry.is_file() {
            continue;
        }
        let mut sources = Vec::new();
        prism_files(&case.dir, &mut sources);
        let untested = sources.iter().all(|source| {
            let text = fs::read_to_string(source).unwrap();
            !text.contains('?') && !text.contains("null")
        });
        if !untested {
            continue;
        }
        let Ok(dump) = prism_cli::dump_typed_tree(&entry) else {
            continue;
        };
        checked += 1;
        assert!(
            !dump.tree.dump().contains("smart cast"),
            "{}: a smart cast in a body that tests nothing",
            case.name
        );
    }
    assert!(checked > 200, "only {} trees checked", checked);
}

/// A check over the whole corpus, or over `examples/`, run as one test under its name.
type CorpusCheck = (&'static str, fn(&[Case]));

/// The checks over the whole corpus and over `examples/`, the longest first: they start before
/// the cases, so the cases fill the other cores while they run.
const CORPUS_CHECKS: &[CorpusCheck] = &[
    ("supported_fixtures_compile", supported_fixtures_compile),
    (
        "fixture_elaborated_mir_is_well_formed",
        fixture_elaborated_mir_is_well_formed,
    ),
    ("fixture_mir_is_well_formed", fixture_mir_is_well_formed),
    ("fixture_symbols_are_distinct", fixture_symbols_are_distinct),
    (
        "fixture_typed_trees_are_well_formed",
        fixture_typed_trees_are_well_formed,
    ),
    (
        "a_tree_without_tests_has_no_smart_cast",
        a_tree_without_tests_has_no_smart_cast,
    ),
    (
        "fixture_codes_match_the_diagnostics_catalog",
        fixture_codes_match_the_diagnostics_catalog,
    ),
    (
        "fixture_names_match_spec_scenarios",
        fixture_names_match_spec_scenarios,
    ),
    (
        "scalar_loop_fixtures_are_supported",
        scalar_loop_fixtures_are_supported,
    ),
    ("example_typed_trees_are_well_formed", |_| {
        example_typed_trees_are_well_formed()
    }),
    ("example_mir_is_well_formed", |_| {
        example_mir_is_well_formed()
    }),
    ("example_elaborated_mir_is_well_formed", |_| {
        example_elaborated_mir_is_well_formed()
    }),
    (
        "fixture_counted_mir_is_balanced",
        fixture_counted_mir_is_balanced,
    ),
    (
        "the_bisection_finds_the_first_failing_decision",
        the_bisection_finds_the_first_failing_decision,
    ),
    ("a_wrong_removal_is_named", a_wrong_removal_is_named),
    ("example_counted_mir_is_balanced", |_| {
        example_counted_mir_is_balanced()
    }),
    ("the_examples_composables_take_no_state", |_| {
        the_examples_composables_take_no_state()
    }),
    ("the_examples_models", |_| the_examples_models()),
];

/// Lists one test per corpus-wide check, per app session and per fixture case, and runs the
/// ones the command line selects, as libtest would (libtest-mimic): in parallel, a panic or an
/// `Err` failing the test it happens in.
fn main() -> ExitCode {
    let arguments = Arguments::from_args();
    let corpus = load_corpus();
    assert!(
        !corpus.cases.is_empty(),
        "no fixtures found under {}",
        fixtures_root().display()
    );
    let cases = Arc::new(corpus.cases);
    let mut trials = Vec::new();
    for (name, check) in CORPUS_CHECKS {
        let cases = Arc::clone(&cases);
        trials.push(Trial::test(*name, move || {
            check(&cases);
            Ok(())
        }));
    }
    let mut scripts = Vec::new();
    session_scripts(&examples_root(), &mut scripts);
    for script in &scripts {
        let script = script.clone();
        trials.push(Trial::test(
            format!("example_app_sessions/{}", session_name(&script)),
            move || run_session(&script).map_err(Failed::from),
        ));
    }
    trials.push(Trial::test("example_app_sessions_exist", move || {
        example_app_sessions_exist(&scripts);
        Ok(())
    }));
    for index in 0..cases.len() {
        let cases = Arc::clone(&cases);
        trials.push(Trial::test(cases[index].name.clone(), move || {
            run(&cases[index]).map_err(Failed::from)
        }));
    }
    for (name, problem) in corpus.malformed {
        trials.push(Trial::test(name, move || Err(Failed::from(problem))));
    }
    libtest_mimic::run(&arguments, trials).exit_code()
}
