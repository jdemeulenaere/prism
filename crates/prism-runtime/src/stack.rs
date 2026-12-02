//! The stack limit that turns a stack overflow into a runtime error (D27 of `codegen-core`).
//!
//! Every generated function that calls another compares the stack pointer with
//! [`STACK_LIMIT`] when it is entered, and raises the runtime error "stack overflow" when the
//! pointer is below it. The limit sits [`STACK_RESERVE`] above the end of the program thread's
//! stack, which leaves room for the frame that detects the overflow and for reporting it, so the
//! guard page is never reached by a Prism frame and the program's output is flushed as for any
//! other runtime error. It is zero, which disables the check, outside a run. It stays while a
//! run ends ([`end_interrupts`]): the glue that drops the top-level values and the trace
//! entries the leak report calls recurse through boxes like any other glue.
//!
//! The same check makes every such function entry a reload point (D3 of `hot-reload`): to have
//! the program thread apply a pending reload, the watch session stores the interrupt sentinel
//! [`INTERRUPT`] into the limit, which every stack pointer is below, so the next entry takes the
//! check's cold path. That path calls [`prism_rt_stack_check_failed`], which restores the real
//! limit, applies the reload and lets the function continue, and reports an overflow only when
//! the stack really is below the real limit. This is Go's preemption trick (`stackguard0` set to
//! `stackPreempt`) applied to reloads, and costs nothing on the hot path.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The lowest stack address generated code may use, read by every function that calls another;
/// zero outside a run.
#[export_name = "prism_rt_stack_limit"]
pub static STACK_LIMIT: AtomicUsize = AtomicUsize::new(0);

/// The limit [`set_stack_limit`] computed, which [`STACK_LIMIT`] holds whenever it does not hold
/// the interrupt sentinel.
static REAL_LIMIT: AtomicUsize = AtomicUsize::new(0);

/// Whether the run is ending: `main` returned, and the limit only detects overflows from now
/// on ([`end_interrupts`]).
static ENDING: AtomicBool = AtomicBool::new(false);

/// The value of [`STACK_LIMIT`] that asks the program thread to apply a pending reload at its
/// next function entry: no stack pointer is at or above it, so every check takes its cold path.
pub const INTERRUPT: usize = usize::MAX;

/// The symbol under which generated code imports [`STACK_LIMIT`].
pub const STACK_LIMIT_SYMBOL: &str = "prism_rt_stack_limit";

/// The bytes left between the limit and the end of the stack, for the frame that detects an
/// overflow and the runtime's report of it.
pub const STACK_RESERVE: usize = 256 * 1024;

/// Sets the limit for a program whose thread has a stack of `stack_size` bytes, of which
/// `stack_top` is an address near the start (the highest address, since the stack grows down).
pub fn set_stack_limit(stack_top: usize, stack_size: usize) {
    let limit = stack_top.saturating_sub(stack_size.saturating_sub(STACK_RESERVE));
    ENDING.store(false, Ordering::SeqCst);
    LOWERED.store(false, Ordering::SeqCst);
    REAL_LIMIT.store(limit, Ordering::SeqCst);
    STACK_LIMIT.store(limit, Ordering::SeqCst);
    // Every entry counts while injection is armed.
    if INJECTING.load(Ordering::SeqCst) {
        STACK_LIMIT.store(INTERRUPT, Ordering::SeqCst);
    }
    // A reload or cycle check requested before the program thread got here must not lose its
    // interrupt.
    if crate::reload::has_pending_interrupt() || crate::object::has_pending_cycle_check() {
        interrupt();
    }
}

/// Whether a raised stack overflow is propagating: the limit is then lowered by half of
/// [`STACK_RESERVE`], so that the cleanup of the deepest frames can call glue and hooks (D17 of
/// `error-returns`).
static LOWERED: AtomicBool = AtomicBool::new(false);

/// How far the limit is lowered while a stack overflow propagates.
const LOWERED_BY: usize = STACK_RESERVE / 2;

/// Error injection (D19 of `error-returns`): whether it is armed, the entry that raises (0 to
/// only count), and the entries of bodies counted so far.
static INJECTING: AtomicBool = AtomicBool::new(false);
static INJECT_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static ENTRIES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What [`prism_rt_stack_check_failed`] answers when the function may go on.
pub const CONTINUE: u8 = 0;
/// What it answers when the function must raise "stack overflow".
pub const OVERFLOW: u8 = 1;
/// What it answers when the function must raise the injected error.
pub const INJECT: u8 = 2;

/// Arms error injection for the next run: the `at`-th entry into a body of the program, `main`
/// being the first, raises `injected error`, or with `at` 0 entries are only counted. The limit
/// then stays at the interrupt sentinel, so that every entry takes the check's cold path.
pub fn arm_injection(at: u64) {
    INJECT_AT.store(at, Ordering::SeqCst);
    ENTRIES.store(0, Ordering::SeqCst);
    INJECTING.store(true, Ordering::SeqCst);
}

/// The entries into bodies counted since injection was armed.
pub fn injected_entries() -> u64 {
    ENTRIES.load(Ordering::SeqCst)
}

/// Called where a boundary of the runtime took a raised error: the stack limit lowered while a
/// stack overflow propagated is restored (D17 of `error-returns`).
pub(crate) fn error_caught() {
    if LOWERED.swap(false, Ordering::SeqCst) {
        let lowered = REAL_LIMIT.load(Ordering::SeqCst);
        let real = lowered + LOWERED_BY;
        REAL_LIMIT.store(real, Ordering::SeqCst);
        let _ = STACK_LIMIT.compare_exchange(lowered, real, Ordering::SeqCst, Ordering::SeqCst);
    }
}

/// Disables the check, at the end of a run.
pub fn clear_stack_limit() {
    REAL_LIMIT.store(0, Ordering::SeqCst);
    STACK_LIMIT.store(0, Ordering::SeqCst);
    ENDING.store(false, Ordering::SeqCst);
    LOWERED.store(false, Ordering::SeqCst);
    INJECTING.store(false, Ordering::SeqCst);
}

/// Keeps the limit and stops reload interrupts, once `main` returned and while the run ends:
/// its top-level values are dropped by glue and its leaked objects traced by glue, which
/// recurse through boxes and must still raise "stack overflow" rather than run off the stack
/// (the `code-generation` requirement "Glue Checks the Stack"), but a reload requested now is
/// not for a run that is over. An interrupt raised just before is taken back; the request
/// stays pending for the next run, as when the limit is zero.
pub fn end_interrupts() {
    ENDING.store(true, Ordering::SeqCst);
    take_interrupt();
    // The run is over: entries are no longer counted.
    if INJECTING.swap(false, Ordering::SeqCst) {
        let _ = STACK_LIMIT.compare_exchange(
            INTERRUPT,
            REAL_LIMIT.load(Ordering::SeqCst),
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }
}

/// Asks the program thread to take the cold path of its next stack check, where it applies the
/// pending reload (D3 of `hot-reload`). Called by [`crate::reload::request`].
///
/// Only a run's real limit is replaced: outside a run the limit stays zero, and once `main`
/// returned while the run ends (its top-level values are dropped by glue, which checks the
/// stack too) it stays the real limit ([`end_interrupts`]), so a reload requested then is never
/// applied to a run that is over. A run that starts later raises the interrupt itself
/// ([`set_stack_limit`]).
pub fn interrupt() {
    let real = REAL_LIMIT.load(Ordering::SeqCst);
    if real != 0 && !ENDING.load(Ordering::SeqCst) {
        // Fails when the run ended or the interrupt is raised already, which is as wanted.
        let _ = STACK_LIMIT.compare_exchange(real, INTERRUPT, Ordering::SeqCst, Ordering::SeqCst);
    }
}

/// Restores the real limit if the limit holds the interrupt sentinel, returning whether it did.
/// The limit is restored before the pending reload is taken, so a request that arrives in
/// between either is taken now, leaving a harmless spurious interrupt, or sets the sentinel
/// again after the restore: no request is lost.
pub(crate) fn take_interrupt() -> bool {
    let real = REAL_LIMIT.load(Ordering::SeqCst);
    STACK_LIMIT
        .compare_exchange(INTERRUPT, real, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

/// The cold path of every stack check (the `code-generation` requirement "Stack Checks Are
/// Reload Points"), called with the stack pointer of the function being entered and whether
/// glue is entered. When the limit held the interrupt sentinel, restores the real limit and
/// applies the pending reload. Returns [`CONTINUE`] when the function may continue,
/// [`OVERFLOW`] when the stack pointer is below the real limit, so that the function raises
/// "stack overflow", and [`INJECT`] at the entry injection raises at (D19 of `error-returns`).
///
/// An overflow in a body lowers the limit while it propagates, and one below the lowered limit,
/// which only cleanup can reach, is fatal (D17 of `error-returns`).
#[no_mangle]
pub extern "C" fn prism_rt_stack_check_failed(stack_pointer: usize, glue: u8) -> u8 {
    if INJECTING.load(Ordering::SeqCst) {
        // The limit stays at the sentinel: every entry comes here, and a pending reload is
        // applied as at any reload point.
        if !ENDING.load(Ordering::SeqCst) && crate::reload::has_pending_interrupt() {
            crate::reload::apply_pending();
        }
        if glue == 0 && !ENDING.load(Ordering::SeqCst) && crate::object::has_pending_cycle_check() {
            crate::object::run_pending_cycle_check();
        }
        if glue == 0 {
            let entry = ENTRIES.fetch_add(1, Ordering::SeqCst) + 1;
            if entry == INJECT_AT.load(Ordering::SeqCst) {
                return INJECT;
            }
        }
    } else if take_interrupt() && !ENDING.load(Ordering::SeqCst) {
        // An interrupt that raced with the end of the run only restores the limit.
        crate::reload::apply_pending();
        if glue == 0 {
            crate::object::run_pending_cycle_check();
        }
        if crate::object::has_pending_cycle_check()
            && crate::object::tracking_objects()
            && stack_pointer >= REAL_LIMIT.load(Ordering::SeqCst)
        {
            // Either a glue entry arrived first, or `run_pending_cycle_check` deferred because
            // this thread is inside destruction (`DESTRUCTION.active`) or an active analysis
            // pass (`ANALYZING`): re-arm so the first safe body entry (`glue == 0`) runs it.
            interrupt();
        }
    }
    let limit = REAL_LIMIT.load(Ordering::SeqCst);
    if stack_pointer >= limit {
        return CONTINUE;
    }
    if glue == 0 {
        if LOWERED.swap(true, Ordering::SeqCst) {
            // Below the lowered limit: an overflow in the cleanup of an overflow.
            crate::panic::panic_without_location(crate::PanicKind::StackOverflow, "");
        }
        let lowered = limit.saturating_sub(LOWERED_BY);
        REAL_LIMIT.store(lowered, Ordering::SeqCst);
        let _ = STACK_LIMIT.compare_exchange(limit, lowered, Ordering::SeqCst, Ordering::SeqCst);
    }
    OVERFLOW
}

/// The failing path of a body's stack check (D24 of `error-unwinding`): what
/// [`prism_rt_stack_check_failed`] answers, and on an overflow or the injected error, the error
/// raised at the body's declaration, at `position` (the line above 32 bits of column) of the
/// file of `file`, the unit's one location record of its file. Returns only when the body may
/// go on.
///
/// # Safety
///
/// `file` must be a location record that outlives the program, as a unit's static data does.
/// The caller's frames must be generated code (D9).
#[no_mangle]
pub unsafe extern "C" fn prism_rt_stack_check_raise(
    stack_pointer: usize,
    file: *const prism_object::Location,
    position: u64,
) {
    let kind = match prism_rt_stack_check_failed(stack_pointer, 0) {
        CONTINUE => return,
        INJECT => crate::PanicKind::Injected,
        _ => crate::PanicKind::StackOverflow,
    };
    let error = declaration_error(kind, file, position);
    crate::unwind::raise(error)
}

/// The error `kind` located at `position` of `file`'s file, its location record interned once
/// per place and kept for the rest of the process: an error's creation site is a location
/// record that outlives it (D9 of `error-unwinding`).
#[inline(never)]
unsafe fn declaration_error(
    kind: crate::PanicKind,
    file: *const prism_object::Location,
    position: u64,
) -> crate::errors::ErrorWord {
    type Places = std::collections::HashMap<(usize, u64), usize>;
    static PLACES: std::sync::Mutex<Option<Places>> = std::sync::Mutex::new(None);
    let location = {
        let mut places = PLACES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *places
            .get_or_insert_with(Places::new)
            .entry((file as usize, position))
            .or_insert_with(|| {
                let record = Box::new(prism_object::Location {
                    file: (*file).file,
                    file_length: (*file).file_length,
                    line: (position >> 32) as u32,
                    column: position as u32,
                });
                Box::leak(record) as *const prism_object::Location as usize
            })
    };
    crate::errors::error(kind, "", location as *const prism_object::Location)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_leaves_the_reserve_above_the_end_of_the_stack() {
        let _lock = crate::test_lock();
        set_stack_limit(0x1000_0000, 8 * 1024 * 1024);
        assert_eq!(
            STACK_LIMIT.load(Ordering::Relaxed),
            0x1000_0000 - 8 * 1024 * 1024 + STACK_RESERVE
        );
        clear_stack_limit();
        assert_eq!(STACK_LIMIT.load(Ordering::Relaxed), 0);
    }

    /// A reload requested outside a run, or after `main` returned, leaves the limit alone; a run
    /// that starts afterwards raises the interrupt itself.
    #[test]
    fn a_request_outside_a_run_waits_for_the_next_run() {
        let _lock = crate::test_lock();
        clear_stack_limit();
        crate::reload::request(crate::reload::PendingReload::new(Default::default));
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), 0);
        set_stack_limit(0x1000_0000, 8 * 1024 * 1024);
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), INTERRUPT);
        let real = REAL_LIMIT.load(Ordering::SeqCst);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 0), 0);
        assert!(crate::reload::withdraw().is_none(), "the run applied it");
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), real);
        clear_stack_limit();
    }

    /// While a run ends the limit still detects an overflow, and a request neither interrupts
    /// nor is applied: it waits for the next run.
    #[test]
    fn a_run_that_ends_keeps_its_limit_and_takes_no_interrupt() {
        let _lock = crate::test_lock();
        set_stack_limit(0x1000_0000, 8 * 1024 * 1024);
        let real = STACK_LIMIT.load(Ordering::SeqCst);
        // An interrupt raised just before `main` returned is taken back.
        crate::reload::request(crate::reload::PendingReload::new(Default::default));
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), INTERRUPT);
        end_interrupts();
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), real);
        // A request while the run ends leaves the limit alone.
        crate::reload::request(crate::reload::PendingReload::new(Default::default));
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), real);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 0), 0);
        assert_eq!(
            prism_rt_stack_check_failed(real - 64, 1),
            1,
            "an overflow is one"
        );
        // One that raced with the end of the run restores the limit and applies nothing.
        STACK_LIMIT.store(INTERRUPT, Ordering::SeqCst);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 0), 0);
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), real);
        assert!(
            crate::reload::is_requested(),
            "the request is still pending"
        );
        clear_stack_limit();
        // The next run raises the interrupt itself and applies the reload.
        set_stack_limit(0x1000_0000, 8 * 1024 * 1024);
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), INTERRUPT);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 0), 0);
        assert!(crate::reload::withdraw().is_none(), "the run applied it");
        clear_stack_limit();
    }

    /// An interrupt with no pending reload lets the function continue and restores the limit;
    /// a real overflow is still one.
    #[test]
    fn an_interrupt_without_a_reload_continues_and_restores_the_limit() {
        let _lock = crate::test_lock();
        set_stack_limit(0x1000_0000, 8 * 1024 * 1024);
        let real = STACK_LIMIT.load(Ordering::SeqCst);
        interrupt();
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), INTERRUPT);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 0), 0);
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), real);
        // As glue sees it: an overflow raised by a body lowers the limit (below).
        assert_eq!(prism_rt_stack_check_failed(real - 64, 1), 1);
        interrupt();
        assert_eq!(prism_rt_stack_check_failed(real - 64, 1), 1);
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), real);
        clear_stack_limit();
    }

    /// An overflow lowers the limit while it propagates, so that the cleanup of the deepest
    /// frames runs, and the boundary that takes it restores the limit (D17 of `error-returns`).
    #[test]
    fn an_overflow_lowers_the_limit_until_a_boundary_takes_it() {
        let _lock = crate::test_lock();
        set_stack_limit(0x1000_0000, 8 * 1024 * 1024);
        let real = STACK_LIMIT.load(Ordering::SeqCst);
        assert_eq!(prism_rt_stack_check_failed(real - 64, 0), OVERFLOW);
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), real - LOWERED_BY);
        // The cleanup's frames run between the two limits.
        assert_eq!(prism_rt_stack_check_failed(real - 64, 0), CONTINUE);
        error_caught();
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), real);
        // The next deep recursion raises again.
        assert_eq!(prism_rt_stack_check_failed(real - 64, 0), OVERFLOW);
        error_caught();
        clear_stack_limit();
    }

    /// Injection counts the entries of bodies, not of glue, and answers [`INJECT`] at the one
    /// it was armed for (D19 of `error-returns`).
    #[test]
    fn injection_counts_the_entries_of_bodies() {
        let _lock = crate::test_lock();
        arm_injection(3);
        set_stack_limit(0x1000_0000, 8 * 1024 * 1024);
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), INTERRUPT);
        let real = REAL_LIMIT.load(Ordering::SeqCst);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 0), CONTINUE);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 1), CONTINUE);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 0), CONTINUE);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 0), INJECT);
        assert_eq!(prism_rt_stack_check_failed(real + 64, 0), CONTINUE);
        assert_eq!(injected_entries(), 4);
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), INTERRUPT);
        end_interrupts();
        assert_eq!(STACK_LIMIT.load(Ordering::SeqCst), real);
        clear_stack_limit();
    }
}
