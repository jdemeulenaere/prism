//! "Kotlin Layouts Are Fixed Points" and "Kotlin Layouts Are Kept Checked"
//! (`openspec/specs/formatting`): source laid out as Android Studio lays out Kotlin under the
//! official conventions formats to itself. This is the acceptance test of
//! `docs/design/surface.md` §6, "formatting the Kotlin originals, read as Prism, changes
//! nothing", in the two parts the parser allows today (D12 of `kotlin-format`):
//!
//! 1. `tests/kotlin-layouts/<sample>.prism` writes the constructs of
//!    `docs/design/studies/user-code-samples/<sample>.kt` in the syntax the parser accepts, with
//!    the original's layout. Each must format to itself.
//! 2. Every `.kt` and `.prism` file of that samples folder that parses, and every file of
//!    `examples/` and `library/`, must format to itself. A sample that does not parse yet is
//!    listed in [`SKIPPED_SAMPLES`] with the construct that stops the parser.
//!
//! When a change makes a sample parse, the second test fails until the sample is removed from
//! the list, and then requires it to be a fixed point: the list only shrinks. Delete a file of
//! `tests/kotlin-layouts/` once its Kotlin original is checked directly.

use prism_formatter::{format_source, FormatError};
use std::fs;
use std::path::{Path, PathBuf};

/// The samples the parser does not accept yet, each with the first construct that stops it and
/// the packet of `docs/design/surface.md` §8 that brings it. Remove a sample when it parses.
const SKIPPED_SAMPLES: &[(&str, &str)] = &[
    (
        "calc.kt",
        "Kotlin's imports, which name declarations where a Prism import names a file (D-013)",
    ),
    (
        "calc.prism",
        "`sealed interface` (interfaces-and-inheritance)",
    ),
    (
        "chat.kt",
        "Kotlin's imports, which name declarations where a Prism import names a file (D-013)",
    ),
    ("chat.prism", "`data class` (data-enum-sealed)"),
    (
        "counter.kt",
        "Kotlin's imports, which name declarations where a Prism import names a file (D-013)",
    ),
    (
        "counter.prism",
        "`by` on a local property (operators-and-delegation)",
    ),
    (
        "feed.kt",
        "Kotlin's imports, which name declarations where a Prism import names a file (D-013)",
    ),
    ("feed.prism", "`data class` (data-enum-sealed)"),
    (
        "settings.kt",
        "Kotlin's imports, which name declarations where a Prism import names a file (D-013)",
    ),
    ("settings.prism", "`data class` (data-enum-sealed)"),
    (
        "todo.kt",
        "Kotlin's imports, which name declarations where a Prism import names a file (D-013)",
    ),
    ("todo.prism", "`class` (classes)"),
];

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The files directly in `directory` with one of `extensions`, sorted.
fn files_in(directory: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(directory)
        .unwrap_or_else(|err| panic!("{}: {}", directory.display(), err))
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extensions.contains(&extension))
        })
        .collect();
    files.sort();
    files
}

/// Every `.prism` file under `directory`, sorted.
fn prism_files_under(directory: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(directory)
        .unwrap_or_else(|err| panic!("{}: {}", directory.display(), err))
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            prism_files_under(&path, out);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "prism")
        {
            out.push(path);
        }
    }
}

/// Why `formatted` is not `source`: the first line that differs.
fn first_difference(source: &str, formatted: &str) -> String {
    let mut written = source.lines();
    let mut printed = formatted.lines();
    let mut number = 1;
    loop {
        match (written.next(), printed.next()) {
            (Some(a), Some(b)) if a == b => number += 1,
            (a, b) => {
                return format!(
                    "line {}:\n  written:   {}\n  formatted: {}",
                    number,
                    a.unwrap_or("<end of file>"),
                    b.unwrap_or("<end of file>")
                )
            }
        }
    }
}

/// `Ok` when `path` formats to itself, otherwise why not.
fn check_fixed_point(path: &Path) -> Result<(), String> {
    let source = fs::read_to_string(path).unwrap();
    match format_source(&source) {
        Ok(formatted) if formatted == source => Ok(()),
        Ok(formatted) => Err(format!(
            "{}: formatting changes it, at {}",
            path.display(),
            first_difference(&source, &formatted)
        )),
        Err(err) => Err(format!("{}: {}", path.display(), err)),
    }
}

/// formatting: "The layouts of the Kotlin samples are fixed points".
#[test]
fn the_layouts_of_the_kotlin_samples_are_fixed_points() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/kotlin-layouts");
    let files = files_in(&directory, &["prism"]);
    assert!(!files.is_empty(), "no Kotlin layout files");
    let failures: Vec<String> = files
        .iter()
        .filter_map(|path| check_fixed_point(path).err())
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// formatting: "Samples, examples and the library are fixed points".
#[test]
fn samples_examples_and_the_library_are_fixed_points() {
    let root = repository_root();
    let samples_directory = root.join("docs/design/studies/user-code-samples");
    let samples = files_in(&samples_directory, &["kt", "prism"]);
    assert!(!samples.is_empty(), "no samples");
    let mut failures = Vec::new();
    let mut skipped = Vec::new();
    let mut checked = 0;
    for path in &samples {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let reason = SKIPPED_SAMPLES
            .iter()
            .find(|(sample, _)| *sample == name)
            .map(|(_, reason)| *reason);
        let source = fs::read_to_string(path).unwrap();
        match (format_source(&source), reason) {
            (Err(FormatError::Syntax(err)), Some(reason)) => {
                skipped.push(format!("{}: {} [{}]", name, reason, err));
            }
            (Err(FormatError::Syntax(err)), None) => failures.push(format!(
                "{} does not parse and is not in SKIPPED_SAMPLES: {}",
                name, err
            )),
            (Err(err), _) => failures.push(format!("{}: {}", name, err)),
            (Ok(_), Some(_)) => failures.push(format!(
                "{} parses now: remove it from SKIPPED_SAMPLES, so that it is checked",
                name
            )),
            (Ok(formatted), None) => {
                checked += 1;
                if formatted != source {
                    failures.push(format!(
                        "{}: formatting changes it, at {}",
                        name,
                        first_difference(&source, &formatted)
                    ));
                }
            }
        }
    }
    for (sample, _) in SKIPPED_SAMPLES {
        if !samples_directory.join(sample).is_file() {
            failures.push(format!(
                "{} is in SKIPPED_SAMPLES but is not a sample",
                sample
            ));
        }
    }
    // The samples skipped and why: shown with `--nocapture`, and when the test fails.
    println!(
        "samples: {} checked, {} skipped\n{}",
        checked,
        skipped.len(),
        skipped.join("\n")
    );

    let mut files = Vec::new();
    for directory in ["examples", "library"] {
        prism_files_under(&root.join(directory), &mut files);
    }
    assert!(files.len() > 20, "the examples or the library are missing");
    failures.extend(
        files
            .iter()
            .filter_map(|path| check_fixed_point(path).err()),
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
