//! The calls of generated code from Rust are listed (D7 of `error-unwinding`, the
//! `code-generation` scenario "The calls of generated code are listed").
//!
//! A raise unwinds to the nearest protected call and leaves every frame above it, so a Rust
//! frame that calls generated code by any other way than the protected call would be left
//! holding whatever it holds. This test reads the sources of the runtimes (`prism-runtime`,
//! `prism-object`, `prism-compose`, `prism-ui`, `prism-desktop`) and of the program's entry
//! (`prism-codegen/src/program.rs`), finds every conversion of an address into something
//! callable (a `transmute`, or a function-pointer type: a field, a local, an alias), and fails
//! on one that [`CONVERSIONS`] does not classify, or on an entry of the table that no source
//! has any more. A new Rust entry that calls Prism therefore fails the suite until it is
//! classified: as a protected call, as a glue entry (generated code that cannot raise, since
//! its calls of user code are protected and fatal, D10), or as code that is not generated.

use std::path::{Path, PathBuf};

/// How a conversion calls what it converts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Generated code that can raise, called through the protected call.
    Protected,
    /// A glue entry of generated code, called directly: it cannot raise (D10).
    Glue,
    /// A direct call of generated code on the path where errors are fatal (the switch off,
    /// until the flip of D16): a raise cannot happen there.
    FatalErrors,
    /// Not generated code: a function of the system or of Rust.
    NotGenerated,
}

/// Each conversion: the file (relative to `crates/`), the item that holds it (a function, a
/// struct, a type alias), how many of that kind the item holds, and their kind. A protected
/// call is counted where the runtime calls the trampoline or its wrappers (`protected_call*`),
/// which turn a code address into a call; every other kind where a `transmute` or a
/// function-pointer type turns an address into something callable.
const CONVERSIONS: &[(&str, &str, usize, Kind)] = &[
    // Every runtime call of generated code that can raise: the seven `FunctionValue::call*`
    // (handlers, restart functions, root content, effects, measure policies, layout steps),
    // `main`, and the wrappers over the trampoline itself.
    (
        "prism-runtime/src/function_value.rs",
        "call_with_word",
        1,
        Kind::Protected,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_composable",
        1,
        Kind::Protected,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call",
        1,
        Kind::Protected,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_with_bool",
        1,
        Kind::Protected,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_with_string",
        1,
        Kind::Protected,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_with_addresses",
        1,
        Kind::Protected,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_with_four_addresses",
        1,
        Kind::Protected,
    ),
    ("prism-codegen/src/program.rs", "start", 1, Kind::Protected),
    (
        "prism-runtime/src/unwind.rs",
        "protected_call",
        1,
        Kind::Protected,
    ),
    (
        "prism-runtime/src/unwind.rs",
        "protected_call1",
        1,
        Kind::Protected,
    ),
    (
        "prism-runtime/src/unwind.rs",
        "protected_call2",
        1,
        Kind::Protected,
    ),
    // The same calls on the path where errors are fatal (the switch off, until the flip).
    (
        "prism-runtime/src/function_value.rs",
        "call_with_word",
        1,
        Kind::FatalErrors,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_composable",
        1,
        Kind::FatalErrors,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call",
        1,
        Kind::FatalErrors,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_with_bool",
        1,
        Kind::FatalErrors,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_with_string",
        1,
        Kind::FatalErrors,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_with_addresses",
        2,
        Kind::FatalErrors,
    ),
    (
        "prism-runtime/src/function_value.rs",
        "call_with_four_addresses",
        2,
        Kind::FatalErrors,
    ),
    (
        "prism-codegen/src/program.rs",
        "start",
        1,
        Kind::FatalErrors,
    ),
    // The descriptors' glue entries (`prism-object`): drop, trace, equality, hash, text.
    ("prism-object/src/lib.rs", "DropEntry", 1, Kind::Glue),
    ("prism-object/src/lib.rs", "TraceEntry", 1, Kind::Glue),
    ("prism-object/src/lib.rs", "EqualsEntry", 1, Kind::Glue),
    ("prism-object/src/lib.rs", "HashEntry", 1, Kind::Glue),
    ("prism-object/src/lib.rs", "TextEntry", 1, Kind::Glue),
    // A function value's environment glue: drop, equality, duplicate.
    (
        "prism-runtime/src/function_value.rs",
        "Descriptor",
        3,
        Kind::Glue,
    ),
    // The drop entry of a top-level value, run when the run ends.
    (
        "prism-runtime/src/allocation.rs",
        "DropFunction",
        1,
        Kind::Glue,
    ),
    // The walk releases records through their glue (D8).
    (
        "prism-runtime/src/unwind.rs",
        "prism_rt_unwind",
        2,
        Kind::Glue,
    ),
    // A slot's drop entry: the glue of a remembered value.
    ("prism-compose/src/slot.rs", "drop_entry", 1, Kind::Glue),
    // What a trace entry calls back: a function of the runtime.
    (
        "prism-object/src/lib.rs",
        "VisitFunction",
        1,
        Kind::NotGenerated,
    ),
    // The runtime's entries for foreign code.
    (
        "prism-object/src/lib.rs",
        "RuntimeTable",
        5,
        Kind::NotGenerated,
    ),
    // The text measurer of a layout pass: a trait object, not a function.
    (
        "prism-ui/src/layout.rs",
        "run_marking",
        1,
        Kind::NotGenerated,
    ),
    // The system's per-thread counters, found by `dlsym`.
    (
        "prism-ui/src/thread_clock.rs",
        "SelfCounts",
        1,
        Kind::NotGenerated,
    ),
    (
        "prism-ui/src/thread_clock.rs",
        "find",
        1,
        Kind::NotGenerated,
    ),
];

/// The sources the test reads.
const SOURCES: &[&str] = &[
    "prism-runtime/src",
    "prism-object/src",
    "prism-compose/src",
    "prism-ui/src",
    "prism-desktop/src",
    "prism-codegen/src/program.rs",
];

/// A conversion found in a source: its item, its line, and whether it is a protected call.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    item: String,
    line: usize,
    protected: bool,
}

/// The conversions of `source`, outside comments and test modules: each `transmute` and each
/// function-pointer type (`extern "C" fn(`), with the item that holds it.
fn conversions(source: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let mut item = String::new();
    let mut lines = source.lines().enumerate().peekable();
    while let Some((index, line)) = lines.next() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        // A test module ends what the runtime compiles.
        if trimmed.starts_with("#[cfg(test)]")
            && lines
                .peek()
                .is_some_and(|(_, next)| next.trim_start().starts_with("mod "))
        {
            break;
        }
        let code = match trimmed.find("//") {
            Some(at) => &trimmed[..at],
            None => trimmed,
        };
        if let Some(name) = item_name(code) {
            item = name;
        }
        let pointer = code.contains("extern \"C\" fn(") || code.contains("extern \"C\" fn (");
        if code.contains("transmute") || pointer {
            found.push(Found {
                item: item.clone(),
                line: index + 1,
                protected: false,
            });
        }
        let protected = ["protected_call(", "protected_call1(", "protected_call2("]
            .iter()
            .any(|call| code.contains(call));
        if protected && !code.contains("fn ") {
            found.push(Found {
                item: item.clone(),
                line: index + 1,
                protected: true,
            });
        }
    }
    found
}

/// The name of the item a line of code starts: a function, a struct or a type alias.
fn item_name(code: &str) -> Option<String> {
    // A function-pointer type, `extern "C" fn(`, starts no item: only what comes before it can.
    let code = code.split(" fn(").next().unwrap_or(code);
    let mut words = code
        .split(|c: char| c.is_whitespace() || c == '(' || c == '<' || c == '{' || c == ':')
        .filter(|word| !word.is_empty());
    let mut previous = "";
    for word in words.by_ref() {
        if matches!(previous, "fn" | "struct" | "type") {
            let name: String = word
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            return (!name.is_empty()).then_some(name);
        }
        // Only a line that starts an item names one: a keyword after code does not.
        if !matches!(
            word,
            "pub" | "pub(crate)" | "unsafe" | "extern" | "\"C\"" | "fn" | "struct" | "type"
        ) && !word.starts_with("pub(")
        {
            return None;
        }
        previous = word;
    }
    None
}

/// The files of `SOURCES`, without test files: each with its path relative to `crates/`.
fn source_files(crates: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    for source in SOURCES {
        let path = crates.join(source);
        if path.is_file() {
            files.push((source.to_string(), path));
        } else {
            collect(crates, &path, &mut files);
        }
    }
    files.sort();
    files
}

fn collect(crates: &Path, directory: &Path, files: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(crates, &path, files);
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let test = name == "tests.rs" || name.ends_with("_tests.rs") || name == "test_support.rs";
        if name.ends_with(".rs") && !test {
            let relative = path
                .strip_prefix(crates)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            files.push((relative, path));
        }
    }
}

/// What does not match between the sources' conversions and the table: one line each.
fn mismatches(sources: &[(String, String)]) -> Vec<String> {
    let mut problems = Vec::new();
    // Per file, item and whether they are protected calls: how many, and where.
    let mut seen: Vec<(String, String, bool, usize, Vec<usize>)> = Vec::new();
    for (file, source) in sources {
        for found in conversions(source) {
            match seen.iter_mut().find(|(f, item, protected, _, _)| {
                f == file && *item == found.item && *protected == found.protected
            }) {
                Some(entry) => {
                    entry.3 += 1;
                    entry.4.push(found.line);
                }
                None => seen.push((
                    file.clone(),
                    found.item,
                    found.protected,
                    1,
                    vec![found.line],
                )),
            }
        }
    }
    for (file, item, protected, count, lines) in &seen {
        let what = if *protected {
            "protected call(s)"
        } else {
            "conversion(s) of an address into a callable"
        };
        let expected: usize = CONVERSIONS
            .iter()
            .filter(|(f, i, _, kind)| {
                f == file && i == item && (*kind == Kind::Protected) == *protected
            })
            .map(|(_, _, count, _)| *count)
            .sum();
        if expected == 0 {
            problems.push(format!(
                "{} ({}, lines {:?}): {} {} that the table does not classify: a protected \
                 call, a glue entry or not generated code",
                file, item, lines, count, what
            ));
        } else if expected != *count {
            problems.push(format!(
                "{} ({}, lines {:?}): {} {}, the table says {}",
                file, item, lines, count, what, expected
            ));
        }
    }
    for (file, item, _, kind) in CONVERSIONS {
        let protected = *kind == Kind::Protected;
        let present = seen
            .iter()
            .any(|(f, i, p, _, _)| f == file && i == item && *p == protected);
        let read = sources.iter().any(|(f, _)| f == file);
        if read && !present {
            problems.push(format!(
                "{} ({}, {:?}): listed, but no source has it",
                file, item, kind
            ));
        }
    }
    problems
}

fn crates_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn read_sources() -> Vec<(String, String)> {
    source_files(&crates_directory())
        .into_iter()
        .map(|(relative, path)| (relative, std::fs::read_to_string(path).unwrap()))
        .collect()
}

/// code-generation: "The calls of generated code are listed".
#[test]
fn the_calls_of_generated_code_are_listed() {
    let sources = read_sources();
    assert!(
        sources
            .iter()
            .any(|(file, _)| file == "prism-codegen/src/program.rs"),
        "the sources are read"
    );
    let problems = mismatches(&sources);
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// The test fails on a conversion added to a copy of a source.
#[test]
fn a_conversion_added_to_a_source_is_found() {
    let mut sources = read_sources();
    let (_, source) = sources
        .iter_mut()
        .find(|(file, _)| file == "prism-compose/src/composition.rs")
        .expect("the composition's source is read");
    source.push_str(
        "\npub fn call_directly(code: usize) {\n    \
         let code: extern \"C\" fn() = unsafe { std::mem::transmute(code) };\n    \
         code();\n}\n",
    );
    let problems = mismatches(&sources);
    assert_eq!(problems.len(), 1, "{:?}", problems);
    assert!(
        problems[0].contains("prism-compose/src/composition.rs (call_directly"),
        "{}",
        problems[0]
    );
    // A comment and a test module are not code the runtime runs.
    let mut sources = read_sources();
    let (_, source) = sources
        .iter_mut()
        .find(|(file, _)| file == "prism-compose/src/composition.rs")
        .unwrap();
    source.push_str(
        "\n// std::mem::transmute(code)\n#[cfg(test)]\nmod more {\n    \
         fn f(code: usize) { let _: extern \"C\" fn() = unsafe { std::mem::transmute(code) }; }\n}\n",
    );
    assert!(mismatches(&sources).is_empty());
}
