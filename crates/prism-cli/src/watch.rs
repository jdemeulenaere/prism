//! `prism run --watch`: a watch session that keeps a program running while its files change
//! (the `hot-reload` spec).
//!
//! The session runs on the CLI's thread, or on a `watch-session` thread while the main thread
//! serves windows (D17 of `desktop-window`), and the program on a thread of its own, as
//! `prism run` runs it (D2). The session watches the program's files ([`FileWatcher`], D15) or follows an
//! edit script ([`EditScript`], D16). On a change it rebuilds the graph through its
//! [`SourceStore`], which parses only changed files, checks again only the files whose check key
//! changed, and compiles only the units whose code key is not in the plan of the code that is
//! running ([`crate::run::build_program`], D9 and D14). The new units are defined into one new
//! JIT module over the program's tables and finalized while the program keeps running; the
//! program thread applies the reload at its next call (D3). A reload with errors keeps the
//! previous code (D12). When `main` returns or stops with a runtime error, the next change that
//! compiles runs `main` again in a fresh program (D13).
//!
//! Status lines go to stderr and start with `reload:` or `watch:`; the program's output goes to
//! stdout.
//!
//! For compositions (`compose-hot-reload`), each reload names the composable bodies it affects,
//! by their body keys in the kept summaries: those of the units it defines and of every file
//! importing a reloaded file, directly or not ([`affected_bodies`], D4), and the slots its
//! splits retire (D8). An app's event script may edit files too: its `edit` commands reach the
//! session through the runtime's scripted-edit hook, as [`SessionEvent::ScriptedEdit`] (D12).

#![allow(clippy::result_large_err)]

use crate::cache::CacheKeys;
use crate::plan::{BuildPlan, UnitId};
use crate::run::{
    build_program, codegen_error, entry_in_graph, link_build, print_load_timings,
    served_library_files, Build, BuildRequest, KeptFiles, RunOptions,
};
use crate::workspace::{
    assert_workspace_boundary, elaborate_and_summarize, elaborate_file, explain_cache,
    file_check_key, image_for_target, instance_errors, record_file, validate_entry_file,
    CacheOutcome, WorkspaceError,
};
use prism_abi::ContentHash;
use prism_bindings::umbrella::BuiltLibrary;
use prism_codegen::{Program, SlotKind};
use prism_mir::{FileSummary, GenericSummary};
use prism_resolver::{DependencyGraph, ResolveError, RustModuleError, SourceStore};
use prism_runtime::reload::{self, AppliedReload, PendingReload, ScriptedEdit};
use prism_typed_tree::DeclarationPath;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The status line printed before restarting in a fresh process after a Rust rebuild (D7 of
/// `rust-packages`).
const RUST_RESTART_MESSAGE: &str = "watch: rebuilt the Rust library; restarting\n";
/// How long the session waits for a running program to reach a safe point before replacing the
/// process on a Rust rebuild.
const PROCESS_RESTART_GRACE: Duration = Duration::from_millis(100);

/// What the session waits for.
#[derive(Debug)]
pub enum SessionEvent {
    /// Files of the program changed on disk, first noticed at the instant given.
    FilesChanged(Vec<PathBuf>, Instant),
    /// `main` returned, and the run finished with this exit status.
    MainReturned(i32),
    /// The program stopped with a runtime error; the process would have exited with this
    /// status.
    Stopped(i32),
    /// The program wrote its `n`-th newline of the run and waits for the session (D16).
    LineWritten(u64),
    /// The program's event script reached a group of `edit` commands, and the program waits
    /// for the session to request their reload (D12 of `compose-hot-reload`).
    ScriptedEdit(Vec<ScriptedEdit>),
    /// A background build of the program's Rust crates finished (D7 of `rust-packages`).
    RustBuilt {
        crates: Vec<PathBuf>,
        result: Result<(BuiltLibrary, String), RustModuleError>,
    },
    /// An on-demand cycle-report line (`cycles`) arrived on the session's input (D2 of
    /// `cycle-reports`).
    CheckCycles,
}

/// How a watch session ends: either exiting with a status, or replacing the process so that a
/// rebuilt Rust library is loaded cleanly in a fresh address space (D7 of `rust-packages`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatchExit {
    Exit(i32),
    Restart,
}

/// What a change did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadOutcome {
    /// No file read differently, or no unit's code changed.
    Unchanged,
    /// A reload was handed to the running program.
    Requested,
    /// `main` was started in a fresh program.
    Started,
    /// The change did not compile; the program keeps its previous code.
    Failed,
}

/// The time each stage of a reload took, reported with `--timings`.
#[derive(Debug, Clone, Copy, Default)]
struct ReloadTimings {
    detect: Duration,
    front_end: Duration,
    code_generation: Duration,
    linking: Duration,
}

/// Runs `prism run --watch` on `entry` with `options`, following the edit script `edits` when
/// one is given, and returns the session's exit status. Without a script it returns only when the
/// workspace root is removed; the session normally ends with the process (Ctrl-C).
pub fn run_watch(entry: &Path, options: RunOptions, edits: Option<&Path>) -> i32 {
    run_watch_with(entry, options, edits, None)
}

/// What a watch session calls each time the program stops, by returning from `main` or with a
/// runtime error: the window system's `close_all`, since a stopped program thread never drops
/// its window host (D17 of `desktop-window`).
pub type ProgramEndHook = Arc<dyn Fn() + Send + Sync>;

/// [`run_watch`], calling `on_program_end` each time the program stops.
pub fn run_watch_with(
    entry: &Path,
    options: RunOptions,
    edits: Option<&Path>,
    on_program_end: Option<ProgramEndHook>,
) -> i32 {
    match run_watch_session(entry, options, edits, on_program_end) {
        WatchExit::Exit(status) => status,
        WatchExit::Restart => replace_process(),
    }
}

/// Runs a watch session and reports whether it exited or asked to replace the process (so a
/// caller serving windows on the main thread can shut down its event loop before `execv`).
pub(crate) fn run_watch_session(
    entry: &Path,
    options: RunOptions,
    edits: Option<&Path>,
    on_program_end: Option<ProgramEndHook>,
) -> WatchExit {
    let script = match edits.map(EditScript::parse) {
        Some(Ok(script)) => Some(script),
        Some(Err(message)) => {
            eprintln!("Error: {}", message);
            return WatchExit::Exit(1);
        }
        None => None,
    };
    options.configure_ui();
    let mut session = WatchSession::new(entry, options);
    session.on_program_end = on_program_end;
    match script {
        Some(script) => WatchExit::Exit(session.run_script(script)),
        None => session.run_watching_session(),
    }
}

/// Replaces this process with a fresh `prism` invocation carrying the same arguments, working
/// directory, environment and open streams (D7 of `rust-packages`). Returns only if `execv`
/// fails.
pub(crate) fn replace_process() -> i32 {
    prism_runtime::flush_output();
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    let executable = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("watch: cannot restart the process: {}", error);
            return 1;
        }
    };
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let argument_refs: Vec<&std::ffi::OsStr> = arguments
        .iter()
        .map(std::ffi::OsString::as_os_str)
        .collect();
    let error = prism_bindings::spawn::replace_process(executable.as_os_str(), &argument_refs);
    eprintln!("watch: cannot restart the process: {}", error);
    1
}

/// A watch session: the program's sources, what the front end kept of each file, the running
/// program and the plan of the code it runs.
pub struct WatchSession {
    entry: PathBuf,
    options: RunOptions,
    store: SourceStore,
    keys: CacheKeys,
    sender: Sender<SessionEvent>,
    events: Receiver<SessionEvent>,
    /// What the front end kept of each file, from the last build that succeeded. It is keyed by
    /// check keys, so it is valid whether or not that build's code runs.
    kept: KeptFiles,
    /// The live program, if one compiled; kept after `main` returns until a fresh one replaces
    /// it.
    program: Option<Program>,
    /// The plan of the code the program runs.
    running_plan: Option<BuildPlan>,
    /// The plan of the reload requested last, until the session knows whether it was applied.
    pending_plan: Option<BuildPlan>,
    /// Whether `main` is running.
    running: bool,
    /// Whether the session tried to start `main` already.
    attempted: bool,
    /// The exit status of the last run of `main`.
    status: Option<i32>,
    /// Whether the last change after the last run did not compile.
    failed: bool,
    /// The Prism files the session watches: the program's, and the targets of unresolved imports.
    watched: Vec<PathBuf>,
    /// The sorted absolute directories of the Rust crates the program currently imports.
    rust_crates: Vec<PathBuf>,
    /// The Rust dynamic library loaded in this process, if any. Never replaced in place (D7).
    rust_library: Option<PathBuf>,
    /// The Rust crate files watched for changes (dep-info sources and crate manifests, or a
    /// crate's `Cargo.toml` and `src/` files while a build is failing).
    rust_watched: Vec<PathBuf>,
    /// Content hashes of `rust_watched` files when last seen, so unchanged saves start no cargo.
    rust_hashes: HashMap<PathBuf, Option<ContentHash>>,
    /// The crates currently being rebuilt in the background, if a Rust build is in flight.
    rust_building: Option<Vec<PathBuf>>,
    /// Whether another Rust edit arrived while a background Rust build was in flight.
    rust_rebuild_queued: bool,
    /// Whether the last Rust build failed.
    rust_failed: bool,
    /// Whether the initial Rust build saw a concurrent file edit and needs a follow-up rebuild.
    rust_dirty_pending: bool,
    /// Guards against infinite retries if a file's modification time lies in the future.
    rust_dirty_retried: bool,
    /// Whether a Prism file changed while a background Rust build was in flight.
    prism_changed_during_rust_build: bool,
    /// The workspace root of the last graph, which status lines show paths relative to.
    workspace_root: PathBuf,
    /// The output line at which an edit script's step stops the program, or 0.
    line_target: Arc<AtomicU64>,
    /// Lets the program thread stopped at a line continue.
    resume: Sender<()>,
    resume_receiver: Arc<Mutex<Receiver<()>>>,
    /// Called each time the program stops ([`run_watch_with`]).
    on_program_end: Option<ProgramEndHook>,
    /// Whether the next start of `main` says nothing of running it again: the lines of a
    /// layout change already did.
    quiet_start: bool,
    /// Whether the session asked the running program to end because a reload changes the
    /// layout of a class (D20 of `classes`), with the lines that say so: when the run ends,
    /// `main` runs again in a fresh program.
    restart: Option<String>,
}

impl WatchSession {
    /// A session for the program whose entry file is `entry`. Nothing is compiled yet.
    pub fn new(entry: &Path, options: RunOptions) -> Self {
        let (sender, events) = mpsc::channel();
        let (resume, resume_receiver) = mpsc::channel();
        let keys = options
            .cache
            .as_ref()
            .map_or_else(CacheKeys::in_process, |cache| cache.keys().clone());
        Self {
            entry: entry.to_path_buf(),
            options,
            store: SourceStore::new(),
            keys,
            sender,
            events,
            kept: KeptFiles::default(),
            program: None,
            running_plan: None,
            pending_plan: None,
            running: false,
            attempted: false,
            status: None,
            failed: false,
            watched: vec![prism_resolver::absolute_path(entry)],
            rust_crates: Vec::new(),
            rust_library: None,
            rust_watched: Vec::new(),
            rust_hashes: HashMap::new(),
            rust_building: None,
            rust_rebuild_queued: false,
            rust_failed: false,
            rust_dirty_pending: false,
            rust_dirty_retried: false,
            prism_changed_during_rust_build: false,
            workspace_root: PathBuf::new(),
            line_target: Arc::new(AtomicU64::new(0)),
            resume,
            resume_receiver: Arc::new(Mutex::new(resume_receiver)),
            on_program_end: None,
            quiet_start: false,
            restart: None,
        }
    }

    /// The channel through which the session receives its events.
    pub fn sender(&self) -> Sender<SessionEvent> {
        self.sender.clone()
    }

    /// Whether `main` is running.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// The number of modules the live program keeps mapped, if one compiled.
    pub fn live_modules(&self) -> Option<usize> {
        self.program
            .as_ref()
            .map(|program| program.live().module_count())
    }

    /// The files the session watches.
    pub fn watched(&self) -> &[PathBuf] {
        &self.watched
    }

    /// Makes a runtime error stop the program's thread and tell the session, rather than end the
    /// process (D13).
    pub fn install_stop_handler(&self) {
        let sender = Mutex::new(self.sender.clone());
        prism_runtime::set_watch_mode(Some(Arc::new(move |status, exited| {
            if let Ok(sender) = sender.lock() {
                // A program that ends itself with `exitProcess` ends its run as `main`
                // returning does (D10 of `standard-library`).
                let _ = sender.send(match exited {
                    true => SessionEvent::MainReturned(status),
                    false => SessionEvent::Stopped(status),
                });
            }
        })));
    }

    /// Makes the program stop at the output line the session sets as its line target, tell the
    /// session, and apply the reload the session requests once it lets it continue (D16).
    pub fn install_line_hook(&self) {
        let target = Arc::clone(&self.line_target);
        let sender = Mutex::new(self.sender.clone());
        let resume = Arc::clone(&self.resume_receiver);
        prism_runtime::set_line_hook(Some(Arc::new(move |count| {
            if count != target.load(Ordering::SeqCst) {
                return;
            }
            target.store(0, Ordering::SeqCst);
            if let Ok(sender) = sender.lock() {
                let _ = sender.send(SessionEvent::LineWritten(count));
            }
            if let Ok(resume) = resume.lock() {
                let _ = resume.recv();
            }
            reload::apply_now();
            prism_runtime::run_pending_cycle_check();
        })));
    }

    /// Makes an event script's `edit` commands stop the program, tell the session, and continue
    /// once the session has requested their reload or reported their errors (D12 of
    /// `compose-hot-reload`). The reload is applied at the frame loop's next reload point.
    pub fn install_edit_hook(&self) {
        let sender = Mutex::new(self.sender.clone());
        let resume = Arc::clone(&self.resume_receiver);
        reload::set_edit_hook(Some(Arc::new(move |edits| {
            if let Ok(sender) = sender.lock() {
                let _ = sender.send(SessionEvent::ScriptedEdit(edits));
            }
            if let Ok(resume) = resume.lock() {
                let _ = resume.recv();
            }
        })));
    }

    /// Reloads the program after an event script's `edit` commands, then lets it continue.
    /// Returns whether applying the edit requires replacing the process for a changed Rust
    /// library (D7 of `rust-packages`).
    fn scripted_edit(&mut self, edits: Vec<ScriptedEdit>) -> bool {
        let mut changed = Vec::new();
        for edit in edits {
            let target = prism_resolver::absolute_path(&edit.target);
            self.overlay(target.clone(), edit.content);
            changed.push(target);
        }
        let (_, restart) = self.reload_internal(&changed, Instant::now());
        self.resume();
        restart
    }

    /// Stops the program at its `line`-th newline of the run.
    pub fn stop_at_line(&self, line: u64) {
        self.line_target.store(line, Ordering::SeqCst);
    }

    /// Lets the program stopped at a line continue, applying the reload requested meanwhile.
    pub fn resume(&self) {
        let _ = self.resume.send(());
    }

    /// Makes `target` read as `content` from now on, without changing the disk.
    pub fn overlay(&mut self, target: PathBuf, content: String) {
        self.store.set_overlay(target, content);
    }

    /// The next event.
    pub fn next_event(&self) -> Option<SessionEvent> {
        self.events.recv().ok()
    }

    /// Compiles the program and runs `main` in a fresh program, as the session's start does and
    /// as a change does once `main` returned or stopped (D13). A program that does not compile
    /// prints its diagnostics and `watch: waiting for changes`.
    pub fn start(&mut self) -> ReloadOutcome {
        self.start_internal().0
    }

    /// [`start`], also reporting whether a loaded Rust library changed and requires replacing the
    /// process instead of loading a second library in place (D7 of `rust-packages`).
    fn start_internal(&mut self) -> (ReloadOutcome, bool) {
        let run_started = Instant::now();
        let first = !self.attempted;
        self.attempted = true;
        let (graph, build, program, graph_time, linking) = match self.build_fresh() {
            Ok(FreshOutcome::Built(built)) => built,
            Ok(FreshOutcome::RestartProcess) => return (ReloadOutcome::Requested, true),
            Err(error) => {
                eprint!("{}", error.render());
                eprintln!("watch: waiting for changes");
                self.failed = true;
                return (ReloadOutcome::Failed, false);
            }
        };
        if first && self.options.explain_cache {
            let files: Vec<(&Path, CacheOutcome)> = build
                .files
                .iter()
                .map(|(path, outcome)| (path.as_path(), *outcome))
                .collect();
            eprint!(
                "{}",
                explain_cache(
                    self.options
                        .cache
                        .as_ref()
                        .map(crate::BuildCache::directory),
                    &graph.workspace_root,
                    &files,
                    &build.instances
                )
            );
        }
        if self.options.timings {
            print_load_timings(
                crate::Timings {
                    resolve: graph_time,
                    front_end: graph_time + build.front_end,
                    code_generation: build.code_generation,
                    linking,
                },
                &self.options,
            );
        }
        let quiet = std::mem::take(&mut self.quiet_start);
        if !first {
            if !quiet {
                eprintln!("watch: running main again");
            }
            // A later run's first frame is timed from this run's start (D7 of
            // `reactive-app-verification`).
            if self.options.frame_stats {
                prism_ui::host::set_frame_statistics(Some(run_started));
            }
        }
        // The old program's modules are freed: clear tracked objects first so no stale
        // descriptor pointer outlives `self.program`, and reset reload policy in case the
        // previous run stopped abnormally from inside a UI frame loop.
        if !self.running {
            prism_runtime::clear_tracked_objects();
            prism_runtime::reload::reset_policy();
        }
        self.program = None;
        let main = build.main.clone();
        self.kept = build.kept;
        self.running_plan = Some(build.plan);
        self.pending_plan = None;
        self.failed = false;
        let sender = Mutex::new(self.sender.clone());
        let started = program.start_with_tracking(
            &main,
            self.options.arguments.clone(),
            self.options.check_allocations,
            self.options.check_allocations || self.options.track_objects,
            move |status, raised| {
                if let Ok(sender) = sender.lock() {
                    // A run whose `main` returned an error stopped with a runtime error,
                    // its frames cleaned up (D11 of `error-returns`).
                    let _ = sender.send(match raised {
                        true => SessionEvent::Stopped(status),
                        false => SessionEvent::MainReturned(status),
                    });
                }
            },
        );
        self.program = Some(program);
        match started {
            Ok(_) => {
                self.running = true;
                (ReloadOutcome::Started, false)
            }
            Err(error) => {
                eprint!("{}", WorkspaceError::Backend(error).render());
                eprintln!("watch: waiting for changes");
                self.failed = true;
                (ReloadOutcome::Failed, false)
            }
        }
    }

    /// Reloads the program after `changed` files changed, first noticed at `detected` (D9):
    /// nothing when none of them reads differently; `main` in a fresh program when none runs;
    /// otherwise a reload of the units whose code changed, handed to the running program.
    pub fn reload(&mut self, changed: &[PathBuf], detected: Instant) -> ReloadOutcome {
        self.reload_internal(changed, detected).0
    }

    /// [`reload`], also reporting whether the reload requires restarting in a fresh process
    /// because a loaded Rust library changed (D7 of `rust-packages`).
    fn reload_internal(&mut self, changed: &[PathBuf], detected: Instant) -> (ReloadOutcome, bool) {
        let changed: Vec<PathBuf> = changed
            .iter()
            .filter(|path| self.store.has_changed(path))
            .cloned()
            .collect();
        self.store.invalidate(&changed);
        // Only a change of a file the session watches reloads: an edit script may change any
        // file, and a file outside the program is read again once it joins it.
        if !changed.iter().any(|path| self.watched.contains(path)) {
            return (ReloadOutcome::Unchanged, false);
        }
        self.reload_current(detected)
    }

    /// Reloads or starts the program from the store's current files.
    fn reload_current(&mut self, detected: Instant) -> (ReloadOutcome, bool) {
        if !self.running {
            return self.start_internal();
        }
        self.settle_pending();
        let started = Instant::now();
        let (build, prepared, mut timings, composable_bodies) = match self.prepare() {
            Ok(PreparedOutcome::Prepared(prepared)) => prepared,
            Ok(PreparedOutcome::Unchanged) => return (ReloadOutcome::Unchanged, false),
            Ok(PreparedOutcome::RestartProcess) => return (ReloadOutcome::Requested, true),
            Err(error) => {
                eprint!("{}", error.render());
                eprintln!("reload: not applied; the program keeps running its previous code");
                self.failed = true;
                return (ReloadOutcome::Failed, false);
            }
        };
        // A reload that lays out the objects of a class otherwise is not applied: the
        // program holds objects of the old layout, which the new code would read at the new
        // offsets. The program ends at its next reload point or call, and `main` runs again
        // in a fresh program (D20 of `classes`).
        // So is one that gives a class other tables: the program holds objects whose tables
        // hold other positions or conventions (D20 of `interfaces-and-inheritance`).
        // So is one that changes an enum class's entries: the program holds ordinals the new
        // code would read as other entries (D16 of `data-enum-sealed`). An enum class's
        // entries' state is the hidden class `E$Entry`, whose layout change is said as the
        // enum's.
        if !prepared.changed_layouts.is_empty()
            || !prepared.changed_tables.is_empty()
            || !prepared.changed_enums.is_empty()
        {
            let mut enums: Vec<String> = prepared.changed_enums.clone();
            let mut message = String::new();
            for class in &prepared.changed_layouts {
                match class.strip_suffix("$Entry") {
                    Some(enum_class) => enums.push(enum_class.to_string()),
                    None => message.push_str(&format!(
                        "reload: the layout of {} changed; running main again\n",
                        class
                    )),
                }
            }
            enums.sort();
            enums.dedup();
            for enum_class in &enums {
                message.push_str(&format!(
                    "reload: the entries of {} changed; running main again\n",
                    enum_class
                ));
            }
            for class in &prepared.changed_tables {
                message.push_str(&format!(
                    "reload: the supertypes or overridable members of {} changed; running main again\n",
                    class
                ));
            }
            let program = self.program.as_mut().expect("a program runs");
            // Its module is freed: none of its code ever runs.
            drop(program.live_mut().hold(prepared));
            program.live_mut().settle(false);
            self.restart = Some(message.clone());
            reload::request(PendingReload::restart(message));
            return (ReloadOutcome::Requested, false);
        }
        timings.detect = started.saturating_duration_since(detected);
        let mut message = self.applied_message(&build, &prepared.splits, &prepared.renames);
        let units = prepared.unit_names();
        let retired_slots = prepared.retired_slots();
        let program = self.program.as_mut().expect("a program runs");
        let writes = program.live_mut().hold(prepared);
        let modules = program.live().module_count();
        self.kept = build.kept;
        self.pending_plan = Some(build.plan);
        self.failed = false;
        let report_timings = self.options.timings;
        let requested = Instant::now();
        reload::request(PendingReload::new(move || {
            writes.apply();
            if report_timings {
                let milliseconds = |duration: Duration| duration.as_secs_f64() * 1000.0;
                let applied_after = requested.elapsed();
                message.push_str(&format!(
                    "timing: reload {:.3} ms (detect {:.3} ms, front end {:.3} ms, code generation {:.3} ms, linking {:.3} ms, applied after {:.3} ms)\ntiming: live modules {}\n",
                    milliseconds(detected.elapsed()),
                    milliseconds(timings.detect),
                    milliseconds(timings.front_end),
                    milliseconds(timings.code_generation),
                    milliseconds(timings.linking),
                    milliseconds(applied_after),
                    modules
                ));
            }
            AppliedReload {
                units,
                composable_bodies,
                retired_slots,
                message,
            }
        }));
        (ReloadOutcome::Requested, false)
    }

    /// Builds and links every unit of the program into a fresh program, with the time the graph
    /// and the linking took. Refuses to load a second Rust library in place: if a different
    /// library is already loaded in this process and the Prism files check, asks to restart the
    /// process instead (D7 of `rust-packages`).
    fn build_fresh(&mut self) -> Result<FreshOutcome, WorkspaceError> {
        let started = Instant::now();
        let graph = self.graph()?;
        let graph_time = started.elapsed();
        let entry = entry_in_graph(&graph, &self.entry)?;
        let built_rust = self.record_rust_from_graph(&graph);
        if let (Some(loaded), Some(library)) = (&self.rust_library, &built_rust) {
            if loaded != &library.library {
                self.check_graph(&graph, &entry)?;
                return Ok(FreshOutcome::RestartProcess);
            }
        }
        // The library of the program's Rust modules, loaded before any unit is linked (D5 of
        // `rust-packages`).
        crate::rust::load(&graph)?;
        if let Some(library) = built_rust {
            self.rust_library = Some(library.library);
        }
        let mut linker = prism_codegen::Linker::new().map_err(WorkspaceError::Backend)?;
        let build = build_program(
            &BuildRequest {
                graph: &graph,
                entry: &entry,
                cache: self.options.cache.as_ref(),
                keys: &self.keys,
                kept: &self.kept,
                running: None,
                image: self.options.library_image,
                emit_trace_fields: self.options.check_allocations || self.options.track_objects,
            },
            &mut linker,
        )?;
        let (program, linking, _) = link_build(linker, &build)?;
        // A session counts the recompositions of the composables of the program it started
        // (D14 of `strong-skipping`).
        prism_ui::host::set_recomposition_names(build.composable_functions.clone());
        Ok(FreshOutcome::Built((
            graph, build, program, graph_time, linking,
        )))
    }

    /// Builds the reload of the running program: the graph, the build of the units the running
    /// plan lacks, and their module, finalized but not applied.
    fn prepare(&mut self) -> Result<PreparedOutcome, WorkspaceError> {
        let started = Instant::now();
        let graph = self.graph()?;
        let graph_time = started.elapsed();
        let entry = entry_in_graph(&graph, &self.entry)?;
        let built_rust = self.record_rust_from_graph(&graph);
        if let Some(library) = built_rust {
            match &self.rust_library {
                None => {
                    // First Rust library ever loaded in this process (e.g. a Prism edit added
                    // the program's first Rust import): load it before linking.
                    crate::rust::load(&graph)?;
                    self.rust_library = Some(library.library);
                }
                Some(loaded) if loaded != &library.library => {
                    // A different Rust library is already loaded: never swap in place (D7).
                    self.check_graph(&graph, &entry)?;
                    return Ok(PreparedOutcome::RestartProcess);
                }
                Some(_) => {}
            }
        }
        let program = self.program.as_ref().expect("a program runs");
        let mut linker = program.live().linker().map_err(WorkspaceError::Backend)?;
        let build = build_program(
            &BuildRequest {
                graph: &graph,
                entry: &entry,
                cache: self.options.cache.as_ref(),
                keys: &self.keys,
                kept: &self.kept,
                running: self.running_plan.as_ref(),
                image: self.options.library_image,
                emit_trace_fields: self.options.check_allocations || self.options.track_objects,
            },
            &mut linker,
        )?;
        if build.units.is_empty() {
            self.kept = build.kept;
            return Ok(PreparedOutcome::Unchanged);
        }
        let linking_started = Instant::now();
        linker.set_value_keys(build.value_keys.clone());
        for unit in &build.units {
            linker
                .define_artifact(unit.id.name(), &unit.artifact)
                .map_err(WorkspaceError::Backend)?;
        }
        let prepared = linker.prepare().map_err(WorkspaceError::Backend)?;
        let timings = ReloadTimings {
            detect: Duration::ZERO,
            front_end: graph_time + build.front_end,
            code_generation: build.code_generation,
            linking: linking_started.elapsed(),
        };
        let bodies = affected_bodies(&graph, &build);
        Ok(PreparedOutcome::Prepared((
            build, prepared, timings, bodies,
        )))
    }

    /// Checks every file of `graph`, its entry `main` and its generic instances without loading
    /// any Rust library or linking any code (D7 of `rust-packages`). Reuses kept and cached
    /// summaries and writes newly checked files to the build cache.
    fn check_graph(&self, graph: &DependencyGraph, entry: &Path) -> Result<(), WorkspaceError> {
        let image = image_for_target(self.options.library_image)?;
        let (abis, _) = prism_pipeline::extract_abis_with(graph, image)?;
        let mut served = served_library_files(graph, &abis, image);
        let cache = self.options.cache.as_ref();
        let mut summaries: Vec<FileSummary> = Vec::new();
        let mut entry_summary: Option<FileSummary> = None;

        for cluster in graph.topological_order() {
            for file_path in &cluster.files {
                let summary = if let Some((_, summary)) = served.remove(file_path) {
                    summary
                } else {
                    let key = file_check_key(&self.keys, graph, &abis, file_path);
                    if let Some(kept) = self
                        .kept
                        .files
                        .get(file_path)
                        .filter(|kept| kept.check_key == key)
                    {
                        kept.summary.clone()
                    } else if let Some(summary) = cache.and_then(|cache| cache.read_check(&key)) {
                        summary
                    } else {
                        let file = elaborate_and_summarize(graph, &abis, file_path)?;
                        if let Some(cache) = cache {
                            record_file(&file, cache, &key);
                        }
                        file.summary
                    }
                };
                if file_path == entry {
                    entry_summary = Some(summary.clone());
                }
                summaries.push(summary);
            }
        }
        if entry_summary
            .as_ref()
            .and_then(|summary| summary.entry_point.as_ref())
            .is_none()
        {
            let mir = elaborate_file(graph, &abis, entry)?;
            prism_codegen::find_main(&mir)
                .map_err(|error| codegen_error(graph, entry, vec![error]))?;
        }
        prism_codegen::plan_instances(&summaries.iter().collect::<Vec<_>>())
            .map_err(|errors| instance_errors(graph, errors))?;
        Ok(())
    }

    /// Settles the reload requested last: if the program has not applied it, takes it back and
    /// frees its module; otherwise its plan becomes the running one (D12).
    fn settle_pending(&mut self) {
        let Some(program) = self.program.as_mut() else {
            return;
        };
        match reload::withdraw() {
            Some(_) => {
                program.live_mut().settle(false);
                self.pending_plan = None;
            }
            None => {
                if let Some(plan) = self.pending_plan.take() {
                    program.live_mut().settle(true);
                    self.running_plan = Some(plan);
                }
            }
        }
    }

    /// Handles the end of a run: `main` returned with `status`, or stopped with a runtime error
    /// when `stopped`.
    pub fn program_ended(&mut self, status: i32, stopped: bool) {
        let _ = self.program_ended_internal(status, stopped);
    }

    /// [`program_ended`], returning whether restarting `main` after a layout change requires
    /// replacing the process because a loaded Rust library changed.
    fn program_ended_internal(&mut self, status: i32, stopped: bool) -> bool {
        if let Some(on_program_end) = &self.on_program_end {
            on_program_end();
        }
        // The run ended because a reload changes the layout of a class: `main` runs again
        // in a fresh program, with the new code (D20 of `classes`). A program that ended by
        // itself before it reached a reload point is told nothing: the session says why
        // `main` runs again.
        if let Some(message) = self.restart.take() {
            self.running = false;
            self.line_target.store(0, Ordering::SeqCst);
            if reload::withdraw().is_some() {
                eprint!("{}", message);
            }
            // An app's event script goes on where it was: its lines before the reload,
            // the `edit` that brought it included, do not run again in the fresh program.
            prism_ui::resume_script();
            self.quiet_start = true;
            let (_, restart) = self.start_internal();
            return restart;
        }
        self.running = false;
        self.status = Some(status);
        self.failed = false;
        self.line_target.store(0, Ordering::SeqCst);
        self.settle_pending();
        if stopped {
            eprintln!("watch: the program stopped with a runtime error; waiting for changes");
        } else {
            eprintln!(
                "watch: main returned with status {}; waiting for changes",
                status
            );
        }
        false
    }

    /// The session's exit status: that of the last run of `main`, or 1 when the last change
    /// after it did not compile, or when `main` never ran.
    pub fn exit_status(&self) -> i32 {
        match (self.failed, self.status) {
            (false, Some(status)) => status,
            _ => 1,
        }
    }

    /// The program's dependency graph, rebuilt through the store. Records the files to watch,
    /// with the target of an import that does not resolve.
    fn graph(&mut self) -> Result<DependencyGraph, WorkspaceError> {
        validate_entry_file(&self.entry)?;
        // The library modules the precompiled library holds are never parsed (D8 of
        // `precompiled-library`).
        let precompiled = crate::workspace::precompiled_modules(self.options.library_image)?;
        let graph = match DependencyGraph::from_entry_with_precompiled(
            &self.entry,
            &mut self.store,
            precompiled,
        ) {
            Ok(graph) => graph,
            Err(error) => {
                // The files this attempt reached are watched too, so that fixing the file in
                // error, or a file importing it, is seen even when no build succeeded before.
                let reached = self
                    .store
                    .paths()
                    .map(Path::to_path_buf)
                    .chain(error_file(&error).map(Path::to_path_buf))
                    .collect::<Vec<PathBuf>>();
                for path in reached {
                    if !self.watched.contains(&path) {
                        self.watched.push(path);
                    }
                }
                self.watched.sort();
                if let ResolveError::RustModule { directory, .. } = &error {
                    let mut failed = crate::rust::failed_directories();
                    if failed.is_empty() {
                        failed.push(directory.clone());
                    }
                    failed.sort();
                    failed.dedup();
                    if self.rust_crates.is_empty() {
                        self.rust_crates = failed.clone();
                    }
                    self.add_fallback_rust_watches(&failed, true);
                    self.rust_failed = true;
                }
                return Err(match error {
                    // The source shown is what the store parsed, which may be an overlay's.
                    ResolveError::Parse {
                        path,
                        source,
                        error,
                    } => WorkspaceError::Parse {
                        source,
                        path,
                        error,
                    },
                    other => WorkspaceError::Resolve(other),
                });
            }
        };
        assert_workspace_boundary(&graph)?;
        // The library is in the executable: it never changes during a session, so it is not
        // watched, and its units are never rebuilt (D3 of `standard-library`).
        let mut watched: Vec<PathBuf> = graph
            .nodes
            .values()
            .filter(|node| !node.is_library() && !node.is_rust_module())
            .map(|node| node.path.clone())
            .collect();
        watched.sort();
        // A file the program no longer imports is not watched, so the store reads it again if
        // an import brings it back: it may have changed meanwhile.
        let dropped: Vec<PathBuf> = self
            .watched
            .iter()
            .filter(|path| !graph.nodes.contains_key(*path))
            .cloned()
            .collect();
        self.store.invalidate(&dropped);
        self.watched = watched;
        self.workspace_root = graph.workspace_root.clone();
        Ok(graph)
    }

    /// Updates the session's Rust crate list and watched crate files from `graph`, returning the
    /// built library for its crates if it imports any.
    fn record_rust_from_graph(&mut self, graph: &DependencyGraph) -> Option<BuiltLibrary> {
        let mut crates: Vec<PathBuf> = graph
            .nodes
            .values()
            .filter(|node| node.is_rust_module())
            .map(|node| node.path.clone())
            .collect();
        crates.sort();
        self.rust_crates = crates;
        if self.rust_crates.is_empty() {
            self.rust_watched.clear();
            self.rust_hashes.clear();
            self.rust_failed = false;
            self.rust_dirty_pending = false;
            self.rust_dirty_retried = false;
            return None;
        }
        let built = crate::rust::built_library(&self.rust_crates);
        if let Some(library) = &built {
            self.rust_failed = false;
            if library.dirty_during_build {
                self.rust_dirty_pending = true;
            }
            self.set_rust_watches(library.watch_inputs());
        }
        built
    }

    /// Replaces the watched Rust files with `files`, keeping the recorded hashes of files that
    /// were already watched so an edit that raced with a build is still seen.
    fn set_rust_watches(&mut self, mut files: Vec<PathBuf>) {
        files.sort();
        files.dedup();
        let kept: HashSet<&PathBuf> = files.iter().collect();
        self.rust_hashes.retain(|path, _| kept.contains(path));
        for path in &files {
            self.rust_hashes
                .entry(path.clone())
                .or_insert_with(|| hash_file(path));
        }
        self.rust_watched = files;
    }

    /// Adds each crate's manifest and `src/` files to the Rust watch list after a failed build
    /// (for example when a crate failed at startup with no dep-info yet, or when a newly added
    /// `mod` file failed to compile). When `hash_new` is false (after a background build failed),
    /// newly discovered files are recorded as `None` so a file created while cargo was running
    /// triggers a catch-up rebuild.
    fn add_fallback_rust_watches(&mut self, crates: &[PathBuf], hash_new: bool) {
        let mut files = self.rust_watched.clone();
        for directory in crates {
            files.extend(fallback_crate_files(directory));
        }
        files.sort();
        files.dedup();
        for path in &files {
            if hash_new {
                self.rust_hashes
                    .entry(path.clone())
                    .or_insert_with(|| hash_file(path));
            } else {
                self.rust_hashes.entry(path.clone()).or_insert(None);
            }
        }
        self.rust_watched = files;
    }

    /// Updates `watcher` with the session's watched files and any failed Rust crates whose `src/`
    /// directories need recursive watching for newly created modules (such as `mod extra;`).
    fn update_watcher(&self, watcher: &mut FileWatcher) {
        let failed: &[PathBuf] = if self.rust_failed {
            &self.rust_crates
        } else {
            &[]
        };
        watcher.watch_with_failed_crates(&self.all_watched(), failed);
    }

    /// Whether `path` is a Rust source or manifest file inside one of this session's Rust crates.
    fn is_in_rust_crate(&self, path: &Path) -> bool {
        let canonical_path = canonical(path);
        for directory in &self.rust_crates {
            if let Ok(relative) = path.strip_prefix(directory) {
                if is_failed_crate_source(relative) {
                    return true;
                }
            }
            if let (Some(canonical_path), Ok(canonical_dir)) =
                (&canonical_path, directory.canonicalize())
            {
                if let Ok(relative) = canonical_path.strip_prefix(&canonical_dir) {
                    if is_failed_crate_source(relative) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Snapshots the current content hashes of all watched Rust files before starting a build.
    fn snapshot_rust_hashes(&mut self) {
        for path in &self.rust_watched {
            self.rust_hashes.insert(path.clone(), hash_file(path));
        }
    }

    /// Every file the file watcher watches: Prism files plus any watched Rust crate files.
    fn all_watched(&self) -> Vec<PathBuf> {
        if self.rust_watched.is_empty() {
            return self.watched.clone();
        }
        let mut files = self.watched.clone();
        files.extend(self.rust_watched.iter().cloned());
        files.sort();
        files.dedup();
        files
    }

    /// Starts rebuilding the session's Rust crates on a background thread while the program
    /// keeps running (D7 of `rust-packages`).
    fn start_rust_build(&mut self) {
        if self.rust_crates.is_empty() {
            return;
        }
        let crates = self.rust_crates.clone();
        self.rust_building = Some(crates.clone());
        let sender = self.sender.clone();
        std::thread::Builder::new()
            .name("rust-build".to_string())
            .spawn(move || {
                let mut cargo_output = String::new();
                let result = crate::rust::build_library(&crates, &mut |text| {
                    cargo_output.push_str(text);
                })
                .map(|library| (library, cargo_output));
                let _ = sender.send(SessionEvent::RustBuilt { crates, result });
            })
            .expect("the Rust build thread starts");
    }

    /// Checks the program's Prism files against the prebuilt Rust modules active in the thread's
    /// scoped override, returning whether the graph still imports any Rust module.
    fn check_against_rust(&mut self) -> Result<bool, WorkspaceError> {
        let graph = self.graph()?;
        let entry = entry_in_graph(&graph, &self.entry)?;
        self.check_graph(&graph, &entry)?;
        let mut crates: Vec<PathBuf> = graph
            .nodes
            .values()
            .filter(|node| node.is_rust_module())
            .map(|node| node.path.clone())
            .collect();
        crates.sort();
        self.rust_crates = crates;
        if self.rust_crates.is_empty() {
            self.rust_watched.clear();
            self.rust_hashes.clear();
        }
        Ok(!self.rust_crates.is_empty())
    }

    /// Handles a batch of file-system events in [`run_watching_session`], dispatching Rust crate
    /// edits to a background build and Prism edits to normal hot reload (D7 of `rust-packages`).
    fn handle_files_changed(
        &mut self,
        paths: &[PathBuf],
        detected: Instant,
        watcher: &mut FileWatcher,
    ) -> Option<WatchExit> {
        if self.rust_watched.is_empty() && !self.rust_failed {
            let (_, restart) = self.reload_internal(paths, detected);
            if restart {
                self.stop_for_process_restart(RUST_RESTART_MESSAGE);
                return Some(WatchExit::Restart);
            }
            self.update_watcher(watcher);
            self.catch_up();
            return None;
        }
        let mut rust_paths = Vec::new();
        let mut prism_paths = Vec::new();
        for path in paths {
            if self.rust_watched.contains(path) || (self.rust_failed && self.is_in_rust_crate(path))
            {
                rust_paths.push(path.clone());
            } else {
                prism_paths.push(path.clone());
            }
        }
        let rust_changed = rust_paths.iter().any(|path| {
            let current = hash_file(path);
            match self.rust_hashes.get(path) {
                Some(previous) => *previous != current,
                None => true,
            }
        });
        if rust_changed {
            let mut watched_grew = false;
            for path in &rust_paths {
                if !self.rust_watched.contains(path) {
                    self.rust_watched.push(path.clone());
                    watched_grew = true;
                }
            }
            if watched_grew {
                self.rust_watched.sort();
                self.rust_watched.dedup();
                self.update_watcher(watcher);
            }
            self.rust_dirty_retried = false;
            self.snapshot_rust_hashes();
            if !prism_paths.is_empty() {
                let changed_prism: Vec<PathBuf> = prism_paths
                    .iter()
                    .filter(|path| self.store.has_changed(path))
                    .cloned()
                    .collect();
                if !changed_prism.is_empty() {
                    self.store.invalidate(&changed_prism);
                    self.prism_changed_during_rust_build = true;
                }
            }
            if self.rust_building.is_some() {
                self.rust_rebuild_queued = true;
            } else {
                self.start_rust_build();
            }
            return None;
        }
        if !prism_paths.is_empty() {
            if self.rust_building.is_some() {
                let changed_prism: Vec<PathBuf> = prism_paths
                    .iter()
                    .filter(|path| self.store.has_changed(path))
                    .cloned()
                    .collect();
                if !changed_prism.is_empty() {
                    self.store.invalidate(&changed_prism);
                    self.prism_changed_during_rust_build = true;
                }
                return None;
            }
            // When no watched Rust file changed and the session already loaded this crate set
            // cleanly, reuse its in-memory BuiltLibrary across a Prism-only reload so an untouched
            // future-mtime Rust file (whose disk `state` was intentionally skipped) does not
            // re-invoke cargo or trigger a spurious process restart.
            let reuse_loaded = if !self.failed
                && !self.rust_failed
                && !self.rust_crates.is_empty()
                && !self.rust_watched.iter().any(|path| {
                    self.rust_hashes
                        .get(path)
                        .is_none_or(|recorded| hash_file(path) != *recorded)
                }) {
                crate::rust::built_library(&self.rust_crates)
                    .filter(|library| self.rust_library.as_ref() == Some(&library.library))
            } else {
                None
            };
            let (_, restart) = match reuse_loaded {
                Some(library) => {
                    let crates = self.rust_crates.clone();
                    crate::rust::with_prebuilt(&crates, Ok(library), || {
                        self.reload_internal(&prism_paths, detected)
                    })
                }
                None => self.reload_internal(&prism_paths, detected),
            };
            if restart {
                self.stop_for_process_restart(RUST_RESTART_MESSAGE);
                return Some(WatchExit::Restart);
            }
            self.update_watcher(watcher);
            self.catch_up();
        }
        None
    }

    /// Handles the completion of a background Rust build (D7 of `rust-packages`).
    fn handle_rust_built(
        &mut self,
        crates: Vec<PathBuf>,
        result: Result<(BuiltLibrary, String), RustModuleError>,
        watcher: &mut FileWatcher,
    ) -> Option<WatchExit> {
        self.rust_building = None;
        let built_dirty = matches!(&result, Ok((library, _)) if library.dirty_during_build);
        let disk_changed = self.rust_watched.iter().any(|path| {
            self.rust_hashes
                .get(path)
                .is_none_or(|recorded| hash_file(path) != *recorded)
        });
        let queued = std::mem::take(&mut self.rust_rebuild_queued);
        let dirty_retry = built_dirty && !self.rust_dirty_retried;
        if queued || disk_changed || dirty_retry {
            self.rust_dirty_retried = !(queued || disk_changed) && dirty_retry;
            self.snapshot_rust_hashes();
            self.start_rust_build();
            return None;
        }
        self.rust_dirty_retried = false;
        let prism_changed = std::mem::take(&mut self.prism_changed_during_rust_build);
        match result {
            Err(rust_error) => {
                match crate::rust::with_prebuilt(&crates, Err(rust_error), || self.graph()) {
                    Err(error) => {
                        eprint!("{}", error.render());
                        if self.running {
                            eprintln!(
                                "reload: not applied; the program keeps running its previous code"
                            );
                        } else {
                            eprintln!("watch: waiting for changes");
                        }
                        self.failed = true;
                        self.rust_failed = true;
                        self.add_fallback_rust_watches(&crates, false);
                        self.update_watcher(watcher);
                        self.catch_up();
                    }
                    Ok(_) => {
                        // A Prism edit during the build dropped the failing crate import.
                        self.rust_failed = false;
                        let (_, restart) = self.reload_current(Instant::now());
                        if restart {
                            self.stop_for_process_restart(RUST_RESTART_MESSAGE);
                            return Some(WatchExit::Restart);
                        }
                        self.update_watcher(watcher);
                        self.catch_up();
                    }
                }
                None
            }
            Ok((library, cargo_output)) => {
                if library.built && !cargo_output.is_empty() {
                    eprint!("{}", cargo_output);
                }
                self.rust_failed = false;
                self.set_rust_watches(library.watch_inputs());
                self.update_watcher(watcher);
                if self.rust_library.is_none() && !self.running {
                    // The session never loaded a Rust library yet (e.g. a crate failed at
                    // startup and was just fixed): start directly in this process.
                    let (_, restart) = self.start_internal();
                    if restart {
                        self.stop_for_process_restart(RUST_RESTART_MESSAGE);
                        return Some(WatchExit::Restart);
                    }
                    self.update_watcher(watcher);
                    self.catch_up();
                    return None;
                }
                let checked = crate::rust::with_prebuilt(&crates, Ok(library.clone()), || {
                    self.check_against_rust()
                });
                match checked {
                    Err(error) => {
                        eprint!("{}", error.render());
                        if self.running {
                            eprintln!(
                                "reload: not applied; the program keeps running its previous code"
                            );
                        } else {
                            eprintln!("watch: waiting for changes");
                        }
                        self.failed = true;
                        self.update_watcher(watcher);
                        self.catch_up();
                        None
                    }
                    Ok(has_rust) => {
                        if has_rust
                            && self.rust_library.is_some()
                            && self.rust_library.as_ref() != Some(&library.library)
                        {
                            self.stop_for_process_restart(RUST_RESTART_MESSAGE);
                            return Some(WatchExit::Restart);
                        }
                        if !has_rust || prism_changed {
                            let (_, restart) = self.reload_current(Instant::now());
                            if restart {
                                self.stop_for_process_restart(RUST_RESTART_MESSAGE);
                                return Some(WatchExit::Restart);
                            }
                            self.update_watcher(watcher);
                            self.catch_up();
                        }
                        None
                    }
                }
            }
        }
    }

    /// Stops any running program cleanly and ensures `message` is printed exactly once before
    /// replacing the process (D7 of `rust-packages`).
    fn stop_for_process_restart(&mut self, message: &str) {
        if !self.running {
            prism_runtime::flush_output();
            eprint!("{}", message);
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            return;
        }
        reload::request(PendingReload::restart(message.to_string()));
        let deadline = Instant::now() + PROCESS_RESTART_GRACE;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match self.events.recv_timeout(remaining) {
                Ok(SessionEvent::Stopped(_)) | Ok(SessionEvent::MainReturned(_)) => {
                    self.running = false;
                    if let Some(on_program_end) = &self.on_program_end {
                        on_program_end();
                    }
                    break;
                }
                Ok(SessionEvent::LineWritten(_)) | Ok(SessionEvent::ScriptedEdit(_)) => {
                    self.resume();
                }
                Ok(SessionEvent::FilesChanged(..))
                | Ok(SessionEvent::RustBuilt { .. })
                | Ok(SessionEvent::CheckCycles) => {}
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        if reload::withdraw().is_some() {
            prism_runtime::flush_output();
            eprint!("{}", message);
        }
        if self.running {
            if let Some(on_program_end) = &self.on_program_end {
                on_program_end();
            }
        }
        prism_runtime::flush_output();
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
    }

    /// The text the program thread prints once the reload of `build` is applied: `reload:
    /// applied <files>`, with the number of instances compiled, then one note per split slot
    /// ("Contract Changes Are Reported"), and one per function named anew because its name
    /// became overloaded or stopped being ("Overloads Have Their Own Slots").
    fn applied_message(
        &self,
        build: &Build,
        splits: &[(String, SlotKind)],
        renames: &[(String, String)],
    ) -> String {
        let paths: HashMap<&str, &Path> = build
            .plan
            .units
            .iter()
            .map(|unit| (unit.module.as_str(), unit.path.as_path()))
            .collect();
        // A unit of the precompiled library is defined for the first time, not reloaded.
        let files: Vec<String> = build
            .units
            .iter()
            .filter(|unit| !unit.precompiled)
            .filter_map(|unit| match &unit.id {
                UnitId::File(module) => Some(self.shown(paths.get(module.as_str()).copied()?)),
                UnitId::Instance(_) => None,
            })
            .collect();
        let instances = build
            .units
            .iter()
            .filter(|unit| matches!(unit.id, UnitId::Instance(_)))
            .count();
        let mut message = format!("reload: applied {}", files.join(", "));
        match instances {
            0 => {}
            1 => message.push_str(" (1 instance)"),
            n => message.push_str(&format!(" ({} instances)", n)),
        }
        message.push('\n');
        for (symbol, kind) in splits {
            message.push_str(&match kind {
                SlotKind::Function => format!(
                    "reload: the signature of {} changed; code already running keeps calling its previous version\n",
                    symbol
                ),
                SlotKind::Closure => format!(
                    "reload: the captures of {} changed; values made before keep calling its previous version\n",
                    symbol
                ),
            });
        }
        for (old, new) in renames {
            message.push_str(&format!(
                "reload: {} is now {}; code already running keeps calling its previous version\n",
                old, new
            ));
        }
        message
    }

    /// `path` relative to the workspace root, with `/` separators.
    fn shown(&self, path: &Path) -> String {
        let relative = path.strip_prefix(&self.workspace_root).unwrap_or(path);
        relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// Stops any running program and reports that `--edits` cannot replace the process to load a
    /// different Rust library.
    fn fail_script_rust_restart(&mut self) -> i32 {
        self.stop_for_process_restart("");
        eprintln!(
            "watch: restarting the process for a changed Rust library is not supported with --edits"
        );
        1
    }

    /// Triggers an on-demand cycle-analysis pass (D2 of `cycle-reports`): wakes/interrupts a
    /// running program so it runs on the program thread at a quiescent safe point, or analyzes a
    /// quiescent finished program while its JIT descriptors are still mapped.
    fn handle_check_cycles(&self) {
        if !self.options.check_allocations && !self.options.track_objects {
            return;
        }
        if self.running {
            prism_runtime::request_cycle_check();
        } else if self.program.is_some() && prism_runtime::is_object_run_quiescent() {
            if let Some(report) = prism_runtime::report_new_cycles() {
                prism_runtime::write_cycle_report(&report);
            }
        }
    }

    /// Runs the session following `script` (D16): starts the program, applies each group of
    /// edits at its trigger, and ends once no step is left and no program runs.
    pub fn run_script(&mut self, script: EditScript) -> i32 {
        self.install_stop_handler();
        self.install_line_hook();
        self.install_edit_hook();
        let mut groups = script.groups.into_iter().peekable();
        // The line a step waits for is set before the program can run past it: before it
        // starts, and before it continues from the line of the step before.
        self.arm(groups.peek());
        self.start();
        loop {
            let Some(group) = groups.peek() else {
                if !self.running {
                    return self.exit_status();
                }
                if self.wait_for_end() {
                    return self.fail_script_rust_restart();
                }
                continue;
            };
            match group.trigger {
                Trigger::Line(line) => {
                    if !self.running {
                        eprintln!(
                            "watch: the edit script's step \"after line {}\" was never reached",
                            line
                        );
                        return 1;
                    }
                    match self.next_event() {
                        Some(SessionEvent::LineWritten(_)) => {
                            let group = groups.next().expect("a group is next");
                            let check_cycles = group.check_cycles;
                            if !group.edits.is_empty() {
                                let changed = self.apply_edits(group);
                                let (_, restart) = self.reload_internal(&changed, Instant::now());
                                if restart {
                                    reload::request(PendingReload::restart(String::new()));
                                    self.resume();
                                    return self.fail_script_rust_restart();
                                }
                            }
                            if check_cycles {
                                prism_runtime::request_cycle_check();
                            }
                            self.arm(groups.peek());
                            self.resume();
                        }
                        Some(SessionEvent::MainReturned(status)) => {
                            if self.program_ended_internal(status, false) {
                                return self.fail_script_rust_restart();
                            }
                        }
                        Some(SessionEvent::Stopped(status)) => {
                            if self.program_ended_internal(status, true) {
                                return self.fail_script_rust_restart();
                            }
                        }
                        Some(SessionEvent::FilesChanged(..))
                        | Some(SessionEvent::RustBuilt { .. }) => {}
                        Some(SessionEvent::CheckCycles) => self.handle_check_cycles(),
                        Some(SessionEvent::ScriptedEdit(edits)) => {
                            if self.scripted_edit(edits) {
                                return self.fail_script_rust_restart();
                            }
                        }
                        None => return self.exit_status(),
                    }
                }
                Trigger::Exit => {
                    if self.running {
                        if self.wait_for_end() {
                            return self.fail_script_rust_restart();
                        }
                        continue;
                    }
                    let group = groups.next().expect("a group is next");
                    let check_cycles = group.check_cycles;
                    let has_edits = !group.edits.is_empty();
                    if check_cycles {
                        self.handle_check_cycles();
                    }
                    if has_edits {
                        let changed = self.apply_edits(group);
                        self.arm(groups.peek());
                        let (_, restart) = self.reload_internal(&changed, Instant::now());
                        if restart {
                            return self.fail_script_rust_restart();
                        }
                    } else {
                        self.arm(groups.peek());
                    }
                }
            }
        }
    }

    /// Stops the program at the line `next` waits for, if it is an `after line` step.
    fn arm(&self, next: Option<&EditGroup>) {
        if let Some(EditGroup {
            trigger: Trigger::Line(line),
            ..
        }) = next
        {
            self.stop_at_line(*line);
        }
    }

    /// Waits until the running program's `main` returns or it stops. Returns whether an edit or
    /// restart during the wait required replacing the process for a changed Rust library.
    fn wait_for_end(&mut self) -> bool {
        while self.running {
            match self.next_event() {
                Some(SessionEvent::MainReturned(status)) => {
                    if self.program_ended_internal(status, false) {
                        return true;
                    }
                }
                Some(SessionEvent::Stopped(status)) => {
                    if self.program_ended_internal(status, true) {
                        return true;
                    }
                }
                Some(SessionEvent::LineWritten(_)) => self.resume(),
                Some(SessionEvent::FilesChanged(..)) | Some(SessionEvent::RustBuilt { .. }) => {}
                Some(SessionEvent::CheckCycles) => self.handle_check_cycles(),
                Some(SessionEvent::ScriptedEdit(edits)) => {
                    if self.scripted_edit(edits) {
                        return true;
                    }
                }
                None => return false,
            }
        }
        false
    }

    /// Applies the edits of `group` to the overlay, returning their targets.
    fn apply_edits(&mut self, group: EditGroup) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        for edit in group.edits {
            self.overlay(edit.target.clone(), edit.content);
            changed.push(edit.target);
        }
        changed
    }

    /// Reports the watched files that changed on disk since the last build read them, as a
    /// change first noticed now. A file saved after the build read it but before its directory
    /// was registered with the watcher has no event, so the session looks once its watch is
    /// registered; a change that also has an event is reloaded once, since the second report
    /// finds the content already read. Files the store holds no content for, or has marked to
    /// read again, are left to their events, so a build that stopped before reading a file
    /// does not report it again and again.
    fn catch_up(&mut self) {
        let mut changed: Vec<PathBuf> = self
            .watched
            .iter()
            .filter(|path| !self.store.is_stale(path))
            .filter(
                |path| match (self.store.content(path), self.store.current_content(path)) {
                    (Some(before), Ok(now)) => before != now,
                    _ => false,
                },
            )
            .cloned()
            .collect();
        if std::mem::take(&mut self.rust_dirty_pending)
            && self.rust_building.is_none()
            && !self.rust_crates.is_empty()
        {
            self.rust_dirty_retried = true;
            self.snapshot_rust_hashes();
            self.start_rust_build();
        }
        if self.rust_building.is_none() {
            for path in &self.rust_watched {
                if let Some(previous) = self.rust_hashes.get(path) {
                    if hash_file(path) != *previous {
                        changed.push(path.clone());
                    }
                }
            }
            if self.rust_failed {
                for directory in &self.rust_crates {
                    for path in fallback_crate_files(directory) {
                        if !self.rust_hashes.contains_key(&path) && path.is_file() {
                            changed.push(path);
                        }
                    }
                }
            }
        }
        if !changed.is_empty() {
            let _ = self
                .sender
                .send(SessionEvent::FilesChanged(changed, Instant::now()));
        }
    }

    /// The directory whose removal ends the session: the workspace root of the last graph, or
    /// the entry file's directory while no graph was built.
    fn root(&self) -> PathBuf {
        if self.workspace_root.as_os_str().is_empty() {
            let entry = prism_resolver::absolute_path(&self.entry);
            entry.parent().map(Path::to_path_buf).unwrap_or(entry)
        } else {
            self.workspace_root.clone()
        }
    }

    /// Whether the session's root no longer exists, removed or renamed away: no file of the
    /// program can change any more, and the watcher's directories are gone with it, so the
    /// session ends rather than wait forever while its program keeps running.
    fn root_removed(&self) -> Option<PathBuf> {
        let root = self.root();
        (!root.is_dir()).then_some(root)
    }

    /// Runs the session on file-system events (D15), until the process ends, or until the
    /// workspace root is removed, which ends the session with status 1.
    pub fn run_watching(&mut self) -> i32 {
        match self.run_watching_session() {
            WatchExit::Exit(status) => status,
            WatchExit::Restart => replace_process(),
        }
    }

    /// [`run_watching`], returning [`WatchExit::Restart`] when a rebuilt Rust library requires
    /// replacing the process (D7 of `rust-packages`).
    pub(crate) fn run_watching_session(&mut self) -> WatchExit {
        self.install_stop_handler();
        self.install_edit_hook();
        if self.options.check_allocations || self.options.track_objects {
            spawn_stdin_listener(self.sender());
        }
        let mut watcher = FileWatcher::start(self.sender());
        self.start();
        self.update_watcher(&mut watcher);
        self.catch_up();
        loop {
            // Checked before each wait: a root removed before the watcher registered its
            // directories has no event.
            if let Some(root) = self.root_removed() {
                eprintln!(
                    "watch: the workspace root {} was removed; the session ends",
                    root.display()
                );
                return WatchExit::Exit(1);
            }
            match self.next_event() {
                // A change that removed the root ends the session at the check above, rather
                // than report the program's files as missing.
                Some(SessionEvent::FilesChanged(..)) if self.root_removed().is_some() => {}
                Some(SessionEvent::FilesChanged(paths, detected)) => {
                    if let Some(exit) = self.handle_files_changed(&paths, detected, &mut watcher) {
                        return exit;
                    }
                }
                Some(SessionEvent::RustBuilt { crates, result }) => {
                    if let Some(exit) = self.handle_rust_built(crates, result, &mut watcher) {
                        return exit;
                    }
                }
                Some(SessionEvent::MainReturned(status)) => {
                    if self.program_ended_internal(status, false) {
                        self.stop_for_process_restart(RUST_RESTART_MESSAGE);
                        return WatchExit::Restart;
                    }
                    self.update_watcher(&mut watcher);
                }
                Some(SessionEvent::Stopped(status)) => {
                    if self.program_ended_internal(status, true) {
                        self.stop_for_process_restart(RUST_RESTART_MESSAGE);
                        return WatchExit::Restart;
                    }
                    self.update_watcher(&mut watcher);
                }
                Some(SessionEvent::LineWritten(_)) => self.resume(),
                Some(SessionEvent::CheckCycles) => self.handle_check_cycles(),
                Some(SessionEvent::ScriptedEdit(edits)) => {
                    if self.scripted_edit(edits) {
                        self.stop_for_process_restart(RUST_RESTART_MESSAGE);
                        return WatchExit::Restart;
                    }
                    self.update_watcher(&mut watcher);
                }
                None => return WatchExit::Exit(self.exit_status()),
            }
        }
    }
}

/// Reads lines from stdin on a background thread during an interactive `--watch` session so
/// typing `cycles` triggers an on-demand cycle report (D2 of `cycle-reports`). Exits quietly on
/// EOF without stopping the watch session.
fn spawn_stdin_listener(sender: Sender<SessionEvent>) {
    let _ = std::thread::Builder::new()
        .name("watch-stdin".to_string())
        .spawn(move || {
            use std::io::BufRead;
            let stdin = std::io::stdin();
            let mut reader = stdin.lock();
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {
                        if line.trim() == "cycles"
                            && sender.send(SessionEvent::CheckCycles).is_err()
                        {
                            return;
                        }
                    }
                }
            }
        });
}

/// What [`WatchSession::build_fresh`] produced: either a fresh linked program, or a verified
/// rebuild that requires replacing the process because a different Rust library is loaded.
#[allow(clippy::large_enum_variant)]
enum FreshOutcome {
    Built((DependencyGraph, Build, Program, Duration, Duration)),
    RestartProcess,
}

/// What [`WatchSession::prepare`] produced.
#[allow(clippy::large_enum_variant)]
enum PreparedOutcome {
    Unchanged,
    Prepared(
        (
            Build,
            prism_codegen::PreparedReload,
            ReloadTimings,
            Vec<u64>,
        ),
    ),
    RestartProcess,
}

/// The content hash of `path`, or `None` when it does not exist or cannot be read.
fn hash_file(path: &Path) -> Option<ContentHash> {
    std::fs::read(path)
        .ok()
        .map(|bytes| ContentHash::of(&bytes))
}

/// The files of a Rust crate watched when no dep-info exists or the last build failed: its
/// manifest, lock file if present, `src/lib.rs`, and every `.rs` file under `src/`.
fn fallback_crate_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = vec![directory.join("Cargo.toml"), directory.join("src/lib.rs")];
    for optional in ["Cargo.lock", "rust-toolchain.toml", "rust-toolchain"] {
        let path = directory.join(optional);
        if path.is_file() {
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
    files.sort();
    files.dedup();
    files
}

/// The body keys of the composable bodies the reload of `build` affects (D4 and D5 of
/// `compose-hot-reload`): those of the files whose units it defines and of every file that
/// imports one of them, directly or not, and those of the generic of every instance unit it
/// defines.
fn affected_bodies(graph: &DependencyGraph, build: &Build) -> Vec<u64> {
    let paths: HashMap<&str, &Path> = build
        .plan
        .units
        .iter()
        .map(|unit| (unit.module.as_str(), unit.path.as_path()))
        .collect();
    let mut reloaded = Vec::new();
    let mut generics = Vec::new();
    // A unit of the precompiled library a reload defines is linked for the first time: it
    // reloads nothing.
    for unit in build.units.iter().filter(|unit| !unit.precompiled) {
        match &unit.id {
            UnitId::File(module) => reloaded.extend(paths.get(module.as_str()).copied()),
            UnitId::Instance(symbol) => generics.extend(build.instance_generics.get(symbol)),
        }
    }
    let imports: Vec<(&Path, &[PathBuf])> = graph
        .nodes
        .iter()
        .map(|(path, node)| (path.as_path(), node.direct_imports.as_slice()))
        .collect();
    composable_bodies(&imports, &build.kept, &reloaded, &generics)
}

/// The body keys of the files of `reloaded`, of the files that import them through `imports`
/// (each file with its direct imports), directly or not, found by one breadth-first pass over
/// the reversed imports, and of the generics `generics`, from the summaries of `kept`.
/// Linear in the program's files, imports and composable bodies.
fn composable_bodies(
    imports: &[(&Path, &[PathBuf])],
    kept: &KeptFiles,
    reloaded: &[&Path],
    generics: &[&DeclarationPath],
) -> Vec<u64> {
    let mut importers: HashMap<&Path, Vec<&Path>> = HashMap::new();
    for (file, targets) in imports {
        for target in targets.iter() {
            importers.entry(target.as_path()).or_default().push(file);
        }
    }
    let mut affected: Vec<&Path> = Vec::new();
    let mut seen: HashSet<&Path> = HashSet::new();
    let mut queue: std::collections::VecDeque<&Path> = reloaded.iter().copied().collect();
    while let Some(file) = queue.pop_front() {
        if !seen.insert(file) {
            continue;
        }
        affected.push(file);
        if let Some(importers) = importers.get(file) {
            queue.extend(importers.iter().copied());
        }
    }
    let mut bodies = Vec::new();
    for file in affected {
        if let Some(kept) = kept.files.get(file) {
            bodies.extend_from_slice(&kept.summary.composable_bodies);
            for generic in &kept.summary.generics {
                bodies.extend_from_slice(&generic.composable_bodies);
            }
        }
    }
    if !generics.is_empty() {
        let by_path: HashMap<&DeclarationPath, &GenericSummary> = kept
            .files
            .values()
            .flat_map(|file| &file.summary.generics)
            .map(|generic| (&generic.path, generic))
            .collect();
        for path in generics {
            if let Some(generic) = by_path.get(path) {
                bodies.extend_from_slice(&generic.composable_bodies);
            }
        }
    }
    bodies
}

impl Drop for WatchSession {
    /// A session that ends while its program's thread still runs, as when its workspace root is
    /// removed, keeps the program's code mapped: the thread runs in it until the process ends,
    /// which follows the session's end. When no program runs, clear tracked objects before
    /// dropping `self.program` so no stale descriptor pointer outlives the JIT modules.
    fn drop(&mut self) {
        if self.running {
            std::mem::forget(self.program.take());
        } else {
            prism_runtime::clear_tracked_objects();
        }
    }
}

/// The file a resolution error is about, if it names one.
fn error_file(error: &ResolveError) -> Option<&Path> {
    match error {
        ResolveError::PackagePathMismatch { file, .. }
        | ResolveError::PackageHeterogeneity { file, .. }
        | ResolveError::InconsistentWorkspaceRoot { file, .. }
        | ResolveError::ReservedPackage { file, .. } => Some(file),
        ResolveError::FileNotFound { target_path, .. } => Some(target_path),
        ResolveError::Io { path, .. } | ResolveError::Parse { path, .. } => Some(path),
        ResolveError::WorkspaceBoundaryViolation { .. }
        | ResolveError::InvalidImportPath { .. }
        | ResolveError::LibraryImportNotFound { .. }
        | ResolveError::RustModule { .. } => None,
    }
}

// --- Edit scripts (D16)

/// When a group of edits is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// When the program writes its `n`-th newline of the current run.
    Line(u64),
    /// Once no program runs.
    Exit,
}

/// One edit: `target` reads as `content`, the replacement file's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub target: PathBuf,
    pub content: String,
}

/// Consecutive steps with the same trigger, applied as one reload (and/or an on-demand cycle
/// check).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditGroup {
    pub trigger: Trigger,
    pub edits: Vec<Edit>,
    /// Whether this step requests an on-demand cycle report (`cycles`, D2 of `cycle-reports`).
    pub check_cycles: bool,
}

/// An edit script: its groups, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditScript {
    pub groups: Vec<EditGroup>,
}

impl EditScript {
    /// Reads the script at `path`. Paths in it are relative to its directory.
    pub fn parse(path: &Path) -> Result<EditScript, String> {
        let text = std::fs::read_to_string(path).map_err(|error| {
            format!("cannot read the edit script {}: {}", path.display(), error)
        })?;
        let directory = path.parent().unwrap_or(Path::new("."));
        Self::parse_text(&text, directory, &|replacement: &Path| {
            std::fs::read_to_string(replacement).map_err(|error| error.to_string())
        })
        .map_err(|error| format!("{}: {}", path.display(), error))
    }

    /// Parses the script `text`, whose paths are relative to `directory`, reading replacements
    /// with `read`.
    pub fn parse_text(
        text: &str,
        directory: &Path,
        read: &dyn Fn(&Path) -> Result<String, String>,
    ) -> Result<EditScript, String> {
        let mut groups: Vec<EditGroup> = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let number = index + 1;
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = || format!("line {} is not an edit step: '{}'", number, line);
            let (trigger, action) = line.split_once(':').ok_or_else(bad)?;
            let trigger = match trigger.trim().strip_prefix("after").map(str::trim) {
                Some("exit") => Trigger::Exit,
                Some(rest) => {
                    let count = rest.strip_prefix("line").ok_or_else(bad)?.trim();
                    match count.parse::<u64>() {
                        Ok(count) if count > 0 => Trigger::Line(count),
                        _ => return Err(bad()),
                    }
                }
                None => return Err(bad()),
            };
            let words: Vec<&str> = action.split_whitespace().collect();
            if words.as_slice() == ["cycles"] {
                match groups.last_mut() {
                    Some(group) if group.trigger == trigger => group.check_cycles = true,
                    _ => groups.push(EditGroup {
                        trigger,
                        edits: Vec::new(),
                        check_cycles: true,
                    }),
                }
                continue;
            }
            let [verb, target, replacement] = words[..] else {
                return Err(bad());
            };
            if verb != "edit" {
                return Err(bad());
            }
            let target = prism_resolver::absolute_path(&directory.join(target));
            let replacement = directory.join(replacement);
            let content = read(&replacement).map_err(|error| {
                format!(
                    "line {}: cannot read {}: {}",
                    number,
                    replacement.display(),
                    error
                )
            })?;
            let edit = Edit { target, content };
            match groups.last_mut() {
                Some(group) if group.trigger == trigger => group.edits.push(edit),
                _ => groups.push(EditGroup {
                    trigger,
                    edits: vec![edit],
                    check_cycles: false,
                }),
            }
        }
        Ok(EditScript { groups })
    }
}

// --- File watching (D15)

/// The quiet period after the last relevant event before a change is reported.
const QUIET: Duration = Duration::from_millis(10);
/// The longest a change waits after its first event.
const LONGEST_WAIT: Duration = Duration::from_millis(100);
/// The interval of the polling fallback.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Whether `relative` (a path inside a failing Rust crate) is a Rust source or manifest file
/// whose creation or edit should trigger a rebuild.
fn is_failed_crate_source(relative: &Path) -> bool {
    let mut components = relative.components();
    let Some(first) = components.next() else {
        return false;
    };
    let first_name = first.as_os_str().to_string_lossy();
    if first_name == "target" || first_name.starts_with('.') {
        return false;
    }
    if relative.extension().and_then(|ext| ext.to_str()) == Some("rs") {
        return true;
    }
    matches!(
        relative.file_name().and_then(|name| name.to_str()),
        Some("Cargo.toml" | "Cargo.lock" | "rust-toolchain.toml" | "rust-toolchain")
    )
}

/// Watches the directories that hold the program's files, non-recursively, and reports changes
/// of those files as [`SessionEvent::FilesChanged`], debounced: after the first relevant event
/// it waits for [`QUIET`] without events, and at most [`LONGEST_WAIT`] (D15). Watching
/// directories rather than files sees editors that save by renaming a temporary file over the
/// original. While a Rust crate build is failing, its `src/` directory is also watched
/// recursively so creating a missing `mod` file (such as `src/extra.rs`) triggers a rebuild.
/// When the platform's events are unavailable it polls.
pub struct FileWatcher {
    watcher: Box<dyn notify::Watcher + Send>,
    directories: HashMap<PathBuf, notify::RecursiveMode>,
    /// Each watched file by its canonical spelling, which events use, with the session's
    /// spelling.
    files: Arc<Mutex<HashMap<PathBuf, PathBuf>>>,
    /// Failing Rust crates as `(canonical_directory, session_directory)` pairs so newly created
    /// `.rs` files inside them are delivered until the crate builds again.
    failed_crates: Arc<Mutex<Vec<(PathBuf, PathBuf)>>>,
}

impl FileWatcher {
    /// A watcher reporting to `events`, with nothing watched yet.
    pub fn start(events: Sender<SessionEvent>) -> FileWatcher {
        let (sender, receiver) = mpsc::channel::<notify::Result<notify::Event>>();
        let files: Arc<Mutex<HashMap<PathBuf, PathBuf>>> = Arc::default();
        let failed_crates: Arc<Mutex<Vec<(PathBuf, PathBuf)>>> = Arc::default();
        let debounced = Arc::clone(&files);
        let debounced_crates = Arc::clone(&failed_crates);
        std::thread::Builder::new()
            .name("watch".to_string())
            .spawn(move || debounce(receiver, debounced, debounced_crates, events))
            .expect("the watcher's thread starts");
        let native = notify::recommended_watcher(sender.clone());
        let watcher: Box<dyn notify::Watcher + Send> = match native {
            Ok(watcher) => Box::new(watcher),
            Err(_) => {
                eprintln!(
                    "watch: file events are unavailable; polling every {} ms",
                    POLL_INTERVAL.as_millis()
                );
                let config = notify::Config::default().with_poll_interval(POLL_INTERVAL);
                Box::new(
                    notify::PollWatcher::new(sender, config).expect("the polling watcher starts"),
                )
            }
        };
        FileWatcher {
            watcher,
            directories: HashMap::new(),
            files,
            failed_crates,
        }
    }

    /// Watches exactly `files`, registering the directories that hold them and dropping those
    /// that hold none any more.
    pub fn watch(&mut self, files: &[PathBuf]) {
        self.watch_with_failed_crates(files, &[]);
    }

    /// Watches `files` non-recursively and each failing Rust crate's `src/` directory
    /// recursively so newly created Rust modules are seen before cargo emits dep-info for them.
    pub fn watch_with_failed_crates(&mut self, files: &[PathBuf], failed_crates: &[PathBuf]) {
        let mut canonical = HashMap::new();
        let mut directories: HashMap<PathBuf, notify::RecursiveMode> = HashMap::new();
        for file in files {
            let Some(parent) = file.parent() else {
                continue;
            };
            let Ok(directory) = parent.canonicalize() else {
                continue;
            };
            if let Some(name) = file.file_name() {
                canonical.insert(directory.join(name), file.clone());
            }
            directories
                .entry(directory)
                .or_insert(notify::RecursiveMode::NonRecursive);
        }
        let mut canonical_crates = Vec::new();
        for crate_directory in failed_crates {
            let Ok(canonical_crate) = crate_directory.canonicalize() else {
                continue;
            };
            directories
                .entry(canonical_crate.clone())
                .or_insert(notify::RecursiveMode::NonRecursive);
            let source = canonical_crate.join("src");
            if source.is_dir() {
                directories.insert(source, notify::RecursiveMode::Recursive);
            }
            canonical_crates.push((canonical_crate, crate_directory.clone()));
        }
        *self
            .files
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = canonical;
        *self
            .failed_crates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = canonical_crates;
        for (directory, old_mode) in &self.directories {
            if directories.get(directory) != Some(old_mode) {
                let _ = self.watcher.unwatch(directory);
            }
        }
        for (directory, new_mode) in &directories {
            if self.directories.get(directory) != Some(new_mode) {
                let _ = self.watcher.watch(directory, *new_mode);
            }
        }
        self.directories = directories;
    }
}

/// The canonical spelling of `path`: its directory canonicalized, then its name, so that a
/// deleted or renamed file still has one.
fn canonical(path: &Path) -> Option<PathBuf> {
    let directory = path.parent()?.canonicalize().ok()?;
    Some(directory.join(path.file_name()?))
}

/// The watcher's thread: collects the events of watched files and reports each change once it
/// has been quiet for [`QUIET`], or [`LONGEST_WAIT`] after its first event.
fn debounce(
    receiver: Receiver<notify::Result<notify::Event>>,
    files: Arc<Mutex<HashMap<PathBuf, PathBuf>>>,
    failed_crates: Arc<Mutex<Vec<(PathBuf, PathBuf)>>>,
    events: Sender<SessionEvent>,
) {
    let relevant = |event: notify::Result<notify::Event>| -> Vec<PathBuf> {
        let Ok(event) = event else {
            return Vec::new();
        };
        if event.kind.is_access() {
            return Vec::new();
        }
        let files = files
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let failed_crates = failed_crates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut changed = Vec::new();
        for path in &event.paths {
            // A path whose directory is gone cannot be canonicalized; the platform reports
            // canonical paths, so it is looked up as given.
            let key = canonical(path).unwrap_or_else(|| path.clone());
            if let Some(file) = files.get(&key) {
                changed.push(file.clone());
                continue;
            }
            let mut matched_failed = false;
            for (canonical_crate, session_crate) in failed_crates.iter() {
                if let Ok(relative) = key.strip_prefix(canonical_crate) {
                    if is_failed_crate_source(relative) {
                        changed.push(session_crate.join(relative));
                        matched_failed = true;
                        break;
                    }
                    if relative == Path::new("src") && key.is_dir() {
                        changed.push(session_crate.join("src/lib.rs"));
                        matched_failed = true;
                        break;
                    }
                }
            }
            if matched_failed {
                continue;
            }
            // An event on a watched directory itself, as when it is removed or renamed: each
            // watched file in it may have changed.
            changed.extend(
                files
                    .iter()
                    .filter(|(canonical, _)| canonical.parent() == Some(key.as_path()))
                    .map(|(_, file)| file.clone()),
            );
        }
        changed
    };
    while let Ok(event) = receiver.recv() {
        let mut changed: Vec<PathBuf> = relevant(event);
        if changed.is_empty() {
            continue;
        }
        let first = Instant::now();
        loop {
            let left = LONGEST_WAIT.saturating_sub(first.elapsed());
            if left.is_zero() {
                break;
            }
            match receiver.recv_timeout(QUIET.min(left)) {
                Ok(event) => changed.extend(relevant(event)),
                Err(_) => break,
            }
        }
        changed.sort();
        changed.dedup();
        if events
            .send(SessionEvent::FilesChanged(changed, first))
            .is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<EditScript, String> {
        EditScript::parse_text(text, Path::new("/case"), &|path: &Path| {
            Ok(format!("content of {}", path.display()))
        })
    }

    /// A kept file whose summary lists `bodies`, with a generic `generic` listing
    /// `generic_bodies` when it is given.
    fn kept_file(bodies: &[u64], generic: Option<(&str, &[u64])>) -> crate::run::KeptFile {
        crate::run::KeptFile {
            check_key: prism_abi::ContentHash([0; 32]),
            summary: prism_mir::FileSummary {
                composable_bodies: bodies.to_vec(),
                generics: generic
                    .into_iter()
                    .map(|(name, bodies)| GenericSummary {
                        path: DeclarationPath::new("lib/leaf", name),
                        type_parameters: Vec::new(),
                        record_hash: [0; 32],
                        calls: Vec::new(),
                        defaults: Vec::new(),
                        composable_bodies: bodies.to_vec(),
                    })
                    .collect(),
                ..prism_mir::FileSummary::default()
            },
            elaborated: None,
        }
    }

    /// D4 of `compose-hot-reload`: an edit of a leaf affects the leaf's bodies and those of its
    /// importers, directly or not, and not those of a sibling; an instance unit affects its
    /// generic's.
    #[test]
    fn a_reload_affects_the_bodies_of_its_files_and_their_importers() {
        let (leaf, middle, top, sibling) = (
            PathBuf::from("/w/lib/leaf.prism"),
            PathBuf::from("/w/lib/middle.prism"),
            PathBuf::from("/w/app/main.prism"),
            PathBuf::from("/w/lib/sibling.prism"),
        );
        let mut kept = KeptFiles::default();
        kept.files
            .insert(leaf.clone(), kept_file(&[1], Some(("Each", &[5, 6]))));
        kept.files.insert(middle.clone(), kept_file(&[2], None));
        kept.files.insert(top.clone(), kept_file(&[3], None));
        kept.files.insert(sibling.clone(), kept_file(&[4], None));
        let middle_imports = [leaf.clone()];
        let top_imports = [middle.clone(), sibling.clone()];
        let imports: Vec<(&Path, &[PathBuf])> = vec![
            (leaf.as_path(), &[]),
            (middle.as_path(), &middle_imports),
            (top.as_path(), &top_imports),
            (sibling.as_path(), &[]),
        ];
        let mut bodies = composable_bodies(&imports, &kept, &[leaf.as_path()], &[]);
        bodies.sort();
        assert_eq!(bodies, [1, 2, 3, 5, 6]);
        let mut bodies = composable_bodies(&imports, &kept, &[sibling.as_path()], &[]);
        bodies.sort();
        assert_eq!(bodies, [3, 4]);
        let generic = DeclarationPath::new("lib/leaf", "Each");
        assert_eq!(composable_bodies(&imports, &kept, &[], &[&generic]), [5, 6]);
    }

    #[test]
    fn steps_are_parsed_and_grouped_by_trigger() {
        let script = parse(
            "# a comment\n\
             after line 2: edit lib/math.prism lib/math.prism.v2\n\
             \n\
             after line 2: edit app/main.prism app/main.prism.v2\n\
             after exit: edit app/main.prism app/main.prism.v3\n\
             after line 1: edit main.prism main.prism.v4\n",
        )
        .unwrap();
        let triggers: Vec<(Trigger, usize)> = script
            .groups
            .iter()
            .map(|group| (group.trigger, group.edits.len()))
            .collect();
        assert_eq!(
            triggers,
            [
                (Trigger::Line(2), 2),
                (Trigger::Exit, 1),
                (Trigger::Line(1), 1)
            ]
        );
        let first = &script.groups[0].edits[0];
        assert_eq!(first.target, Path::new("/case/lib/math.prism"));
        assert_eq!(first.content, "content of /case/lib/math.prism.v2");
    }

    #[test]
    fn bad_lines_are_errors_naming_the_line() {
        for (text, line) in [
            ("after line two: edit a b\n", 1),
            ("\nbefore exit: edit a b\n", 2),
            ("after line 0: edit a b\n", 1),
            ("after exit edit a b\n", 1),
            ("after exit: change a b\n", 1),
            ("after exit: edit a\n", 1),
            ("after exit: edit a b c\n", 1),
        ] {
            let error = parse(text).unwrap_err();
            assert!(
                error.starts_with(&format!("line {} ", line)),
                "{:?}: {}",
                text,
                error
            );
        }
        let missing = EditScript::parse_text("after exit: edit a b\n", Path::new("/case"), &|_| {
            Err("no such file".to_string())
        })
        .unwrap_err();
        assert!(missing.contains("no such file"), "{}", missing);
    }

    #[test]
    fn cycles_steps_are_parsed_and_grouped() {
        let script = parse(
            "after line 1: cycles\n\
             after line 2: edit a.prism a.prism.v2\n\
             after line 2: cycles\n\
             after exit: cycles\n",
        )
        .unwrap();
        let summary: Vec<(Trigger, usize, bool)> = script
            .groups
            .iter()
            .map(|group| (group.trigger, group.edits.len(), group.check_cycles))
            .collect();
        assert_eq!(
            summary,
            [
                (Trigger::Line(1), 0, true),
                (Trigger::Line(2), 1, true),
                (Trigger::Exit, 0, true),
            ]
        );
        assert!(parse("after exit: cycles extra\n").is_err());
    }
}
