//! The library of a program's crates (D4 and D15 of `rust-packages`): one generated crate per
//! set of crates, built by cargo into a target directory every program shares, only when the
//! fingerprint its state file keeps no longer matches; the library copied under its content,
//! with the records read from it once.

use crate::{BindingModule, RecordError};
use prism_object::foreign::RECORD_VERSION;
use prism_object::RUNTIME_TABLE_VERSION;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The version of the state file's format.
const STATE_VERSION: u32 = 2;

/// The extension of a dynamic library on the host.
const LIBRARY_EXTENSION: &str = std::env::consts::DLL_EXTENSION;

/// Where the libraries of Rust modules are built: `<directory>/target`, shared, and one
/// `umbrella-<hash>` per set of crates.
#[derive(Debug, Clone)]
pub struct RustBuild {
    pub directory: PathBuf,
}

/// The library of a set of crates, built or found up to date.
#[derive(Debug, Clone)]
pub struct BuiltLibrary {
    /// The library, under a name of its content, which nothing overwrites.
    pub library: PathBuf,
    /// Each crate's module, in the order the crates were given.
    pub modules: Vec<BindingModule>,
    /// Whether cargo was started.
    pub built: bool,
    /// Whether any input changed at or after the build started, so no state file was written
    /// and a watch session should queue a follow-up rebuild immediately.
    pub dirty_during_build: bool,
    /// The files the library was built from (its last dep-info, the manifests and the toolchain),
    /// which the fingerprint checks.
    pub inputs: Vec<PathBuf>,
}

impl BuiltLibrary {
    /// The crate files a `--watch` session watches (D7 of `rust-packages`): the dep-info sources
    /// and crate manifests, excluding the generated umbrella directory, the toolchain files and
    /// any directory entries.
    pub fn watch_inputs(&self) -> Vec<PathBuf> {
        let umbrella = self.library.parent();
        let target = umbrella
            .and_then(Path::parent)
            .map(|directory| directory.join("target"));
        let toolchain = toolchain_inputs();
        let mut files: Vec<PathBuf> = self
            .inputs
            .iter()
            .filter(|path| umbrella.is_none_or(|directory| !path.starts_with(directory)))
            .filter(|path| {
                target
                    .as_ref()
                    .is_none_or(|directory| !path.starts_with(directory))
            })
            .filter(|path| !toolchain.iter().any(|entry| entry == *path))
            .filter(|path| !path.is_dir())
            .cloned()
            .collect();
        files.sort();
        files.dedup();
        files
    }
}

/// Why the library could not be had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// The crate at this index of the set cannot be used: its manifest, or its records.
    Crate { index: usize, message: String },
    /// Cargo failed; its output is in the message, as it wrote it.
    Cargo { message: String },
}

/// One file of the fingerprint: its path, size and modification time in nanoseconds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    size: u64,
    modified: u128,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(Stamp {
        path: path.to_path_buf(),
        size: metadata.len(),
        modified,
    })
}

/// Canonical lookup key for comparing pre- and post-build stamps across symlink aliases
/// (for example `/tmp` vs `/private/tmp` on macOS).
fn stamp_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Compares two optional file stamps by `(size, modified)`, ignoring path spelling.
fn same_stamp(before: Option<&Stamp>, after: Option<&Stamp>) -> bool {
    match (before, after) {
        (Some(before), Some(after)) => {
            before.size == after.size && before.modified == after.modified
        }
        (None, None) => true,
        _ => false,
    }
}

/// Collects every manifest, build script and `.rs` file under `src/` of `directory` so the first
/// build's pre-build snapshot covers untouched crate sources (including files with future mtimes).
fn crate_pre_build_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "rust-toolchain",
        "build.rs",
    ] {
        let path = directory.join(file);
        if file == "Cargo.toml" || path.is_file() {
            files.push(path);
        }
    }
    let source = directory.join("src");
    if source.is_dir() {
        let mut pending = vec![source];
        while let Some(dir) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                    files.push(path);
                }
            }
        }
    }
    files
}

/// Whether `post_stamps` (each non-generated input with its post-build stamp) can safely be
/// cached into `state`, and whether any input actually changed during the `[build_start,
/// build_end]` build window.
///
/// An untouched file whose modification time lies in the future (`modified > build_end` with an
/// unchanged pre-build stamp) is **not cacheable** (so `state` is never poisoned), yet is **not
/// dirty during build** (so `--watch` does not spin in an infinite rebuild/restart loop).
fn classify_build_inputs(
    post_stamps: &[(PathBuf, Option<Stamp>)],
    pre_stamps: &std::collections::HashMap<PathBuf, Option<Stamp>>,
    build_start: Option<u128>,
    build_end: Option<u128>,
    is_generated: impl Fn(&Path) -> bool,
) -> (bool, bool) {
    let cacheable = build_start.is_some_and(|started| {
        post_stamps.iter().all(|(path, post)| {
            if is_generated(path) {
                return true;
            }
            let Some(recorded) = post.as_ref() else {
                return false;
            };
            recorded.modified < started
                && pre_stamps
                    .get(&stamp_key(path))
                    .is_none_or(|before| same_stamp(before.as_ref(), Some(recorded)))
        })
    });
    let dirty_during_build = post_stamps.iter().any(|(path, post)| {
        if is_generated(path) {
            return false;
        }
        if let Some(before) = pre_stamps.get(&stamp_key(path)) {
            if !same_stamp(before.as_ref(), post.as_ref()) {
                return true;
            }
        }
        match (post.as_ref(), build_start, build_end) {
            (Some(recorded), Some(started), Some(ended)) => {
                recorded.modified >= started && recorded.modified <= ended
            }
            _ => false,
        }
    });
    (cacheable, dirty_during_build)
}

/// What the state file records.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    library: String,
    stamps: Vec<Stamp>,
    records: Vec<Vec<u8>>,
}

impl State {
    fn encode(&self) -> String {
        let mut text = format!(
            "prism-rust-state {}\nrecord-version {}\ntable-version {}\nlibrary {}\n",
            STATE_VERSION, RECORD_VERSION, RUNTIME_TABLE_VERSION, self.library
        );
        for stamp in &self.stamps {
            let _ = writeln!(
                text,
                "file {} {} {}",
                stamp.size,
                stamp.modified,
                stamp.path.display()
            );
        }
        for record in &self.records {
            let hex: String = record.iter().map(|byte| format!("{:02x}", byte)).collect();
            let _ = writeln!(text, "records {}", hex);
        }
        text
    }

    fn decode(text: &str) -> Option<State> {
        let mut lines = text.lines();
        let expected = [
            format!("prism-rust-state {}", STATE_VERSION),
            format!("record-version {}", RECORD_VERSION),
            format!("table-version {}", RUNTIME_TABLE_VERSION),
        ];
        for line in &expected {
            if lines.next()? != line {
                return None;
            }
        }
        let library = lines.next()?.strip_prefix("library ")?.to_string();
        let mut stamps = Vec::new();
        let mut records = Vec::new();
        for line in lines {
            if let Some(rest) = line.strip_prefix("file ") {
                let mut parts = rest.splitn(3, ' ');
                let size = parts.next()?.parse().ok()?;
                let modified = parts.next()?.parse().ok()?;
                let path = PathBuf::from(parts.next()?);
                stamps.push(Stamp {
                    path,
                    size,
                    modified,
                });
            } else {
                let hex = line.strip_prefix("records ")?;
                let bytes = (0..hex.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
                    .collect::<Option<Vec<u8>>>()?;
                records.push(bytes);
            }
        }
        Some(State {
            library,
            stamps,
            records,
        })
    }
}

/// A crate's names in its manifest: its package's, and its library target's when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateNames {
    pub package: String,
    /// The crate's name in Rust (`CARGO_CRATE_NAME`): the library target's name, else the
    /// package's with `-` as `_`.
    pub crate_name: String,
}

/// Strips a TOML `#` comment outside `"..."` and `'...'` string literals.
fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_double = false;
            }
        } else if in_single {
            if character == '\'' {
                in_single = false;
            }
        } else {
            match character {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return &line[..index],
                _ => {}
            }
        }
    }
    line
}

/// Parses a single-line TOML basic (`"..."`) or literal (`'...'`) string value.
fn parse_toml_string(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return (!inner.contains('\'')).then(|| inner.to_string());
    }
    let inner = value.strip_prefix('"').and_then(|s| s.strip_suffix('"'))?;
    let mut decoded = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(character) = chars.next() {
        if character == '\\' {
            match chars.next()? {
                '\\' => decoded.push('\\'),
                '"' => decoded.push('"'),
                'n' => decoded.push('\n'),
                'r' => decoded.push('\r'),
                't' => decoded.push('\t'),
                other => {
                    decoded.push('\\');
                    decoded.push(other);
                }
            }
        } else if character == '"' {
            return None;
        } else {
            decoded.push(character);
        }
    }
    Some(decoded)
}

/// The names `manifest` declares in its `[package]` and `[lib]` tables: enough TOML to read a
/// `name = "..."` or `name = '...'` line of each, with inline `#` comments ignored.
pub fn crate_names(manifest: &str) -> Option<CrateNames> {
    let mut table = String::new();
    let mut package = None;
    let mut library = None;
    for line in manifest.lines() {
        let line = strip_toml_comment(line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if line.starts_with("[[") {
                table.clear();
            } else {
                table = line[1..line.len() - 1].trim().to_string();
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "name" {
            continue;
        }
        let Some(value) = parse_toml_string(value) else {
            continue;
        };
        match table.as_str() {
            "package" => package = Some(value),
            "lib" => library = Some(value),
            _ => {}
        }
    }
    let package = package?;
    let crate_name = library.unwrap_or_else(|| package.clone()).replace('-', "_");
    Some(CrateNames {
        package,
        crate_name,
    })
}

/// The files of a dep-info file of cargo's: `target: a b\ c ...`, a backslash escaping a space.
fn dep_info_files(text: &str) -> Vec<PathBuf> {
    let Some((_, files)) = text.split_once(": ") else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    let mut current = String::new();
    let mut characters = files.lines().next().unwrap_or_default().chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => {
                if let Some(next) = characters.next() {
                    current.push(next);
                }
            }
            ' ' => {
                if !current.is_empty() {
                    paths.push(PathBuf::from(std::mem::take(&mut current)));
                }
            }
            _ => current.push(character),
        }
    }
    if !current.is_empty() {
        paths.push(PathBuf::from(current));
    }
    paths
}

/// A short hex hash of `bytes`.
fn short_hash(bytes: &[u8]) -> String {
    prism_abi::ContentHash::of(bytes).to_hex()[..16].to_string()
}

impl RustBuild {
    /// The library of the crates in `crates` (absolute directories, each with a `Cargo.toml`):
    /// the one the state records when every file of its fingerprint is unchanged, which starts
    /// no process; otherwise built by cargo, whose output goes to `output` as cargo wrote it.
    pub fn library(
        &self,
        crates: &[PathBuf],
        output: &mut dyn FnMut(&str),
    ) -> Result<BuiltLibrary, BuildError> {
        let mut names = Vec::with_capacity(crates.len());
        for (index, directory) in crates.iter().enumerate() {
            let manifest =
                std::fs::read_to_string(directory.join("Cargo.toml")).map_err(|error| {
                    BuildError::Crate {
                        index,
                        message: format!("cannot read its Cargo.toml: {}", error),
                    }
                })?;
            names.push(crate_names(&manifest).ok_or_else(|| BuildError::Crate {
                index,
                message: "its Cargo.toml declares no [package] name".to_string(),
            })?);
        }
        // Two workspace crates imported by one program must declare distinct Cargo package and
        // library crate names so exports cannot collide or be misattributed in the umbrella
        // library (D23 of `rust-packages`).
        for second in 1..names.len() {
            for first in 0..second {
                if names[first].package == names[second].package {
                    return Err(BuildError::Crate {
                        index: second,
                        message: format!(
                            "the Rust crates {} and {} both declare Cargo package name '{}': \
                             crates imported by one program must have distinct Cargo names",
                            crates[first].display(),
                            crates[second].display(),
                            names[second].package
                        ),
                    });
                }
                if names[first].crate_name == names[second].crate_name {
                    return Err(BuildError::Crate {
                        index: second,
                        message: format!(
                            "the Rust crates {} and {} both compile to Rust crate name '{}': \
                             crates imported by one program must have distinct Cargo crate names",
                            crates[first].display(),
                            crates[second].display(),
                            names[second].crate_name
                        ),
                    });
                }
            }
        }
        let set: Vec<String> = crates.iter().map(|c| c.display().to_string()).collect();
        // The panic strategy is part of the generated crate's identity: a test asks for
        // `abort` to see the library refused (`PANIC_VARIABLE`).
        let hash = short_hash(format!("{}\n{}", set.join("\n"), panic_strategy()).as_bytes());
        let umbrella = self.directory.join(format!("umbrella-{}", hash));
        let state_path = umbrella.join("state");
        if let Some(state) = std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|text| State::decode(&text))
        {
            let fresh = state.records.len() == crates.len()
                && umbrella.join(&state.library).is_file()
                && state
                    .stamps
                    .iter()
                    .all(|recorded| stamp(&recorded.path).as_ref() == Some(recorded));
            if fresh {
                let modules = state
                    .records
                    .iter()
                    .enumerate()
                    .map(|(index, records)| {
                        crate::parse_records(records)
                            .and_then(BindingModule::new)
                            .map_err(|RecordError(message)| BuildError::Crate { index, message })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(BuiltLibrary {
                    library: umbrella.join(&state.library),
                    modules,
                    built: false,
                    dirty_during_build: false,
                    inputs: state.stamps.into_iter().map(|stamp| stamp.path).collect(),
                });
            }
        }
        self.build(crates, &names, &hash, &umbrella, output)
    }

    fn build(
        &self,
        crates: &[PathBuf],
        names: &[CrateNames],
        hash: &str,
        umbrella: &Path,
        output: &mut dyn FnMut(&str),
    ) -> Result<BuiltLibrary, BuildError> {
        let io = |error: std::io::Error| BuildError::Cargo {
            message: format!("cannot write the generated crate: {}", error),
        };
        let package = format!("prism_umbrella_{}", hash);
        let mut manifest = format!(
            "# Generated by prism for the Rust modules of a program: do not edit.\n\
             [package]\nname = \"{}\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n\
             [lib]\ncrate-type = [\"cdylib\"]\npath = \"src/lib.rs\"\n\n[dependencies]\n",
            package
        );
        let mut library_source =
            String::from("// Generated by prism: links every Rust module of a program.\n");
        for (index, (directory, names)) in crates.iter().zip(names).enumerate() {
            let path = directory
                .display()
                .to_string()
                .replace('\\', "\\\\")
                .replace('"', "\\\"");
            let _ = writeln!(
                manifest,
                "module{} = {{ package = \"{}\", path = \"{}\" }}",
                index, names.package, path
            );
            let _ = writeln!(library_source, "extern crate module{};", index);
        }
        // The shims are compiled in the user's crate, at its profile: unoptimized, a call costs
        // about 500 instructions, so the library is built at `opt-level = 1` (D21).
        let _ = write!(
            manifest,
            "\n[workspace]\n\n[profile.dev]\npanic = \"{}\"\nopt-level = 1\n",
            panic_strategy()
        );
        std::fs::create_dir_all(umbrella.join("src")).map_err(io)?;
        write_if_changed(&umbrella.join("Cargo.toml"), &manifest).map_err(io)?;
        write_if_changed(&umbrella.join("src/lib.rs"), &library_source).map_err(io)?;
        let target = self.directory.join("target");

        // Cargo's own variables of an enclosing build (a test run) are not this build's.
        let environment: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os()
            .filter(|(name, _)| {
                ![
                    "CARGO_TARGET_DIR",
                    "CARGO_MANIFEST_DIR",
                    "CARGO_PRIMARY_PACKAGE",
                ]
                .iter()
                .any(|removed| name == removed)
            })
            .collect();
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let manifest = umbrella.join("Cargo.toml");
        let log = umbrella.join("cargo-output.txt");
        let built = target.join("debug").join(format!(
            "{}{}.{}",
            std::env::consts::DLL_PREFIX,
            package,
            LIBRARY_EXTENSION
        ));
        // Record known input stamps and a filesystem pre-build timestamp before spawning cargo:
        // any file modified at or after `build_start` (including after `rustc` read it and before
        // `ld` finished linking) must never be recorded into `state` (prevents cache poisoning).
        let mut pre_stamps: std::collections::HashMap<PathBuf, Option<Stamp>> =
            std::collections::HashMap::new();
        if let Ok(text) = std::fs::read_to_string(built.with_extension("d")) {
            for path in dep_info_files(&text) {
                pre_stamps.insert(stamp_key(&path), stamp(&path));
            }
        }
        for directory in crates {
            for path in crate_pre_build_files(directory) {
                pre_stamps.insert(stamp_key(&path), stamp(&path));
            }
        }
        for path in toolchain_inputs() {
            pre_stamps.insert(stamp_key(&path), stamp(&path));
        }
        let sentinel_time = |name: &str| -> Option<u128> {
            let sentinel = umbrella.join(name);
            let modified = std::fs::write(&sentinel, b"")
                .ok()
                .and_then(|()| stamp(&sentinel))
                .map(|stamp| stamp.modified);
            let _ = std::fs::remove_file(&sentinel);
            modified
        };
        let build_start = sentinel_time(".build-start");
        let _ = std::fs::remove_file(umbrella.join("state"));

        let run = |offline: bool| -> Result<(bool, String), BuildError> {
            let mut arguments: Vec<&std::ffi::OsStr> = vec![
                "build".as_ref(),
                "--manifest-path".as_ref(),
                manifest.as_os_str(),
                "--target-dir".as_ref(),
                target.as_os_str(),
            ];
            if offline {
                arguments.push("--offline".as_ref());
            }
            let succeeded = crate::spawn::run(&cargo, &arguments, umbrella, &environment, &log)
                .map_err(|error| BuildError::Cargo {
                    message: format!("cannot start cargo: {}", error),
                })?;
            let text = std::fs::read(&log)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default();
            Ok((succeeded, text))
        };
        let (mut succeeded, mut cargo_output) = run(true)?;
        if !succeeded && cargo_output.contains("offline") {
            (succeeded, cargo_output) = run(false)?;
        }
        if !succeeded {
            return Err(BuildError::Cargo {
                message: cargo_output,
            });
        }
        output(&cargo_output);

        let bytes = std::fs::read(&built).map_err(|error| BuildError::Cargo {
            message: format!("cargo built no library at {}: {}", built.display(), error),
        })?;
        let all = crate::read_library_items(&bytes).map_err(|RecordError(message)| {
            BuildError::Cargo {
                message: format!("{}: {}", built.display(), message),
            }
        })?;
        // Each crate gives the items whose shims carry its crate name; a longer name that
        // begins with another's wins.
        let mut per_crate: Vec<Vec<crate::BindingItem>> = vec![Vec::new(); crates.len()];
        for item in all {
            let owner = names
                .iter()
                .enumerate()
                .filter(|(_, names)| {
                    item.symbol
                        .strip_prefix(prism_object::foreign::SHIM_SYMBOL_PREFIX)
                        .and_then(|rest| rest.strip_prefix(names.crate_name.as_str()))
                        .is_some_and(|rest| rest.starts_with("__"))
                })
                .max_by_key(|(_, names)| names.crate_name.len());
            if let Some((index, _)) = owner {
                per_crate[index].push(item);
            }
        }
        let modules = per_crate
            .into_iter()
            .enumerate()
            .map(|(index, items)| {
                BindingModule::new(items)
                    .map_err(|RecordError(message)| BuildError::Crate { index, message })
            })
            .collect::<Result<Vec<_>, _>>()?;

        // The library is copied under its content, so that a later build never changes a file
        // a running program loaded; the older copies are removed.
        let name = format!("library-{}.{}", short_hash(&bytes), LIBRARY_EXTENSION);
        let library = umbrella.join(&name);
        if !library.is_file() {
            let partial = umbrella.join(format!("{}.partial", name));
            std::fs::write(&partial, &bytes).map_err(io)?;
            std::fs::rename(&partial, &library).map_err(io)?;
        }
        if let Ok(entries) = std::fs::read_dir(umbrella) {
            for entry in entries.flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                if file.starts_with("library-") && file != name {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }

        // The fingerprint: the dep-info's files and each crate's manifest and lock file. A file
        // changed after cargo wrote the library is not recorded, so the next run asks cargo.
        let mut inputs = std::fs::read_to_string(built.with_extension("d"))
            .map(|text| dep_info_files(&text))
            .unwrap_or_default();
        for directory in crates {
            for file in [
                "Cargo.toml",
                "Cargo.lock",
                "rust-toolchain.toml",
                "rust-toolchain",
            ] {
                if file == "Cargo.toml" || directory.join(file).is_file() {
                    inputs.push(directory.join(file));
                }
            }
        }
        inputs.extend(toolchain_inputs());
        inputs.sort();
        inputs.dedup();
        let build_end = sentinel_time(".build-end");
        let post_stamps: Vec<(PathBuf, Option<Stamp>)> = inputs
            .iter()
            .map(|path| (path.clone(), stamp(path)))
            .collect();
        let (cacheable, dirty_during_build) =
            classify_build_inputs(&post_stamps, &pre_stamps, build_start, build_end, |path| {
                path.starts_with(umbrella) || path.starts_with(&target)
            });
        if cacheable {
            let stamps: Vec<Stamp> = post_stamps
                .into_iter()
                .filter_map(|(_, recorded)| recorded)
                .collect();
            let state = State {
                library: name,
                stamps,
                records: modules.iter().map(BindingModule::encode).collect(),
            };
            let partial = umbrella.join("state.partial");
            if std::fs::write(&partial, state.encode()).is_ok() {
                let _ = std::fs::rename(&partial, umbrella.join("state"));
            }
        } else {
            let _ = std::fs::remove_file(umbrella.join("state"));
        }
        Ok(BuiltLibrary {
            library,
            modules,
            built: true,
            dirty_during_build,
            inputs,
        })
    }
}

/// The variable that makes the generated crate build with `panic = "abort"`, for the test of the
/// load's refusal only: a library must unwind to turn a panic into a Prism error (D6).
pub const PANIC_VARIABLE: &str = "PRISM_RUST_TEST_PANIC_ABORT";

/// The panic strategy of the generated crate's profile: `unwind`, or `abort` for that test.
fn panic_strategy() -> &'static str {
    if std::env::var_os(PANIC_VARIABLE).is_some_and(|value| value == "1") {
        "abort"
    } else {
        "unwind"
    }
}

/// The files that identify the Rust toolchain a build used, stamped like the sources so that a
/// library is never loaded after the toolchain changed, without starting `rustc -V` on each run
/// (D15 as corrected): the `rustc` that `RUSTC` or `PATH` names, and under rustup its settings
/// and its directory of toolchains, which an install or an update rewrites.
fn toolchain_inputs() -> Vec<PathBuf> {
    let mut inputs = Vec::new();
    let rustc = std::env::var_os("RUSTC")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|directory| directory.join("rustc"))
                .find(|path| path.is_file())
        });
    inputs.extend(rustc);
    let rustup = std::env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".rustup")));
    if let Some(rustup) = rustup {
        for path in [rustup.join("settings.toml"), rustup.join("toolchains")] {
            if path.exists() {
                inputs.push(path);
            }
        }
    }
    inputs
}

/// Writes `contents` to `path` unless it already holds them, so that cargo sees no change.
fn write_if_changed(path: &Path, contents: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|existing| existing == contents) {
        return Ok(());
    }
    std::fs::write(path, contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifests_give_their_names() {
        let names = crate_names(
            "[package]\nname = \"my-core\"\nversion = \"0.1.0\"\n\n[dependencies]\nname = 1\n",
        )
        .unwrap();
        assert_eq!(names.package, "my-core");
        assert_eq!(names.crate_name, "my_core");
        let names = crate_names("[package]\nname=\"a\"\n[lib]\nname = \"b_lib\"\n").unwrap();
        assert_eq!(names.crate_name, "b_lib");
        assert!(crate_names("[workspace]\n").is_none());

        // Inline comments on table headers and values, and single-quoted TOML strings.
        let names = crate_names(
            "[package] # package table\nname = \"comment-core\" # inline comment\n\
             [lib] # lib table\nname = \"lib_core\" # lib comment\n",
        )
        .unwrap();
        assert_eq!(names.package, "comment-core");
        assert_eq!(names.crate_name, "lib_core");

        let names = crate_names("[package]\nname = 'single-core' # single quoted\n").unwrap();
        assert_eq!(names.package, "single-core");
        assert_eq!(names.crate_name, "single_core");

        let names =
            crate_names("[package]\nname = 'pkg-a'\n[lib]\nname = 'custom_lib' # comment\n")
                .unwrap();
        assert_eq!(names.package, "pkg-a");
        assert_eq!(names.crate_name, "custom_lib");

        // Array-of-tables headers do not overwrite `[package]`.
        let names = crate_names("[package]\nname = \"real\"\n[[bin]]\nname = \"tool\"\n").unwrap();
        assert_eq!(names.package, "real");
        assert_eq!(names.crate_name, "real");
    }

    #[test]
    fn duplicate_cargo_names_are_rejected() {
        let root = std::env::temp_dir().join(format!("prism-umbrella-dup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let a = root.join("a");
        let b = root.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let build = RustBuild {
            directory: root.join("build"),
        };

        // Identical package name.
        std::fs::write(a.join("Cargo.toml"), "[package]\nname = \"shared\"\n").unwrap();
        std::fs::write(b.join("Cargo.toml"), "[package]\nname = \"shared\"\n").unwrap();
        let error = build
            .library(&[a.clone(), b.clone()], &mut |_| {})
            .unwrap_err();
        match error {
            BuildError::Crate { index: 1, message } => {
                assert!(
                    message.contains("Cargo package name 'shared'"),
                    "{}",
                    message
                );
                assert!(message.contains(&a.display().to_string()), "{}", message);
                assert!(message.contains(&b.display().to_string()), "{}", message);
            }
            other => panic!("expected duplicate package error, got {:?}", other),
        }

        // Distinct package names that normalize to the same Rust crate name (`foo-bar` vs `foo_bar`).
        std::fs::write(a.join("Cargo.toml"), "[package]\nname = \"foo-bar\"\n").unwrap();
        std::fs::write(b.join("Cargo.toml"), "[package]\nname = \"foo_bar\"\n").unwrap();
        let error = build
            .library(&[a.clone(), b.clone()], &mut |_| {})
            .unwrap_err();
        match error {
            BuildError::Crate { index: 1, message } => {
                assert!(message.contains("Rust crate name 'foo_bar'"), "{}", message);
                assert!(message.contains(&a.display().to_string()), "{}", message);
                assert!(message.contains(&b.display().to_string()), "{}", message);
            }
            other => panic!("expected duplicate crate_name error, got {:?}", other),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dep_info_files_are_split_on_unescaped_spaces() {
        let files = dep_info_files("/t/lib.dylib: /a/src/lib.rs /b/my\\ dir/x.rs\n");
        assert_eq!(
            files,
            [
                PathBuf::from("/a/src/lib.rs"),
                PathBuf::from("/b/my dir/x.rs")
            ]
        );
    }

    #[test]
    fn states_round_trip() {
        let state = State {
            library: "library-00.dylib".to_string(),
            stamps: vec![Stamp {
                path: PathBuf::from("/a b/lib.rs"),
                size: 3,
                modified: 1_700_000_000_123_456_789,
            }],
            records: vec![vec![1, 2, 255], Vec::new()],
        };
        assert_eq!(State::decode(&state.encode()), Some(state));
        assert_eq!(State::decode("prism-rust-state 0\n"), None);
    }

    #[test]
    fn classify_build_inputs_separates_future_mtime_from_mid_build_edits() {
        let source = PathBuf::from("/nonexistent-crate/src/lib.rs");
        let generated = PathBuf::from("/umbrella/src/lib.rs");
        let is_generated = |path: &Path| path.starts_with("/umbrella");
        let make = |path: &Path, size: u64, modified: u128| {
            Some(Stamp {
                path: path.to_path_buf(),
                size,
                modified,
            })
        };

        // 1. Normal untouched file (`modified < build_start`) + generated file inside build window.
        let mut pre = std::collections::HashMap::new();
        pre.insert(source.clone(), make(&source, 10, 100));
        let post = vec![
            (source.clone(), make(&source, 10, 100)),
            (generated.clone(), make(&generated, 50, 250)),
        ];
        assert_eq!(
            classify_build_inputs(&post, &pre, Some(200), Some(300), is_generated),
            (true, false)
        );

        // 2. Untouched file with future mtime (`modified > build_end`, same stamp before & after):
        //    not cacheable, and NOT dirty_during_build (no spurious `--watch` rebuild/restart loop).
        let mut pre = std::collections::HashMap::new();
        pre.insert(source.clone(), make(&source, 10, 10_000));
        let post = vec![(source.clone(), make(&source, 10, 10_000))];
        assert_eq!(
            classify_build_inputs(&post, &pre, Some(200), Some(300), is_generated),
            (false, false)
        );

        // 3. Mid-build edit whose mtime falls inside `[build_start, build_end]`.
        let mut pre = std::collections::HashMap::new();
        pre.insert(source.clone(), make(&source, 10, 100));
        let post = vec![(source.clone(), make(&source, 12, 250))];
        assert_eq!(
            classify_build_inputs(&post, &pre, Some(200), Some(300), is_generated),
            (false, true)
        );

        // 4. Mid-build edit whose mtime jumped into the future (`pre != post`).
        let mut pre = std::collections::HashMap::new();
        pre.insert(source.clone(), make(&source, 10, 100));
        let post = vec![(source.clone(), make(&source, 12, 10_000))];
        assert_eq!(
            classify_build_inputs(&post, &pre, Some(200), Some(300), is_generated),
            (false, true)
        );

        // 5. Same-tick file (`modified == build_start == build_end`) with unchanged size.
        let mut pre = std::collections::HashMap::new();
        pre.insert(source.clone(), make(&source, 10, 200));
        let post = vec![(source.clone(), make(&source, 10, 200))];
        assert_eq!(
            classify_build_inputs(&post, &pre, Some(200), Some(200), is_generated),
            (false, true)
        );

        // 6. Newly discovered input (not in `pre_stamps`) created inside `[build_start, build_end]`.
        let pre = std::collections::HashMap::new();
        let post = vec![(source.clone(), make(&source, 10, 250))];
        assert_eq!(
            classify_build_inputs(&post, &pre, Some(200), Some(300), is_generated),
            (false, true)
        );

        // 7. Newly discovered untouched future-mtime input (`modified > build_end`).
        let pre = std::collections::HashMap::new();
        let post = vec![(source.clone(), make(&source, 10, 10_000))];
        assert_eq!(
            classify_build_inputs(&post, &pre, Some(200), Some(300), is_generated),
            (false, false)
        );
    }

    #[test]
    fn watch_inputs_exclude_umbrella_and_toolchain_entries() {
        let mut inputs = vec![
            PathBuf::from("/workspace/core/Cargo.toml"),
            PathBuf::from("/workspace/core/src/lib.rs"),
            PathBuf::from("/cache/umbrella-123/src/lib.rs"),
        ];
        inputs.extend(toolchain_inputs());
        let library = BuiltLibrary {
            library: PathBuf::from("/cache/umbrella-123/library-00.dylib"),
            modules: Vec::new(),
            built: false,
            dirty_during_build: false,
            inputs,
        };
        assert_eq!(
            library.watch_inputs(),
            [
                PathBuf::from("/workspace/core/Cargo.toml"),
                PathBuf::from("/workspace/core/src/lib.rs"),
            ]
        );
    }
}
