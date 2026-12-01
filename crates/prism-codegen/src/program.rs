//! A linked program and how it runs (D19 and D27 of `codegen-core`).

use crate::error::BackendError;
use crate::instances::{check_instances, collect_instances};
use crate::link::{FunctionTable, Linker};
use crate::reload::LiveProgram;
use crate::symbols::function_symbol;
use prism_mir::MirFile;
use prism_typed_tree::DeclarationPath;

/// The stack size of the thread a program runs on, the same on every platform.
pub const PROGRAM_STACK_SIZE: usize = 8 * 1024 * 1024;

/// The files of a program, compiled and linked in memory, with the loads a watch session
/// reloads into it.
pub struct Program {
    live: LiveProgram,
}

/// A program whose `main` runs on its own thread ([`Program::start`]).
pub struct RunningProgram {
    thread: std::thread::JoinHandle<i32>,
}

impl RunningProgram {
    /// Waits for `main` to return and gives the exit status [`prism_runtime::finish`] gave.
    pub fn join(self) -> Result<i32, BackendError> {
        self.thread
            .join()
            .map_err(|_| BackendError::new("the program's thread panicked"))
    }

    /// Whether the program's thread has ended.
    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }
}

impl Program {
    pub(crate) fn new(live: LiveProgram) -> Self {
        Self { live }
    }

    /// The program's code and tables across reloads.
    pub fn live(&self) -> &LiveProgram {
        &self.live
    }

    /// The program's code and tables across reloads, to prepare and hold a reload.
    pub fn live_mut(&mut self) -> &mut LiveProgram {
        &mut self.live
    }

    /// Compiles and links `files`, each of which passed [`crate::check_file`], with the
    /// instances of generics they need, which must pass [`crate::check_instances`].
    pub fn compile(files: &[MirFile]) -> Result<Program, BackendError> {
        let instances = collect_instances(&files.iter().collect::<Vec<_>>())
            .map_err(|errors| BackendError::new(format!("instances rejected: {:?}", errors)))?;
        check_instances(&instances)
            .map_err(|errors| BackendError::new(format!("instances rejected: {:?}", errors)))?;
        let mut linker = Linker::new()?;
        for file in files {
            linker.add_file(file)?;
        }
        for instance in &instances {
            linker.add_instance(instance)?;
        }
        linker.link()
    }

    /// The program's function table.
    pub fn table(&self) -> &FunctionTable {
        self.live.table()
    }

    /// The address the slot of `symbol` holds: the linked function, or the unlinked stub.
    pub fn function_address(&self, symbol: &str) -> Option<*const u8> {
        self.live.table().get(symbol)
    }

    /// Runs the program from `main`, a function without parameters or result, on a thread of
    /// its own with a fixed stack, with `arguments` recorded by the runtime and the allocation
    /// check on when `check_allocations` is. Returns the exit status the runtime's `finish`
    /// gives: 0 when `main` returns, 102 when the check finds allocations still live. A runtime
    /// error ends the process with status 101 instead, and an invalid free under the check with
    /// status 102.
    pub fn run(
        &self,
        main: &DeclarationPath,
        arguments: Vec<String>,
        check_allocations: bool,
    ) -> Result<i32, BackendError> {
        self.start(main, arguments, check_allocations, |_, _| {})?
            .join()
    }

    /// Starts the program from `main` as [`Program::run`] does, without waiting for it:
    /// `on_return` is called on the program's thread with the exit status once `main` returned
    /// and the run finished, and whether `main` returned an error, which was reported (D11 of
    /// `error-returns`). Under watch mode a fatal runtime error parks the thread instead
    /// (`prism_runtime::set_watch_mode`), and `on_return` is never called.
    pub fn start(
        &self,
        main: &DeclarationPath,
        arguments: Vec<String>,
        check_allocations: bool,
        on_return: impl FnOnce(i32, bool) + Send + 'static,
    ) -> Result<RunningProgram, BackendError> {
        self.start_with_tracking(
            main,
            arguments,
            check_allocations,
            check_allocations,
            on_return,
        )
    }

    /// [`Program::start`] with an explicit live-object registry switch (`track_objects`), for
    /// watch sessions that report unreachable cycles without enabling the allocation check.
    pub fn start_with_tracking(
        &self,
        main: &DeclarationPath,
        arguments: Vec<String>,
        check_allocations: bool,
        track_objects: bool,
        on_return: impl FnOnce(i32, bool) + Send + 'static,
    ) -> Result<RunningProgram, BackendError> {
        let symbol = function_symbol(main);
        let address = self
            .function_address(&symbol)
            .ok_or_else(|| BackendError::new(format!("{} is not linked", symbol)))?
            as usize;
        let thread = std::thread::Builder::new()
            .name("main".to_string())
            .stack_size(PROGRAM_STACK_SIZE)
            .spawn(move || {
                // Under the allocation check, the cells the program owns are freed, then the
                // compositions still live when `main` returns are reported, then the groups,
                // slots, cells and nodes still live, before the leaks (D13 of
                // `compose-runtime`, D12 of `state-handles`, D6 of
                // `reactive-app-verification`). The report reads this thread's runtime state,
                // and `finish` runs on this thread.
                prism_runtime::set_finish_report(Some(finish_report));
                // A reload applied on this thread invalidates the scopes of the compositions it
                // affects (D3 of `compose-hot-reload`).
                prism_runtime::reload::set_applied_hook(Some(
                    prism_compose::reload::reload_applied,
                ));
                // This thread runs the program's generated code: it holds the program role for
                // the whole run, waiting for the thread of a run still ending, and no other
                // thread runs generated code until it gives the role back (D12 and D23 of
                // `error-unwinding`).
                let role = prism_runtime::unwind::take_role();
                prism_runtime::start_with_tracking(arguments, check_allocations, track_objects);
                // No shadow frame and no protected call yet; checked runs verify what a raise
                // leaves (D11).
                prism_runtime::unwind::reset();
                if check_allocations {
                    prism_runtime::unwind::arm_checks();
                } else {
                    prism_runtime::unwind::disarm_checks();
                }
                // The stack grows down from about here: generated code raises "stack overflow"
                // before it reaches the end (D27).
                let top = 0u8;
                let top = std::hint::black_box(std::ptr::addr_of!(top)) as usize;
                prism_runtime::set_stack_limit(top, PROGRAM_STACK_SIZE);
                // `main` is called through the protected call, which gives the error that unwound
                // to it (D7 of `error-unwinding`).
                let mut arguments = [0u64; 8];
                // SAFETY: `address` is the compiled `main`, whose signature `find_main` checked:
                // no parameters, no result, the host's C calling convention.
                let error =
                    unsafe { prism_runtime::unwind::protected_call(address, &mut arguments) };
                // The program's entry is a boundary: an error that reached it is reported as
                // the run's end, its frames having released what they held, and the run ends
                // as one whose `main` returned, with status 101 unless the allocation check
                // fails (D11 of `error-returns`).
                let raised = error.is_error();
                if raised {
                    // SAFETY: `main` returned the word of a live error object.
                    unsafe {
                        prism_runtime::errors::report_uncaught(
                            error,
                            prism_runtime::errors::Boundary::Entry,
                        )
                    };
                }
                // The run ends with the limit still in force: the glue that drops the
                // top-level values and traces the leaked objects raises "stack overflow" like
                // any other, but no reload is applied to a run that is over.
                prism_runtime::end_interrupts();
                let status = match prism_runtime::finish() {
                    0 if raised => prism_runtime::PANIC_EXIT_STATUS,
                    status => status,
                };
                prism_runtime::clear_stack_limit();
                // The thread of the next run may start before this one has ended: the place
                // of the program thread and the program role are free from here.
                prism_runtime::pool::leave_program_thread();
                drop(role);
                on_return(status, raised);
                status
            })
            .map_err(|error| BackendError::new(format!("starting the program: {}", error)))?;
        Ok(RunningProgram { thread })
    }
}

/// The report the allocation check writes before its leak line when `main` returns: the
/// program's cells are released and undisposed compositions reported (`prism-compose`), then,
/// when no composition is live, the groups, slots, observation records and handlers still live
/// (`prism-compose`)
/// and the nodes (`prism-ui`), one line each.
pub fn finish_report() -> Option<String> {
    let lines: Vec<String> = [
        prism_compose::finish_report(),
        prism_compose::live_objects_report(),
        prism_ui::thread::live_nodes_report(),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod finish_tests {
    use super::*;

    /// execution: "A leaked group, cell and node are reported".
    #[test]
    fn a_leaked_group_cell_and_node_are_reported() {
        std::thread::spawn(|| {
            assert_eq!(finish_report(), None);
            prism_compose::test_support::leak_group();
            prism_compose::test_support::leak_record();
            prism_ui::test_support::leak_node();
            assert_eq!(
                finish_report().as_deref(),
                Some(
                    "allocation check: groups still live at exit: 1\n\
                     allocation check: observation records still live at exit: 1\n\
                     allocation check: nodes still live at exit: 1"
                )
            );
        })
        .join()
        .unwrap();
    }
}
