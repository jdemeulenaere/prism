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
        let toolchain = toolchain_inputs();
        let mut files: Vec<PathBuf> = self
            .inputs
            .iter()
            .filter(|path| umbrella.is_none_or(|directory| !path.starts_with(directory)))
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

/// The names `manifest` declares in its `[package]` and `[lib]` tables: enough TOML to read a
/// `name = "..."` line of each, which is how every manifest writes them.
pub fn crate_names(manifest: &str) -> Option<CrateNames> {
    let mut table = String::new();
    let mut package = None;
    let mut library = None;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            table = line
                .trim_matches(|c| c == '[' || c == ']')
                .trim()
                .to_string();
            continue;
        }
        let Some(value) = line.strip_prefix("name") else {
            continue;
        };
        let Some(value) = value.trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_string();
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

        let built = target.join("debug").join(format!(
            "{}{}.{}",
            std::env::consts::DLL_PREFIX,
            package,
            LIBRARY_EXTENSION
        ));
        let bytes = std::fs::read(&built).map_err(|error| BuildError::Cargo {
            message: format!("cargo built no library at {}: {}", built.display(), error),
        })?;
        let all = BindingModule::from_library_bytes(&bytes).map_err(|RecordError(message)| {
            BuildError::Cargo {
                message: format!("{}: {}", built.display(), message),
            }
        })?;
        // Each crate gives the items whose shims carry its crate name; a longer name that
        // begins with another's wins.
        let mut per_crate: Vec<Vec<crate::BindingItem>> = vec![Vec::new(); crates.len()];
        for item in all.items {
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
        let library_time = stamp(&built).map(|stamp| stamp.modified).unwrap_or(0);
        let stamps: Option<Vec<Stamp>> = inputs.iter().map(|path| stamp(path)).collect();
        if let Some(stamps) =
            stamps.filter(|stamps| stamps.iter().all(|stamp| stamp.modified <= library_time))
        {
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
