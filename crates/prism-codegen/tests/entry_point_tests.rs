//! The runtimes' entry points against their tables (D10 of `numeric-tower`).
//!
//! Generated code calls an entry point with the machine signature its table entry records, and
//! the backend checks every `external fun` of the library against that entry (`E6005`). What
//! nothing else checks is the entry against the Rust function behind its address: a table that
//! says `I64` for a parameter the function declares `i32` would pass the wrong width, which is
//! memory-unsafe for a count or an index. This test reads the `extern "C"` functions of the
//! three runtime crates from their sources and compares each parameter's and result's width
//! with the table's.

use prism_runtime::{RuntimeFunction, RuntimeType, RUNTIME_FUNCTIONS};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A Rust parameter or result type, as its width class: the classes a C call cannot confuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Width {
    Bits8,
    Bits16,
    Bits32,
    /// A 64-bit integer or a pointer, which the C convention passes alike.
    Bits64,
    Float32,
    Float64,
}

fn width_of_runtime_type(ty: RuntimeType) -> Width {
    match ty {
        RuntimeType::I8 => Width::Bits8,
        RuntimeType::I16 => Width::Bits16,
        RuntimeType::I32 => Width::Bits32,
        RuntimeType::I64 | RuntimeType::Pointer => Width::Bits64,
        RuntimeType::F32 => Width::Float32,
        RuntimeType::F64 => Width::Float64,
    }
}

/// The width class of the Rust type written `ty`, or `None` for one this test does not know,
/// which fails it.
fn width_of_rust_type(ty: &str) -> Option<Width> {
    let ty = ty.trim();
    // References, raw pointers and function pointers (the runtime's `DropFunction`).
    if ty.starts_with('*')
        || ty.starts_with('&')
        || ty.starts_with("Option<&")
        || ty.contains("fn(")
        || ty == "DropFunction"
        // The visitor a trace entry is given (`prism_object::VisitFunction`).
        || ty == "VisitFunction"
        // The register forms of the protected call return the error and the result in two
        // registers, of which the table records the first (`unwind::PAIR_RESULT_ENTRIES`).
        || ty == "ProtectedResult"
    {
        return Some(Width::Bits64);
    }
    Some(match ty {
        "u8" | "i8" | "bool" => Width::Bits8,
        "u16" | "i16" => Width::Bits16,
        "u32" | "i32" | "char" => Width::Bits32,
        "u64" | "i64" | "usize" | "isize" => Width::Bits64,
        "f32" => Width::Float32,
        "f64" => Width::Float64,
        _ => return None,
    })
}

/// A parsed `extern "C" fn`: its parameter types and result type as written.
struct Declared {
    parameters: Vec<String>,
    result: Option<String>,
    file: PathBuf,
}

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

/// Splits `text` at the commas that are not inside brackets.
fn split_top_level(text: &str) -> Vec<String> {
    let (mut depth, mut current, mut parts) = (0i32, String::new(), Vec::new());
    for character in text.chars() {
        match character {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(character);
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    parts
}

/// Every `extern "C" fn` of the crates' sources, by name.
fn declared_functions() -> HashMap<String, Declared> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for name in ["prism-runtime", "prism-compose", "prism-ui"] {
        rust_files(&crates.join(name).join("src"), &mut files);
    }
    let mut declared = HashMap::new();
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        // The trampoline's entries are declared in an `extern "C"` block, defined in assembly.
        let source = source.replace("\n    pub fn prism_rt_", "\nextern \"C\" fn prism_rt_");
        let mut rest = source.as_str();
        while let Some(start) = rest.find("extern \"C\" fn ") {
            rest = &rest[start + "extern \"C\" fn ".len()..];
            let open = rest.find('(').unwrap();
            let name = rest[..open].trim().to_string();
            // The parameters run to the parenthesis that closes the list.
            let (mut depth, mut close) = (0i32, open);
            for (offset, character) in rest[open..].char_indices() {
                match character {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = open + offset;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let parameters = split_top_level(&rest[open + 1..close])
                .into_iter()
                .map(|parameter| {
                    parameter
                        .split_once(':')
                        .map_or(parameter.clone(), |(_, ty)| ty.trim().to_string())
                })
                .collect();
            let after = &rest[close + 1..];
            let body = after.find(['{', ';']).unwrap_or(after.len());
            let signature = after[..body].trim();
            let result = signature
                .strip_prefix("->")
                .map(|result| result.trim().to_string());
            declared.insert(
                name,
                Declared {
                    parameters,
                    result,
                    file: file.clone(),
                },
            );
        }
    }
    declared
}

fn check(
    table: &[RuntimeFunction],
    declared: &HashMap<String, Declared>,
    problems: &mut Vec<String>,
) {
    for entry in table {
        let Some(function) = declared.get(entry.name) else {
            problems.push(format!(
                "{}: no extern \"C\" function in the sources",
                entry.name
            ));
            continue;
        };
        let parameters: Vec<Option<Width>> = function
            .parameters
            .iter()
            .map(|ty| width_of_rust_type(ty))
            .collect();
        let expected: Vec<Option<Width>> = entry
            .parameters
            .iter()
            .map(|ty| Some(width_of_runtime_type(*ty)))
            .collect();
        if parameters != expected {
            problems.push(format!(
                "{} ({}): the table says {:?}, the function takes {:?}",
                entry.name,
                function.file.display(),
                entry.parameters,
                function.parameters
            ));
        }
        let result = match function.result.as_deref() {
            None | Some("!") => None,
            Some(ty) => Some(width_of_rust_type(ty)),
        };
        let never = function.result.as_deref() == Some("!");
        if result != entry.result.map(|ty| Some(width_of_runtime_type(ty)))
            || (never && !entry.never_returns)
        {
            problems.push(format!(
                "{} ({}): the table says {:?}, the function returns {:?}",
                entry.name,
                function.file.display(),
                entry.result,
                function.result
            ));
        }
    }
}

/// code-generation: "Externals Pass Numbers at Their Width": every entry of the three tables
/// records the widths of the Rust function at its address.
#[test]
fn every_entry_point_has_the_widths_of_its_rust_function() {
    let declared = declared_functions();
    let mut problems = Vec::new();
    check(RUNTIME_FUNCTIONS, &declared, &mut problems);
    check(prism_compose::COMPOSE_FUNCTIONS, &declared, &mut problems);
    check(prism_ui::UI_FUNCTIONS, &declared, &mut problems);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
