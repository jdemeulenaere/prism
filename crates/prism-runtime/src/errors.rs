//! Raised errors (D4, D5 and D11 of `error-returns`): the error object, the entry points
//! generated code calls to raise one, and the report of an error that reached code of the
//! runtime.
//!
//! A raised error is an error object that unwinds to the nearest protected call
//! ([`crate::unwind`]), which gives it as an [`ErrorWord`]; whoever handles the error owns and
//! releases it. An error object has the
//! standard header and a descriptor of the runtime ([`ERROR_DESCRIPTOR`], `prism::RuntimeError`,
//! which holds no reference), so the allocation check counts it like any object, and its
//! creation site is the location that raised it. Its contents are the error's kind, its
//! location record and its detail; the message is formatted only when the error is reported
//! ([`report_uncaught`], [`prism_rt_fatal`]).
//!
//! Until the convention is unconditional the mechanism is behind the environment variable
//! `PRISM_ERROR_RETURNS` ([`enabled`], D19), read once per process.

use crate::panic::{panic_message, text, PanicKind};
use prism_object::{Location, ObjectHeader, TypeDescriptor, BOX_FLAG, NO_CYCLE_FLAG};
use std::cell::Cell;

/// Whether errors propagate: 0 before the variable is read, then 1 when they do not and 2 when
/// they do.
static ENABLED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether errors are raised (`PRISM_ERROR_RETURNS=1`), read once per process: by unwinding to
/// the nearest protected call (D16 of `error-unwinding`; the switch keeps the name it had when
/// it selected the error word). Inlined into the runtimes' calls of program
/// code, where it is one load and a compare: the switch off must cost those paths nothing.
#[inline]
pub fn enabled() -> bool {
    match ENABLED.load(std::sync::atomic::Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => read_enabled(),
    }
}

#[cold]
fn read_enabled() -> bool {
    let enabled = std::env::var_os("PRISM_ERROR_RETURNS").is_some_and(|value| value == "1");
    ENABLED.store(
        if enabled { 2 } else { 1 },
        std::sync::atomic::Ordering::Relaxed,
    );
    enabled
}

/// The error word a function returns after its result: zero for a normal return, otherwise the
/// reference of an error object, owned by whoever handles it (D2 and D4 of `error-returns`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "an error word that is not null must be handled"]
pub struct ErrorWord(pub u64);

impl ErrorWord {
    /// No error.
    pub const NONE: ErrorWord = ErrorWord(0);

    /// Whether the word holds no error.
    #[inline]
    pub fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Whether the word holds an error.
    #[inline]
    pub fn is_error(self) -> bool {
        self.0 != 0
    }
}

/// Where a program's error was caught by the runtime, which goes on after it: the third line of
/// its report (D11 of `error-returns`). `Entry` is the program's entry, whose report has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boundary {
    Entry,
    EventHandler,
    Composable,
    SideEffect,
    Measurement,
    PostedCallback,
}

impl Boundary {
    /// The line after the location, without its newline, or `None` at the program's entry.
    pub fn line(self) -> Option<&'static str> {
        match self {
            Boundary::Entry => None,
            Boundary::EventHandler => Some("  uncaught in an event handler"),
            Boundary::Composable => Some("  uncaught in a composable"),
            Boundary::SideEffect => Some("  uncaught in a side effect"),
            Boundary::Measurement => Some("  uncaught in a measurement"),
            Boundary::PostedCallback => Some("  uncaught in a posted callback"),
        }
    }
}

/// The contents of an error object: the error's kind, where it was raised and its detail, from
/// which the message is formatted when it is reported.
#[repr(C)]
struct RuntimeError {
    /// A [`PanicKind`] code.
    kind: u32,
    /// [`FOUND_REFERENCE`], [`FOUND_OTHER_DEFINITION`].
    flags: u32,
    /// The location record that raised it, static data of the raising unit, or null.
    location: *const Location,
    /// Static text: an operator, a top-level value's name, a cast's type, a property's detail.
    text: *const u8,
    text_length: usize,
    /// Numbers: an index and a size; for a cast, the word that was cast (an immediate or
    /// null) or the descriptor of the object it referred to.
    words: [u64; 2],
}

/// A cast's word was a reference: `words[0]` is its object's descriptor.
const FOUND_REFERENCE: u32 = 1;
/// The object was of another definition of the type cast to (a reloaded one).
const FOUND_OTHER_DEFINITION: u32 = 2;
/// `words[0]` is a reference to a string the error holds, released with it: the text of a
/// `number format` error (D20 of `strings-as-objects`).
const HOLDS_STRING: u32 = 4;
/// `words[0]` is a count that is less than zero, and `words[1]` says what it counted
/// ([`crate::string::library::NegativeCount`]).
const NEGATIVE_COUNT: u32 = 8;

/// The descriptor's drop entry: releases the string an error holds.
///
/// # Safety
///
/// `reference` must refer to an error object being destroyed.
unsafe extern "C" fn drop_error(reference: *mut u8) {
    let error = &*(reference as *const RuntimeError);
    if error.flags & HOLDS_STRING != 0 {
        crate::object::prism_rt_object_release(error.words[0] as *mut u8);
    }
}

/// The descriptor of error objects: `prism::RuntimeError`, never traced; one may hold a string,
/// which its drop entry releases.
pub static ERROR_DESCRIPTOR: TypeDescriptor = TypeDescriptor {
    flags: NO_CYCLE_FLAG,
    drop: Some(drop_error),
    ..TypeDescriptor::new(
        "prism::RuntimeError",
        std::mem::size_of::<RuntimeError>(),
        8,
        *b"prism::RuntimeError, version 1.\0",
    )
};

thread_local! {
    /// How many errors were reported on this thread at a boundary where the program went on,
    /// since the run started: a run that reported one exits with status 101 (D11).
    static REPORTED: Cell<u64> = const { Cell::new(0) };
}

/// Forgets the errors reported by an earlier run on this thread.
pub(crate) fn reset_reports() {
    REPORTED.with(|reported| reported.set(0));
}

/// Whether an uncaught error was reported on this thread, since the run started, at a boundary
/// where the program went on.
pub fn reported_uncaught() -> bool {
    REPORTED.with(|reported| reported.get() > 0)
}

/// Makes an error object of `kind`, raised at `location`, with `text` and `words` as detail.
///
/// # Safety
///
/// `location` must be null or a location record that stays valid for the run, and `text` must
/// point at `text_length` bytes of static data or be null with a zero length.
unsafe fn make(
    kind: PanicKind,
    flags: u32,
    text: *const u8,
    text_length: usize,
    words: [u64; 2],
    location: *const Location,
) -> ErrorWord {
    let reference = crate::object::prism_rt_object_allocate(&ERROR_DESCRIPTOR, location);
    reference.cast::<RuntimeError>().write(RuntimeError {
        kind: kind as u32,
        flags,
        location,
        text,
        text_length,
        words,
    });
    ErrorWord(reference as u64)
}

/// The error `kind` with no detail beyond `text`, raised at `location`: what the runtime's own
/// raising entry points make, at their caller's location (D5), and raise as their last action
/// (D9 of `error-unwinding`).
///
/// # Safety
///
/// As for [`prism_rt_raise`].
pub unsafe fn error(kind: PanicKind, text: &'static str, location: *const Location) -> ErrorWord {
    make(kind, 0, text.as_ptr(), text.len(), [0; 2], location)
}

/// Raises the error of code `kind` with the static text `text` (an operator, a value's name) at
/// `location`: makes the error object, whose creation site is `location`, and unwinds (D5 of
/// `error-returns`, D9 of `error-unwinding`). Called by generated code from the cold block of a
/// failed check; never returns.
///
/// # Safety
///
/// `location` must be a location record of generated code, or null; `text` must point at
/// `text_length` bytes of static data.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise(
    kind: u32,
    text: *const u8,
    text_length: usize,
    location: *const Location,
) -> ! {
    let kind = PanicKind::from_code(kind).unwrap_or(PanicKind::Unreachable);
    let word = make(kind, 0, text, text_length, [0; 2], location);
    crate::unwind::raise(word)
}

/// Raises "list index <i> out of range for size <n>" at `location`.
///
/// # Safety
///
/// As for [`prism_rt_raise`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_list_index(
    index: i64,
    size: i64,
    location: *const Location,
) -> ! {
    let word = make(
        PanicKind::ListIndexOutOfRange,
        0,
        std::ptr::null(),
        0,
        [index as u64, size as u64],
        location,
    );
    crate::unwind::raise(word)
}

/// Raises "string index <i> out of range for length <n>" at `location`.
///
/// # Safety
///
/// As for [`prism_rt_raise`].
pub(crate) unsafe fn raise_string_index(
    index: i64,
    length: i64,
    location: *const Location,
) -> ErrorWord {
    make(
        PanicKind::StringIndexOutOfRange,
        0,
        std::ptr::null(),
        0,
        [index as u64, length as u64],
        location,
    )
}

/// The error "string range <start>..<end> out of range for length <length>" of a substring at
/// `location` (D20 of `strings-as-objects`).
///
/// # Safety
///
/// As for [`prism_rt_raise`].
pub(crate) unsafe fn raise_string_range(
    start: i32,
    end: i32,
    length: i32,
    location: *const Location,
) -> ErrorWord {
    make(
        PanicKind::StringRangeOutOfRange,
        0,
        std::ptr::null(),
        0,
        [
            (u64::from(start as u32) << 32) | u64::from(end as u32),
            u64::from(length as u32),
        ],
        location,
    )
}

/// The error of the count `n` less than zero at `location`, `what` saying what it counted
/// ([`crate::string::library::NegativeCount`]).
///
/// # Safety
///
/// As for [`prism_rt_raise`].
pub(crate) unsafe fn raise_negative_count(
    n: i32,
    what: u64,
    location: *const Location,
) -> ErrorWord {
    make(
        PanicKind::IllegalArgument,
        NEGATIVE_COUNT,
        std::ptr::null(),
        0,
        [n as i64 as u64, what],
        location,
    )
}

/// The error `number format: "<text>"` at `location`, holding another reference to the string
/// `text` refers to.
///
/// # Safety
///
/// As for [`prism_rt_raise`]; `text` must refer to a live string.
pub(crate) unsafe fn raise_number_format(text: *mut u8, location: *const Location) -> ErrorWord {
    crate::object::prism_rt_object_retain(text);
    make(
        PanicKind::NumberFormat,
        HOLDS_STRING,
        std::ptr::null(),
        0,
        [text as u64, 0],
        location,
    )
}

/// Raises "removeLast() on an empty list" at `location`.
///
/// # Safety
///
/// As for [`prism_rt_raise`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_list_empty(location: *const Location) -> ! {
    let word = make(
        PanicKind::EmptyList,
        0,
        std::ptr::null(),
        0,
        [0; 2],
        location,
    );
    crate::unwind::raise(word)
}

/// Raises the error of a failed cast of `word` to the type named `name`, tested against
/// `descriptor` or null, at `location` (D5). What the word held is recorded now, as a
/// descriptor or an immediate, so that the error holds no reference to the object.
///
/// # Safety
///
/// `word` must be a word whose reference, if it is one, is to a live object; `descriptor` must
/// point at a type descriptor or be null; `name` must point at `name_length` bytes of static
/// data; `location` as for [`prism_rt_raise`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_class_cast(
    word: u64,
    descriptor: *const TypeDescriptor,
    name: *const u8,
    name_length: usize,
    location: *const Location,
) -> ! {
    let word = class_cast_error(word, descriptor, name, name_length, location);
    crate::unwind::raise(word)
}

/// The error of a failed cast, which [`prism_rt_raise_class_cast`] raises.
///
/// # Safety
///
/// As for [`prism_rt_raise_class_cast`].
unsafe fn class_cast_error(
    word: u64,
    descriptor: *const TypeDescriptor,
    name: *const u8,
    name_length: usize,
    location: *const Location,
) -> ErrorWord {
    let (flags, found) = if prism_object::word::is_reference(word) {
        let held = (*ObjectHeader::of(word as *mut u8)).descriptor;
        let mut flags = FOUND_REFERENCE;
        if !descriptor.is_null() {
            let (held, tested) = (&*held, &*descriptor);
            if held.flags & BOX_FLAG == 0
                && tested.flags & BOX_FLAG == 0
                && held.name() == tested.name()
            {
                flags |= FOUND_OTHER_DEFINITION;
            }
        }
        (flags, held as u64)
    } else {
        (0, word)
    };
    make(
        PanicKind::ClassCast,
        flags,
        name,
        name_length,
        [found, 0],
        location,
    )
}

/// The kind of the error `word` refers to.
///
/// # Safety
///
/// `word` must refer to a live error object.
pub unsafe fn kind_of(word: ErrorWord) -> PanicKind {
    let error = &*(word.0 as *const RuntimeError);
    PanicKind::from_code(error.kind).unwrap_or(PanicKind::Unreachable)
}

/// The report of the error `word` refers to: `panic: <message>`, then `  at <file>:<line>:
/// <column>` when it has a location, each followed by a newline.
///
/// # Safety
///
/// `word` must refer to a live error object.
pub unsafe fn report_text(word: ErrorWord) -> String {
    let error = &*(word.0 as *const RuntimeError);
    let kind = PanicKind::from_code(error.kind).unwrap_or(PanicKind::Unreachable);
    let static_text = text(error.text, error.text_length);
    let detail = match kind {
        PanicKind::ListIndexOutOfRange => format!(
            "{} out of range for size {}",
            error.words[0] as i64, error.words[1] as i64
        ),
        PanicKind::StringIndexOutOfRange => format!(
            "{} out of range for length {}",
            error.words[0] as i64, error.words[1] as i64
        ),
        PanicKind::StringRangeOutOfRange => format!(
            "{}..{} out of range for length {}",
            (error.words[0] >> 32) as u32 as i32,
            error.words[0] as u32 as i32,
            error.words[1] as u32 as i32
        ),
        PanicKind::IllegalArgument if error.flags & NEGATIVE_COUNT != 0 => {
            use crate::string::library::{negative_count_text, NegativeCount};
            let what = match error.words[1] {
                1 => NegativeCount::Requested,
                2 => NegativeCount::Desired,
                _ => NegativeCount::Repeat,
            };
            negative_count_text(error.words[0] as i64, what)
        }
        PanicKind::NumberFormat if error.flags & HOLDS_STRING != 0 => {
            crate::string::StringView::of(error.words[0] as *const u8)
                .to_text()
                .into_owned()
        }
        PanicKind::ClassCast => {
            let mut found = if error.flags & FOUND_REFERENCE != 0 {
                (*(error.words[0] as *const TypeDescriptor))
                    .name()
                    .to_string()
            } else {
                crate::word::held_name(error.words[0])
            };
            if error.flags & FOUND_OTHER_DEFINITION != 0 {
                found.push_str(" of another definition");
            }
            format!("{} cannot be cast to {}", found, static_text)
        }
        _ => static_text.to_string(),
    };
    let mut report = format!("panic: {}\n", panic_message(kind, &detail));
    if let Some(location) = error.location.as_ref() {
        report.push_str(&format!(
            "  at {}:{}:{}\n",
            text(location.file, location.file_length),
            location.line,
            location.column
        ));
    }
    report
}

/// Reports the uncaught error `word` at `boundary`, as "Runtime Errors End the Program" prints
/// an error and, where the program goes on, with the line naming the boundary; then releases
/// the error. A report where the program goes on is counted, for the run's exit status (D11).
///
/// # Safety
///
/// `word` must refer to a live error object, which this takes over.
pub unsafe fn report_uncaught(word: ErrorWord, boundary: Boundary) {
    let mut report = report_text(word);
    if let Some(line) = boundary.line() {
        report.push_str(line);
        report.push('\n');
        REPORTED.with(|reported| reported.set(reported.get() + 1));
    }
    crate::output::flush();
    {
        use std::io::Write;
        let mut stderr = std::io::stderr().lock();
        let _ = stderr.write_all(report.as_bytes());
        let _ = stderr.flush();
    }
    crate::stack::error_caught();
    crate::object::prism_rt_object_release(word.0 as *mut u8);
}

/// Reports the error `word` and ends the program as a runtime error that is not raised does:
/// what an error that reaches code without an error word is (D15 of `error-returns`), such as
/// one returned by a hook that glue called, or by program code a runtime calls where it cannot
/// go on.
///
/// # Safety
///
/// `word` must refer to a live error object.
pub unsafe fn fatal(word: ErrorWord) -> ! {
    let report = report_text(word);
    crate::panic::report_fatal(&report)
}

/// Ends the program with the error `word`, unless it is null: what a runtime crate does with
/// the word program code returned where no boundary handles it yet.
///
/// # Safety
///
/// `word` must be null or refer to a live error object.
#[inline]
pub unsafe fn fatal_if_error(word: ErrorWord) {
    if word.is_error() {
        fatal(word)
    }
}

/// [`fatal`] for generated code: glue that called a hook or an `equals` operator which returned
/// the error `word` (D15).
///
/// # Safety
///
/// `word` must refer to a live error object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_fatal(word: u64) -> ! {
    fatal(ErrorWord(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location() -> Location {
        Location {
            file: "main.prism".as_ptr(),
            file_length: "main.prism".len(),
            line: 3,
            column: 9,
        }
    }

    #[test]
    fn an_error_is_formatted_when_it_is_reported() {
        let _lock = crate::test_lock();
        let site = Box::leak(Box::new(location()));
        // SAFETY: a static location; the words are released below.
        unsafe {
            let word = error(PanicKind::DivisionByZero, "", site);
            assert_eq!(kind_of(word), PanicKind::DivisionByZero);
            assert_eq!(
                report_text(word),
                "panic: division by zero\n  at main.prism:3:9\n"
            );
            crate::object::prism_rt_object_release(word.0 as *mut u8);
            let word = make(
                PanicKind::ListIndexOutOfRange,
                0,
                std::ptr::null(),
                0,
                [-1i64 as u64, 4],
                site,
            );
            assert_eq!(
                report_text(word),
                "panic: list index -1 out of range for size 4\n  at main.prism:3:9\n"
            );
            crate::object::prism_rt_object_release(word.0 as *mut u8);
        }
    }
}
