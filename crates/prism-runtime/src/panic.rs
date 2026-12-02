//! Runtime errors (D12 of `codegen-core`) and the arithmetic that needs a runtime call (D11).
//!
//! A runtime error flushes the program's output, writes `panic: <message>` and
//! `  at <file>:<line>:<column>` to stderr and exits the process with status
//! [`PANIC_EXIT_STATUS`]. It does not unwind: no drop runs and nothing can catch it.
//!
//! Under a watch session ([`set_watch_mode`], D13 of `hot-reload`), it stops the program's thread
//! instead of the process: it reports the error the same way, tells the session, and parks the
//! thread forever, so no further code of the program runs and no drop runs.

use crate::output::flush;
use std::io::Write;
use std::sync::{Arc, Mutex};

/// What a watch session is told when the program stops, with the status the process would have
/// exited with, and whether the program ended itself with `exitProcess` (D10 of
/// `standard-library`) rather than with a runtime error or a failed allocation check.
pub type StopHandler = Arc<dyn Fn(i32, bool) + Send + Sync>;

static WATCH_MODE: Mutex<Option<StopHandler>> = Mutex::new(None);

/// Under `Some(on_stop)`, a runtime error, or a failed allocation check, stops the program's
/// thread instead of ending the process: after reporting, it calls `on_stop` with the exit
/// status and parks the thread forever. `None` restores ending the process.
pub fn set_watch_mode(on_stop: Option<StopHandler>) {
    *WATCH_MODE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = on_stop;
}

/// Ends the program with `status` once its error is reported: the process, or under watch mode
/// the program's thread. No runtime lock is held here: the output and stderr locks are released
/// after each write.
pub(crate) fn stop(status: i32) -> ! {
    stop_program(status, false)
}

/// Ends the program with `status`, as [`stop`] does, telling a watch session whether the
/// program `exited` by itself.
pub(crate) fn stop_program(status: i32, exited: bool) -> ! {
    let handler = WATCH_MODE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    match handler {
        Some(on_stop) => {
            crate::stack::clear_stack_limit();
            // Reset any UI frame-loop reload policy before telling the session so a restarted
            // non-UI run (or non-UI setup before `runApp`) never inherits `AtReloadPoints`, a
            // stale UI waker, or disabled live-object doubling.
            crate::reload::reset_policy();
            if exited
                && !crate::object::is_destruction_active()
                && crate::object::is_current_thread_owner()
            {
                if crate::allocation::is_tracking_objects() {
                    if let Some(cycles) = crate::object::report_new_cycles() {
                        crate::object::write_cycle_report(&cycles);
                    }
                }
                crate::object::end_object_run();
            } else {
                // Fatal error, layout restart, or `exitProcess` from inside a drop hook: never
                // trace half-initialized or queued-for-destruction objects, and clear the
                // registry so no post-stop `cycles` command can dereference corrupted counts.
                crate::object::clear_tracked_objects();
            }
            // The session may start the next run as soon as it is told: the place of the
            // program thread is free before that.
            crate::pool::leave_program_thread();
            // Nor does it run generated code again: the program role goes to the next run's
            // thread, with the heads this run left cleared (D23 of `error-unwinding`).
            crate::unwind::abandon_role();
            on_stop(status, exited);
            // This thread never runs again: the free memory of its cache serves the next run
            // (D4 of `pool-allocator`).
            crate::pool::release_thread_cache();
            loop {
                std::thread::park();
            }
        }
        None => std::process::exit(status),
    }
}

/// The exit status of a program that ended with a runtime error, distinct from `1` (the program
/// did not compile) and from signal statuses.
pub const PANIC_EXIT_STATUS: i32 = 101;

/// What went wrong, passed by generated code as a `u32`.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanicKind {
    // 0 was `IntegerOverflow`, removed by `numeric-tower`: integer arithmetic wraps.
    /// `/` or `%` of an integer by zero.
    DivisionByZero = 1,
    /// A top-level value read while its own initializer runs; the detail is its name.
    ValueReadDuringInitialization = 2,
    /// Code the compiler proved unreachable was reached.
    Unreachable = 3,
    /// A call through a slot of the function table that no function fills.
    UnlinkedFunction = 4,
    /// A call entered a function with the stack pointer below the stack limit.
    StackOverflow = 5,
    /// An allocation the system cannot satisfy, or a size no allocation can have. Reported
    /// without a location, since it can happen deep in the runtime (D17 of
    /// `runtime-strings-and-drops`).
    OutOfMemory = 6,
    /// `s[i]` outside `0..<s.length`; the detail is `<i> out of range for length <n>`.
    StringIndexOutOfRange = 7,
    // 8 was `ListIndexOutOfRange` and 9 `EmptyList`, errors of the built-in list type
    // removed by `kotlin-collections` (replaced by `IndexOutOfBounds` and `NoSuchElement`).
    /// A misuse of the composition protocol: a stale handle, a composer outside its pass, an
    /// unbalanced group, or a composition operation during a pass; the detail says which (D12
    /// of `compose-runtime`). Reported without a location, since an entry point has none.
    CompositionMisuse = 10,
    // 11 was `StaleStateHandle` and 12 `StateBorrowed`, errors of the state cells removed by
    // `library-state`, whose states are library values: a conflicting access to a state's value
    // is `FieldAccessedWhileBorrowed`.
    /// A write of a state, `update` or a change of a state list while a pass runs (D11 of
    /// `state-handles`), raised by the state library at its caller (D6 of `library-state`).
    StateWrittenDuringComposition = 13,
    /// `mutableStateOf` or `mutableStateListOf` while a pass runs, outside `remember` and
    /// top-level initializers (D11 of `state-handles`, D6 of `library-state`).
    StateCreatedDuringComposition = 14,
    /// A misuse of the UI toolkit; the detail says which (D17 of `ui-toolkit`). Reported
    /// without a location, since an entry point has none.
    UiMisuse = 15,
    /// A headless run's event script that cannot go on; the detail is `<line>: <what>` (D16
    /// of `ui-toolkit`). Reported without a location.
    EventScriptFailed = 16,
    /// The window system cannot do what an app needs: open a window, or write a screenshot;
    /// the detail says which and why (D16 of `desktop-window`). Reported without a location,
    /// since it is the environment's failure, not an expression's.
    DisplayFailed = 17,
    /// A top-level value read after the allocation check dropped it, by a drop hook that runs
    /// while the check drops top-level values; the detail is its name (D13 of
    /// `drop-and-clone-hooks`).
    TopLevelValueDropped = 18,
    // 19 was `StaleHandler`, the call of a released attached value, removed with `attached` by
    // `composable-arguments-outlive`.
    /// A write or borrow of a guarded field, or of a place reached through one, whose memory
    /// another borrow's access holds, one of the two exclusively (D3 of
    /// `mutable-fields-through-references`). Reported at the access that failed.
    FieldAccessedWhileBorrowed = 20,
    /// A cast `e as T` of a word that does not hold a `T`; the detail is `<found> cannot be
    /// cast to <type>` (D7 of `uniform-words`). Reported at the cast. It becomes Kotlin's
    /// `ClassCastException` when errors become exceptions.
    ClassCast = 21,
    /// A read of a property of an object under construction before its initialization, of a
    /// type whose zero bytes are no value; the detail is `'<name>' of <class> was read before
    /// it was initialized` (D13 of `classes`). Reported at the read. It becomes Kotlin's
    /// `UninitializedPropertyAccessException` when errors become exceptions.
    UninitializedProperty = 22,
    /// The error `prism run --inject-error` raises at a function's entry (D19 of
    /// `error-returns`). Reported at the function's declaration.
    Injected = 23,
    /// A `substring` range outside `0..length` or whose start is after its end; the detail is
    /// `<start>..<end> out of range for length <n>` (D17 of `strings-as-objects`). Kotlin's
    /// `StringIndexOutOfBoundsException`.
    StringRangeOutOfRange = 24,
    /// An argument a function does not accept; the detail is the message (`repeat count -1 is
    /// less than zero`). Kotlin's `IllegalArgumentException`.
    IllegalArgument = 25,
    /// `toInt()` or `toDouble()` of a text that is no number; the detail is the text. Kotlin's
    /// `NumberFormatException`.
    NumberFormat = 26,
    /// `first()` or `last()` of an empty string or collection, an iterator past its end, a
    /// missing key of `getValue`; the detail is the message. Kotlin's `NoSuchElementException`,
    /// whose name the report prints (D10 of `kotlin-collections`).
    NoSuchElement = 27,
    /// An index outside a collection or an array; the detail is `Index <i> out of bounds for
    /// length <n>`. Kotlin's `IndexOutOfBoundsException` (D10 of `kotlin-collections`).
    IndexOutOfBounds = 28,
    /// A collection changed structurally while an iterator or a loop walked it, or while a
    /// key's `equals` or `hashCode` ran; no detail. Kotlin's `ConcurrentModificationException`
    /// (D10 of `kotlin-collections`).
    ConcurrentModification = 29,
    /// An operation a collection does not support, as adding to a map's `keys`; the detail is
    /// the message. Kotlin's `UnsupportedOperationException` (`kotlin-collections`).
    UnsupportedOperation = 30,
    /// An operation called in a state that does not allow it, as an iterator's `remove()`
    /// before `next()`; the detail is the message. Kotlin's `IllegalStateException`
    /// (`kotlin-collections`).
    IllegalState = 31,
    /// An exhaustive `when` without `else` whose subject matched no branch, possible only for
    /// an object of a class a reload changed; no detail. Kotlin's
    /// `NoWhenBranchMatchedException` (D12 of `data-enum-sealed`).
    NoWhenBranchMatched = 32,
    /// A panic in a Rust function a program called, caught by its shim (D12 and D17 of
    /// `rust-packages`); the detail is the panic's message. Reported at the Prism call. It
    /// becomes the exception class `RustPanicException` with `rust-data-and-errors`.
    RustPanic = 33,
    /// A null value where a non-null type is required (e.g. `null as T` or unboxing a null word
    /// into a non-null type). Kotlin's `NullPointerException` (D5 of `exceptions-surface`).
    NullPointer = 34,
}

impl PanicKind {
    /// Every kind, in code order.
    pub const ALL: [PanicKind; 29] = [
        PanicKind::DivisionByZero,
        PanicKind::ValueReadDuringInitialization,
        PanicKind::Unreachable,
        PanicKind::UnlinkedFunction,
        PanicKind::StackOverflow,
        PanicKind::OutOfMemory,
        PanicKind::StringIndexOutOfRange,
        PanicKind::CompositionMisuse,
        PanicKind::StateWrittenDuringComposition,
        PanicKind::StateCreatedDuringComposition,
        PanicKind::UiMisuse,
        PanicKind::EventScriptFailed,
        PanicKind::DisplayFailed,
        PanicKind::TopLevelValueDropped,
        PanicKind::FieldAccessedWhileBorrowed,
        PanicKind::ClassCast,
        PanicKind::UninitializedProperty,
        PanicKind::Injected,
        PanicKind::StringRangeOutOfRange,
        PanicKind::IllegalArgument,
        PanicKind::NumberFormat,
        PanicKind::NoSuchElement,
        PanicKind::IndexOutOfBounds,
        PanicKind::ConcurrentModification,
        PanicKind::UnsupportedOperation,
        PanicKind::IllegalState,
        PanicKind::NoWhenBranchMatched,
        PanicKind::RustPanic,
        PanicKind::NullPointer,
    ];

    /// The kind with code `code`.
    pub fn from_code(code: u32) -> Option<PanicKind> {
        PanicKind::ALL.into_iter().find(|kind| *kind as u32 == code)
    }
}

/// The message of a runtime error of `kind` with `detail`. Catchable kinds take Kotlin's
/// `<Class>: <message>` (or `<Class>` when empty) form (D5 of `exceptions-surface`); fatal kinds
/// keep their text written after `panic: `.
pub fn panic_message(kind: PanicKind, detail: &str) -> String {
    match kind {
        PanicKind::DivisionByZero => "ArithmeticException: / by zero".to_string(),
        PanicKind::NullPointer if detail.is_empty() => "NullPointerException".to_string(),
        PanicKind::NullPointer => format!("NullPointerException: {}", detail),
        // An object's instance is the hidden value `Outer$Inner$object` (D10 of
        // `data-enum-sealed`), named as the object.
        PanicKind::ValueReadDuringInitialization => match detail.strip_suffix("$object") {
            Some(object) => format!(
                "IllegalStateException: object '{}' read during its own initialization",
                object.replace('$', ".")
            ),
            None => format!(
                "IllegalStateException: top-level value '{}' read during its own initialization",
                detail
            ),
        },

        PanicKind::Unreachable => "internal error: entered unreachable code".to_string(),
        PanicKind::UnlinkedFunction => {
            "internal error: called a function that is not linked".to_string()
        }
        PanicKind::StackOverflow => "stack overflow".to_string(),
        PanicKind::OutOfMemory => "out of memory".to_string(),
        PanicKind::StringIndexOutOfRange => format!("IndexOutOfBoundsException: {}", detail),
        PanicKind::CompositionMisuse => format!("composition misuse: {}", detail),
        PanicKind::StateWrittenDuringComposition => {
            "IllegalStateException: state written during composition".to_string()
        }
        PanicKind::StateCreatedDuringComposition => {
            "IllegalStateException: state created during composition outside remember".to_string()
        }
        PanicKind::UiMisuse => format!("ui misuse: {}", detail),
        PanicKind::EventScriptFailed => format!("event script line {}", detail),
        PanicKind::DisplayFailed => format!("display error: {}", detail),
        PanicKind::TopLevelValueDropped => format!(
            "top-level value '{}' read after the allocation check dropped it",
            detail
        ),
        PanicKind::FieldAccessedWhileBorrowed => {
            "IllegalStateException: field accessed while borrowed".to_string()
        }
        PanicKind::ClassCast if detail.is_empty() => "ClassCastException".to_string(),
        PanicKind::ClassCast => format!("ClassCastException: {}", detail),
        PanicKind::UninitializedProperty if detail.is_empty() => {
            "UninitializedPropertyAccessException".to_string()
        }
        PanicKind::UninitializedProperty => {
            format!("UninitializedPropertyAccessException: {}", detail)
        }
        PanicKind::Injected => "RuntimeException: injected error".to_string(),
        PanicKind::StringRangeOutOfRange => format!("IndexOutOfBoundsException: {}", detail),
        PanicKind::IllegalArgument if detail.is_empty() => "IllegalArgumentException".to_string(),
        PanicKind::IllegalArgument => format!("IllegalArgumentException: {}", detail),
        PanicKind::NumberFormat => {
            format!("NumberFormatException: For input string: \"{}\"", detail)
        }
        PanicKind::NoSuchElement if detail.is_empty() => "NoSuchElementException".to_string(),
        PanicKind::NoSuchElement => format!("NoSuchElementException: {}", detail),
        PanicKind::IndexOutOfBounds if detail.is_empty() => "IndexOutOfBoundsException".to_string(),
        PanicKind::IndexOutOfBounds => format!("IndexOutOfBoundsException: {}", detail),
        PanicKind::ConcurrentModification => "ConcurrentModificationException".to_string(),
        PanicKind::UnsupportedOperation if detail.is_empty() => {
            "UnsupportedOperationException".to_string()
        }
        PanicKind::UnsupportedOperation => format!("UnsupportedOperationException: {}", detail),
        PanicKind::IllegalState if detail.is_empty() => "IllegalStateException".to_string(),
        PanicKind::IllegalState => format!("IllegalStateException: {}", detail),
        PanicKind::NoWhenBranchMatched => "NoWhenBranchMatchedException".to_string(),
        PanicKind::RustPanic if detail.is_empty() => "RustPanicException".to_string(),
        PanicKind::RustPanic => format!("RustPanicException: {}", detail),
    }
}

/// Reads `length` bytes at `pointer` as text.
///
/// # Safety
///
/// `pointer` must point at `length` readable bytes, or `length` must be zero.
pub(crate) unsafe fn text<'a>(pointer: *const u8, length: usize) -> std::borrow::Cow<'a, str> {
    if length == 0 || pointer.is_null() {
        return std::borrow::Cow::Borrowed("");
    }
    String::from_utf8_lossy(std::slice::from_raw_parts(pointer, length))
}

/// Reports a runtime error and ends the process. Called by generated code from cold blocks,
/// with the error's location as immediates and its file and detail as read-only data of the
/// file's code unit.
///
/// # Safety
///
/// `detail` and `file` must point at `detail_length` and `file_length` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_panic(
    kind: u32,
    detail: *const u8,
    detail_length: usize,
    file: *const u8,
    file_length: usize,
    line: u32,
    column: u32,
) -> ! {
    let detail = text(detail, detail_length);
    let file = text(file, file_length);
    let message = match PanicKind::from_code(kind) {
        Some(kind) => panic_message(kind, &detail),
        None => format!("internal error: unknown runtime error {}", kind),
    };
    report_at(&message, &file, line, column)
}

/// Reports the runtime error `kind` with `detail` at `file:line:column` and ends the process,
/// for runtime crates that receive their caller's location.
pub fn panic_at_location(kind: PanicKind, detail: &str, file: &str, line: u32, column: u32) -> ! {
    panic_at(kind, detail, file, line, column)
}

/// The location of a call of a function annotated `@TrackCaller` (D6 of `library-state`): a
/// static record of the calling unit, whose address generated code passes as the call's
/// hidden last argument. It is the layout crate's location record, which also says where an
/// object was created (D3 and D5 of `object-headers`).
pub use prism_object::Location as CallerLocation;

/// Reports the runtime error `kind` with `detail` at `file:line:column` and ends the process:
/// what runtime functions that receive their caller's location raise.
pub(crate) fn panic_at(kind: PanicKind, detail: &str, file: &str, line: u32, column: u32) -> ! {
    report_at(&panic_message(kind, detail), file, line, column)
}

fn report_at(message: &str, file: &str, line: u32, column: u32) -> ! {
    report(&format!(
        "panic: {}\n  at {}:{}:{}\n",
        message, file, line, column
    ))
}

/// Reports the runtime error `kind` with `detail` without a location line and ends the process:
/// "out of memory", which can happen inside the runtime, far from any expression, and
/// "composition misuse", raised by entry points that have no caller location.
pub fn panic_without_location(kind: PanicKind, detail: &str) -> ! {
    report(&format!("panic: {}\n", panic_message(kind, detail)))
}

/// Reports the runtime error of code `kind` without a location line and ends the process.
/// Called by generated code that has no location to report: drop, clone and equality glue,
/// which raise "stack overflow" when they recurse deeper than the stack allows (D14 of
/// `heap-boxes`).
#[no_mangle]
pub extern "C" fn prism_rt_panic_without_location(kind: u32) -> ! {
    match PanicKind::from_code(kind) {
        Some(kind) => panic_without_location(kind, ""),
        None => report(&format!(
            "panic: internal error: unknown runtime error {}\n",
            kind
        )),
    }
}

/// What a slot of the function table holds until a function fills it. In a program that
/// checked, no call reaches it; it ends the program with a runtime error rather than jumping to
/// an invalid address. It is called with whatever arguments the call site passes, which it
/// ignores.
#[no_mangle]
pub extern "C" fn prism_rt_unlinked_function() -> ! {
    report(&format!(
        "panic: {}\n",
        panic_message(PanicKind::UnlinkedFunction, "")
    ))
}

/// Flushes the program's output, writes `text` to stderr and ends the program with
/// [`PANIC_EXIT_STATUS`] and no cleanup: a fatal error (D6 of `error-returns`).
pub(crate) fn report_fatal(text: &str) -> ! {
    report(text)
}

/// Flushes the program's output, writes `report` to stderr and exits with
/// [`PANIC_EXIT_STATUS`].
fn report(report: &str) -> ! {
    flush();
    {
        let mut stderr = std::io::stderr().lock();
        let _ = stderr.write_all(report.as_bytes());
        let _ = stderr.flush();
    }
    stop(PANIC_EXIT_STATUS)
}

/// `%` of two `Double`s: the remainder of truncated division, with the sign of the dividend
/// (C's `fmod`), which Cranelift has no instruction for (D11).
#[no_mangle]
pub extern "C" fn prism_rt_double_remainder(dividend: f64, divisor: f64) -> f64 {
    dividend % divisor
}

/// `%` of two `Float`s, as [`prism_rt_double_remainder`] for `Double`s.
#[no_mangle]
pub extern "C" fn prism_rt_float_remainder(dividend: f32, divisor: f32) -> f32 {
    dividend % divisor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_of_every_kind() {
        let cases = [
            (PanicKind::DivisionByZero, "", "ArithmeticException: / by zero"),
            (
                PanicKind::ValueReadDuringInitialization,
                "A",
                "IllegalStateException: top-level value 'A' read during its own initialization",
            ),
            (
                PanicKind::Unreachable,
                "",
                "internal error: entered unreachable code",
            ),
            (
                PanicKind::UnlinkedFunction,
                "",
                "internal error: called a function that is not linked",
            ),
            (PanicKind::StackOverflow, "", "stack overflow"),
            (PanicKind::OutOfMemory, "", "out of memory"),
            (
                PanicKind::StringIndexOutOfRange,
                "Index 3 out of bounds for length 3",
                "IndexOutOfBoundsException: Index 3 out of bounds for length 3",
            ),
            (
                PanicKind::CompositionMisuse,
                "group left open",
                "composition misuse: group left open",
            ),
            (
                PanicKind::StateWrittenDuringComposition,
                "",
                "IllegalStateException: state written during composition",
            ),
            (
                PanicKind::StateCreatedDuringComposition,
                "",
                "IllegalStateException: state created during composition outside remember",
            ),
            (
                PanicKind::UiMisuse,
                "stale node handle",
                "ui misuse: stale node handle",
            ),
            (
                PanicKind::EventScriptFailed,
                "1: no text field is focused",
                "event script line 1: no text field is focused",
            ),
            (
                PanicKind::DisplayFailed,
                "cannot open a window (no display)",
                "display error: cannot open a window (no display)",
            ),
            (
                PanicKind::TopLevelValueDropped,
                "A",
                "top-level value 'A' read after the allocation check dropped it",
            ),
            (
                PanicKind::FieldAccessedWhileBorrowed,
                "",
                "IllegalStateException: field accessed while borrowed",
            ),
            (
                PanicKind::ClassCast,
                "Char cannot be cast to Double",
                "ClassCastException: Char cannot be cast to Double",
            ),
            (
                PanicKind::UninitializedProperty,
                "'text' of main::Greeting was read before it was initialized",
                "UninitializedPropertyAccessException: 'text' of main::Greeting was read before it was initialized",
            ),
            (PanicKind::Injected, "", "RuntimeException: injected error"),
            (
                PanicKind::StringRangeOutOfRange,
                "Range 2..5 out of bounds for length 3",
                "IndexOutOfBoundsException: Range 2..5 out of bounds for length 3",
            ),
            (
                PanicKind::IllegalArgument,
                "repeat count -1 is less than zero",
                "IllegalArgumentException: repeat count -1 is less than zero",
            ),
            (
                PanicKind::NumberFormat,
                "x",
                "NumberFormatException: For input string: \"x\"",
            ),
            (
                PanicKind::NoSuchElement,
                "List is empty.",
                "NoSuchElementException: List is empty.",
            ),
            (
                PanicKind::IndexOutOfBounds,
                "Index 3 out of bounds for length 1",
                "IndexOutOfBoundsException: Index 3 out of bounds for length 1",
            ),
            (
                PanicKind::ConcurrentModification,
                "",
                "ConcurrentModificationException",
            ),
            (
                PanicKind::UnsupportedOperation,
                "",
                "UnsupportedOperationException",
            ),
            (
                PanicKind::IllegalState,
                "remove() before next()",
                "IllegalStateException: remove() before next()",
            ),
            (
                PanicKind::NoWhenBranchMatched,
                "",
                "NoWhenBranchMatchedException",
            ),
            (
                PanicKind::RustPanic,
                "no such user",
                "RustPanicException: no such user",
            ),
            (
                PanicKind::NullPointer,
                "null cannot be cast to non-null type Char",
                "NullPointerException: null cannot be cast to non-null type Char",
            ),
        ];

        assert_eq!(
            panic_message(PanicKind::NoSuchElement, ""),
            "NoSuchElementException"
        );
        assert_eq!(
            panic_message(PanicKind::NullPointer, ""),
            "NullPointerException"
        );
        assert_eq!(cases.len(), PanicKind::ALL.len());
        for (kind, detail, message) in cases {
            assert_eq!(panic_message(kind, detail), message);
            assert_eq!(PanicKind::from_code(kind as u32), Some(kind));
        }
        assert_eq!(PanicKind::from_code(99), None);
    }

    /// A display error ends the process with status 101 and its message, without a location
    /// line, after the program's output (D16 of `desktop-window`); in a child process, since it
    /// exits.
    #[test]
    fn a_display_error_ends_the_process() {
        const VARIABLE: &str = "PRISM_RUNTIME_DISPLAY_ERROR_CHILD";
        if std::env::var_os(VARIABLE).is_some() {
            crate::output::append(b"before\n");
            panic_without_location(
                PanicKind::DisplayFailed,
                "cannot open a window (no display)",
            );
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "panic::tests::a_display_error_ends_the_process",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(VARIABLE, "1")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(PANIC_EXIT_STATUS));
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("before\n"),
            "the output is flushed first"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .ends_with("panic: display error: cannot open a window (no display)\n"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// Under watch mode a runtime error parks the program's thread and tells the session,
    /// instead of ending the process.
    #[test]
    fn a_runtime_error_under_watch_mode_parks_the_thread() {
        let _lock = crate::test_lock();
        // The test before this one under the lock may have left the allocation check on (a
        // run that was started with it and finished): a block freed under the check waits
        // in the quarantine instead of going back to the pool, which is what this test
        // reads.
        crate::allocation::start_tracking(false);
        let (sender, receiver) = std::sync::mpsc::channel();
        let sender = Mutex::new(sender);
        set_watch_mode(Some(Arc::new(move |status, _| {
            let _ = sender.lock().unwrap().send(status);
        })));
        let (block_sender, block_receiver) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            // A block the thread frees before its error, in a class nothing else here uses.
            let block = crate::prism_rt_allocate(900, 8);
            // SAFETY: allocated above with this size and alignment.
            unsafe { crate::prism_rt_free(block, 900, 8) };
            block_sender.send(block as usize).unwrap();
            panic_without_location(PanicKind::DivisionByZero, "");
        });
        let status = receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the session is told");
        assert_eq!(status, PANIC_EXIT_STATUS);
        set_watch_mode(None);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(!thread.is_finished(), "the thread stays parked");
        // The parked thread gave its free memory to the shared pool (D4 of `pool-allocator`):
        // the next thread to allocate in that class gets the block.
        let freed = block_receiver.recv().unwrap();
        let block = crate::prism_rt_allocate(900, 8);
        assert_eq!(block as usize, freed);
        // SAFETY: allocated above with this size and alignment.
        unsafe { crate::prism_rt_free(block, 900, 8) };
    }

    /// Findings 1 & 4: `stop_program` under watch mode resets `reload::POLICY` back to
    /// `AtNextCall`, reports cycles and marks the run quiescent on `exitProcess`, and clears
    /// tracked objects without tracing if `exitProcess` is called from inside a drop hook.
    #[test]
    fn watch_stop_program_resets_policy_and_handles_exit_quiescence() {
        let _lock = crate::test_lock();
        fn dummy_wake() {}

        // 1. Normal `exitProcess(0)` while `AtReloadPoints` was active: resets policy, runs
        //    exit cycle pass, and leaves `is_object_run_quiescent() == true` so a post-exit
        //    `report_new_cycles()` on the session thread executes cleanly.
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        set_watch_mode(Some(Arc::new(move |status, exited| {
            let _ = tx.lock().unwrap().send((status, exited));
        })));
        let _parked1 = std::thread::spawn(|| {
            crate::output::start_with_tracking(Vec::new(), false, true);
            crate::reload::defer_to_reload_points(dummy_wake);
            assert!(crate::reload::is_at_reload_points());
            crate::prism_rt_exit(0);
        });
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap(),
            (0, true)
        );
        assert_eq!(
            crate::reload::reload_policy(),
            crate::reload::ReloadPolicy::AtNextCall,
            "stop_program must restore AtNextCall"
        );
        assert!(!crate::reload::is_at_reload_points());
        assert!(
            crate::object::is_object_run_quiescent(),
            "exitProcess must mark object run quiescent"
        );
        let passes_at_exit = crate::object::cycle_pass_count();
        assert_eq!(passes_at_exit, 1, "exitProcess must run one exit pass");
        assert_eq!(crate::object::report_new_cycles(), None);
        assert_eq!(
            crate::object::cycle_pass_count(),
            2,
            "post-exit on-demand pass on watcher thread must run cleanly"
        );

        // 2. `exitProcess(0)` called from inside a drop hook (`DESTRUCTION.active == true`):
        //    must NOT trace queued dead objects and must clear tracked objects cleanly.
        static DROP_SITE: prism_object::Location =
            prism_object::Location::new("drop_exit.prism", 1, 1);
        unsafe extern "C" fn exit_in_drop(_value: *mut u8) {
            crate::prism_rt_exit(0);
        }
        static EXIT_DESC: prism_object::TypeDescriptor = prism_object::TypeDescriptor {
            drop: Some(exit_in_drop),
            ..prism_object::TypeDescriptor::new("test::ExitInDrop", 8, 8, [99; 32])
        };

        let (tx2, rx2) = std::sync::mpsc::channel();
        let tx2 = Mutex::new(tx2);
        set_watch_mode(Some(Arc::new(move |status, exited| {
            let _ = tx2.lock().unwrap().send((status, exited));
        })));
        let _parked2 = std::thread::spawn(|| {
            crate::output::start_with_tracking(Vec::new(), false, true);
            unsafe {
                let obj = crate::prism_rt_object_allocate_zeroed(&EXIT_DESC, &DROP_SITE);
                crate::prism_rt_object_release(obj);
            }
        });
        assert_eq!(
            rx2.recv_timeout(std::time::Duration::from_secs(10))
                .unwrap(),
            (0, true)
        );
        assert!(crate::object::is_object_run_quiescent());
        assert_eq!(
            crate::object::cycle_pass_count(),
            0,
            "must NOT trace objects when exitProcess runs inside DESTRUCTION.active"
        );
        assert_eq!(crate::object::report_new_cycles(), None);
        set_watch_mode(None);
        crate::allocation::start_tracking(false);
    }

    #[test]
    fn double_remainder_truncates() {
        assert_eq!(prism_rt_double_remainder(-7.5, 2.0), -1.5);
        assert_eq!(prism_rt_double_remainder(7.5, -2.0), 1.5);
        assert_eq!(prism_rt_double_remainder(6.0, 3.0), 0.0);
        assert!(prism_rt_double_remainder(1.0, 0.0).is_nan());
        assert!(prism_rt_double_remainder(f64::INFINITY, 2.0).is_nan());
        assert_eq!(prism_rt_double_remainder(2.0, f64::INFINITY), 2.0);
    }
}
