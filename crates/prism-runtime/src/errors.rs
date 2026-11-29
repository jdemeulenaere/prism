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

use crate::panic::{panic_message, text, PanicKind};
use prism_object::{Location, ObjectHeader, TypeDescriptor, BOX_FLAG, NO_CYCLE_FLAG};
use std::cell::Cell;

/// The error a protected call gives: zero when the call returned, otherwise the reference of an
/// error object, owned by whoever handles it (D4 of `error-returns`, D7 of `error-unwinding`).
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
    /// Whether this thread is currently formatting or reporting an uncaught or fatal error: a
    /// recursive entry into reporting ends the program fatally (D6 of `exceptions-surface`).
    static REPORTING: Cell<bool> = const { Cell::new(false) };
}

/// The fatal message when an error is raised recursively during error reporting (D6 of
/// `exceptions-surface`).
pub const REPORTING_ERROR_MESSAGE: &str = "panic: error raised while reporting an error\n";

/// Guards an active report on this thread so that recursive errors during reporting fail fatally
/// instead of recursing indefinitely (D6 of `exceptions-surface`).
struct ReportingGuard;

impl ReportingGuard {
    fn enter() -> Self {
        REPORTING.with(|reporting| {
            if reporting.replace(true) {
                crate::panic::report_fatal(REPORTING_ERROR_MESSAGE);
            }
        });
        ReportingGuard
    }
}

impl Drop for ReportingGuard {
    fn drop(&mut self) {
        REPORTING.with(|reporting| reporting.set(false));
    }
}

/// Forgets the errors reported by an earlier run on this thread.
pub(crate) fn reset_reports() {
    REPORTED.with(|reported| reported.set(0));
    REPORTING.with(|reporting| reporting.set(false));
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

/// The error `kind` whose detail is two numbers, formatted when it is reported: an index and a
/// length for [`PanicKind::IndexOutOfBounds`].
///
/// # Safety
///
/// As for [`prism_rt_raise`].
pub(crate) unsafe fn error_with_words(
    kind: PanicKind,
    words: [u64; 2],
    location: *const Location,
) -> ErrorWord {
    make(kind, 0, std::ptr::null(), 0, words, location)
}

/// Raises `IndexOutOfBoundsException: Index <index> out of bounds for length <length>` at
/// `location` (D10 of `kotlin-collections`): what the collection classes raise, through a
/// private `@TrackCaller` external, for an index outside the collection.
///
/// # Safety
///
/// `location` must be null or a caller location record valid for the run.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_index_out_of_bounds(
    index: i32,
    length: i32,
    location: *const Location,
) -> ! {
    let word = error_with_words(
        PanicKind::IndexOutOfBounds,
        [index as i64 as u64, length as i64 as u64],
        location,
    );
    crate::unwind::raise(word)
}

/// Raises `IllegalArgumentException: <message>` at `location`, the error holding a new string
/// of `message`: `valueOf` of an enum class given an unknown name (D9 of `data-enum-sealed`).
/// The kind's other errors (a negative count) print their text alone, as before Kotlin's
/// exception names were printed.
///
/// # Safety
///
/// `location` as for [`prism_rt_raise_index_out_of_bounds`].
pub(crate) unsafe fn raise_illegal_argument(message: &str, location: *const Location) -> ! {
    let text = crate::string::create::from_utf8(message.as_bytes());
    let word = make(
        PanicKind::IllegalArgument,
        HOLDS_STRING,
        std::ptr::null(),
        0,
        [text as u64, 0],
        location,
    );
    crate::unwind::raise(word)
}

/// Raises `NoSuchElementException: <message>` at `location`, the error holding another
/// reference to the string `message` refers to (D10 of `kotlin-collections`): `List is
/// empty.`, `Key b is missing in the map.`; an empty message is reported as the kind alone, as
/// Kotlin prints an iterator's.
///
/// # Safety
///
/// `message` must hold a reference to a live string; `location` as for
/// [`prism_rt_raise_index_out_of_bounds`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_no_such_element(
    message: *const *const u8,
    location: *const Location,
) -> ! {
    raise_with_message(PanicKind::NoSuchElement, message, location)
}

/// Raises `UnsupportedOperationException: <message>` at `location`, as
/// [`prism_rt_raise_no_such_element`] does its kind.
///
/// # Safety
///
/// As for [`prism_rt_raise_no_such_element`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_unsupported_operation(
    message: *const *const u8,
    location: *const Location,
) -> ! {
    raise_with_message(PanicKind::UnsupportedOperation, message, location)
}

/// Raises `IllegalStateException: <message>` at `location`, as
/// [`prism_rt_raise_no_such_element`] does its kind.
///
/// # Safety
///
/// As for [`prism_rt_raise_no_such_element`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_illegal_state(
    message: *const *const u8,
    location: *const Location,
) -> ! {
    raise_with_message(PanicKind::IllegalState, message, location)
}

/// Raises `IndexOutOfBoundsException: <message>` at `location`, as
/// [`prism_rt_raise_no_such_element`] does its kind: `elementAt` past the end of a collection
/// that is not a list (`Collection doesn't contain element at index 5.`).
///
/// # Safety
///
/// As for [`prism_rt_raise_no_such_element`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_index_out_of_bounds_message(
    message: *const *const u8,
    location: *const Location,
) -> ! {
    raise_with_message(PanicKind::IndexOutOfBounds, message, location)
}

/// Raises `IllegalArgumentException: <message>` at `location`, as
/// [`prism_rt_raise_no_such_element`] does its kind: the collection operators' argument checks
/// (`single()` of two elements, `take(-1)`, `chunked(0)`; the twelfth implementer of
/// `kotlin-collections`).
///
/// # Safety
///
/// As for [`prism_rt_raise_no_such_element`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_illegal_argument(
    message: *const *const u8,
    location: *const Location,
) -> ! {
    raise_with_message(PanicKind::IllegalArgument, message, location)
}

/// Raises an error of `kind` holding another reference to the string `message` refers to.
unsafe fn raise_with_message(
    kind: PanicKind,
    message: *const *const u8,
    location: *const Location,
) -> ! {
    let text = *message as *mut u8;
    crate::object::prism_rt_object_retain(text);
    let word = make(
        kind,
        HOLDS_STRING,
        std::ptr::null(),
        0,
        [text as u64, 0],
        location,
    );
    crate::unwind::raise(word)
}

/// The runtime table's `raise_foreign_panic` (D12 of `rust-packages`): raises
/// `RustPanicException: <message>` at `location`, the error taking `message`'s reference, as the
/// last action of a foreign function's shim.
///
/// # Safety
///
/// `message` must be a reference to a live string that the caller gives up; `location` must be
/// null or a caller location record valid for the run. The caller's frames down to generated code
/// must hold nothing that needs a drop.
pub(crate) unsafe extern "C" fn table_raise_foreign_panic(
    message: *mut u8,
    location: *const Location,
) -> ! {
    let word = make(
        PanicKind::RustPanic,
        HOLDS_STRING,
        std::ptr::null(),
        0,
        [message as u64, 0],
        location,
    );
    crate::unwind::raise(word)
}

/// Raises `ConcurrentModificationException` at `location` (D10 of `kotlin-collections`): a
/// collection changed while an iterator, a loop or a key's `equals` ran.
///
/// # Safety
///
/// As for [`prism_rt_raise_index_out_of_bounds`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_concurrent_modification(location: *const Location) -> ! {
    let word = error_with_words(PanicKind::ConcurrentModification, [0; 2], location);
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
pub(crate) unsafe fn class_cast_error(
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

/// Whether `word` refers to the runtime's own compact [`RuntimeError`] record rather than a
/// user-thrown `Throwable` object (`exceptions-surface`, D2 and D4).
///
/// # Safety
///
/// `word` must refer to a live error object (either `RuntimeError` or a `Throwable` subclass).
#[inline]
pub unsafe fn is_runtime_error(word: ErrorWord) -> bool {
    let descriptor = (*ObjectHeader::of(word.0 as *mut u8)).descriptor;
    std::ptr::eq(descriptor, &ERROR_DESCRIPTOR)
}

/// The kind of the runtime error `word` refers to.
///
/// # Safety
///
/// `word` must refer to a live `RuntimeError` object.
pub unsafe fn kind_of(word: ErrorWord) -> PanicKind {
    let error = &*(word.0 as *const RuntimeError);
    PanicKind::from_code(error.kind).unwrap_or(PanicKind::Unreachable)
}

/// The report of the error `word` refers to: for a `RuntimeError`, `panic: <message>` (until
/// Task 5.1 converts older messages to Kotlin's form) and its location; for a thrown `Throwable`
/// object, its `toString()` (called behind a protected call, falling back to its simple class
/// name if `toString()` raises) and its recorded construction location (`exceptions-surface`, D5).
///
/// # Safety
///
/// `word` must refer to a live error object.
pub unsafe fn report_text(word: ErrorWord) -> String {
    let _guard = ReportingGuard::enter();
    report_text_inner(word)
}

unsafe fn report_text_inner(word: ErrorWord) -> String {
    if is_runtime_error(word) {
        report_runtime_error(word)
    } else {
        report_throwable(word.0 as *mut u8)
    }
}

unsafe fn report_throwable(object: *mut u8) -> String {
    let descriptor = &*(*ObjectHeader::of(object)).descriptor;
    let fallback_name = simple_class_name(descriptor);
    let first_line = if crate::unwind::is_walking() {
        format_throwable_without_code(object, fallback_name)
    } else {
        throwable_to_string_protected(object, descriptor, fallback_name)
    };
    let mut report = format!("{}\n", first_line);
    let contents = &*(object as *const prism_object::ThrowableContents);
    if let Some(location) = contents.location.as_ref() {
        report.push_str(&format!(
            "  at {}:{}:{}\n",
            text(location.file, location.file_length),
            location.line,
            location.column
        ));
    }
    report
}

unsafe fn format_throwable_without_code(object: *mut u8, fallback_name: &str) -> String {
    let contents = &*(object as *const prism_object::ThrowableContents);
    if contents.message.is_null() {
        fallback_name.to_string()
    } else {
        let msg = crate::string::StringView::of(contents.message).to_text();
        format!("{}: {}", fallback_name, msg)
    }
}

/// Calls `Throwable.toString()` through class-table slot 2 behind a protected call (D5 of
/// `exceptions-surface`). If `toString()` raises a catchable error, releases it and returns
/// `fallback_name`; if `toString()` overflows the stack, ends fatally (D6).
unsafe fn throwable_to_string_protected(
    object: *mut u8,
    descriptor: &TypeDescriptor,
    fallback_name: &str,
) -> String {
    if descriptor.flags & prism_object::CLASS_FLAG == 0 || descriptor.directory == 0 {
        return fallback_name.to_string();
    }
    let class_tables = (descriptor as *const TypeDescriptor as *const u8)
        .add(prism_object::TABLES_OFFSET)
        as *const prism_object::ClassTables;
    if (*class_tables).table_length <= 2 {
        return fallback_name.to_string();
    }
    let tables = (descriptor as *const TypeDescriptor as *const u8)
        .add(prism_object::CLASS_TABLE_OFFSET) as *const *const usize;
    let slot = *tables.add(2);
    if slot.is_null() {
        return fallback_name.to_string();
    }
    let code = *slot;
    if code == 0 {
        return fallback_name.to_string();
    }
    let (error, result) = crate::unwind::protected_call1(code, object as u64);
    if error.is_error() {
        if is_runtime_error(error) && kind_of(error) == PanicKind::StackOverflow {
            let message = report_runtime_error(error);
            crate::panic::report_fatal(&message);
        }
        crate::stack::error_caught();
        crate::object::prism_rt_object_release(error.0 as *mut u8);
        return fallback_name.to_string();
    }
    let text_ptr = result as *mut u8;
    if text_ptr.is_null() {
        return fallback_name.to_string();
    }
    let rendered = crate::string::StringView::of(text_ptr)
        .to_text()
        .into_owned();
    crate::object::prism_rt_object_release(text_ptr);
    rendered
}

unsafe fn report_runtime_error(word: ErrorWord) -> String {
    let error = &*(word.0 as *const RuntimeError);
    let kind = PanicKind::from_code(error.kind).unwrap_or(PanicKind::Unreachable);
    let static_text = text(error.text, error.text_length);
    let detail = match kind {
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
        PanicKind::IndexOutOfBounds if error.flags & HOLDS_STRING != 0 => {
            crate::string::StringView::of(error.words[0] as *const u8)
                .to_text()
                .into_owned()
        }
        PanicKind::IndexOutOfBounds => format!(
            "Index {} out of bounds for length {}",
            error.words[0] as i64, error.words[1] as i64
        ),
        PanicKind::IllegalArgument if error.flags & HOLDS_STRING != 0 => format!(
            "IllegalArgumentException: {}",
            crate::string::StringView::of(error.words[0] as *const u8).to_text()
        ),
        PanicKind::RustPanic if error.flags & HOLDS_STRING != 0 => {
            crate::string::StringView::of(error.words[0] as *const u8)
                .to_text()
                .into_owned()
        }
        PanicKind::NumberFormat
        | PanicKind::NoSuchElement
        | PanicKind::UnsupportedOperation
        | PanicKind::IllegalState
            if error.flags & HOLDS_STRING != 0 =>
        {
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
    let _guard = ReportingGuard::enter();
    let mut report = report_text_inner(word);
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
    let _guard = ReportingGuard::enter();
    let report = report_text_inner(word);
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

/// The simple class name of an object described by `descriptor`: after the module's `::` and
/// any enclosing class's `.` (`prism/core/exceptions::IllegalStateException` ->
/// `IllegalStateException`, `app/main::Outer.Inner` -> `Inner`).
pub(crate) fn simple_class_name(descriptor: &TypeDescriptor) -> &str {
    let name = descriptor.name();
    let without_module = name.rsplit_once("::").map_or(name, |(_, rest)| rest);
    without_module
        .rsplit_once('.')
        .map_or(without_module, |(_, leaf)| leaf)
}

/// Returns a new `String` holding the simple class name of the object `value` refers to: what
/// `Throwable.toString()` calls (`exceptions-surface`, D1).
///
/// # Safety
///
/// `value` must point at a reference to a live object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_simple_class_name(value: *const *const u8) -> *mut u8 {
    let object = *value as *mut u8;
    let descriptor = &*(*ObjectHeader::of(object)).descriptor;
    let name = simple_class_name(descriptor);
    crate::string::create::from_utf8(name.as_bytes())
}

/// Reads the construction location (`*const Location`, as a `Long`) stored at
/// `THROWABLE_LOCATION_OFFSET` of the `Throwable` `value` refers to: what `Throwable#init` calls
/// to preserve the outermost constructor call's location written by `ObjectAllocate` (D1).
///
/// # Safety
///
/// `value` must point at a reference to a live `Throwable` (or subclass) object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_throwable_location(value: *const *const u8) -> i64 {
    let object = *value as *const prism_object::ThrowableContents;
    (*object).location as usize as i64
}

/// Raises the thrown `Throwable` object `object` directly as the error word, taking ownership of
/// one reference (`exceptions-surface`, D2). Unwinds to the nearest protected call without
/// allocating a `RuntimeError` wrapper.
///
/// # Safety
///
/// `object` must refer to a live `Throwable` (or subclass) object that the caller gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_throw(object: *mut u8) -> ! {
    crate::unwind::raise(ErrorWord(object as u64))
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
                PanicKind::IndexOutOfBounds,
                0,
                std::ptr::null(),
                0,
                [-1i64 as u64, 4],
                site,
            );
            assert_eq!(
                report_text(word),
                "panic: IndexOutOfBoundsException: Index -1 out of bounds for length 4\n  at main.prism:3:9\n"
            );
            crate::object::prism_rt_object_release(word.0 as *mut u8);
        }
    }

    /// `execution`, "The Errors of Collections Are Raised": each raise entry of the collections
    /// raises through a protected call, as its last action, an error of its kind with Kotlin's
    /// message and the caller's location; the string a `NoSuchElementException` holds is
    /// released with it.
    #[test]
    fn the_errors_of_collections_raise_their_kinds() {
        let _lock = crate::test_lock();
        crate::allocation::start_tracking(true);
        static SITE: Location = Location::new("main.prism", 4, 7);
        unsafe extern "C" fn index(_: u64) {
            prism_rt_raise_index_out_of_bounds(3, 1, &SITE)
        }
        unsafe extern "C" fn modification(_: u64) {
            prism_rt_raise_concurrent_modification(&SITE)
        }
        unsafe extern "C" fn no_such_element(message: u64) {
            let place = message as *const u8;
            prism_rt_raise_no_such_element(&place, &SITE)
        }
        let message = crate::string::SharedString::new("Key b is missing in the map.");
        let empty = crate::string::SharedString::new("");
        let cases: [(unsafe extern "C" fn(u64), u64, PanicKind, &str); 4] = [
            (
                index,
                0,
                PanicKind::IndexOutOfBounds,
                "IndexOutOfBoundsException: Index 3 out of bounds for length 1",
            ),
            (
                modification,
                0,
                PanicKind::ConcurrentModification,
                "ConcurrentModificationException",
            ),
            (
                no_such_element,
                message.reference() as u64,
                PanicKind::NoSuchElement,
                "NoSuchElementException: Key b is missing in the map.",
            ),
            (
                no_such_element,
                empty.reference() as u64,
                PanicKind::NoSuchElement,
                "NoSuchElementException",
            ),
        ];
        for (function, argument, kind, text) in cases {
            // SAFETY: each function raises last, holding nothing; the error is released.
            unsafe {
                let (word, _) =
                    crate::unwind::protected_call1(function as *const () as usize, argument);
                assert!(word.is_error());
                assert_eq!(kind_of(word), kind);
                assert_eq!(
                    report_text(word),
                    format!("panic: {}\n  at main.prism:4:7\n", text)
                );
                crate::object::prism_rt_object_release(word.0 as *mut u8);
            }
        }
        drop((message, empty));
        assert_eq!(crate::allocation_statistics().live_allocations, 0);
        crate::allocation::start_tracking(false);
    }

    /// The `REMOVED` word of hash tables is a static object that survives every release.
    #[test]
    fn the_removed_word_is_never_freed() {
        let _lock = crate::test_lock();
        let word = crate::word::prism_rt_removed_word();
        assert!(prism_object::word::is_reference(word));
        for _ in 0..100_001 {
            // SAFETY: the static bit keeps the object from being destroyed.
            unsafe { crate::word::prism_rt_word_release(word) };
        }
        assert_eq!(crate::word::prism_rt_removed_word(), word);
    }

    /// `code-generation`, "Thrown object is raised without a wrapper": `prism_rt_throw` raises a
    /// `Throwable` object directly as the error word without allocating a `RuntimeError`, and
    /// `report_text` formats its simple class name and recorded construction location.
    #[test]
    fn prism_rt_throw_raises_object_directly_without_wrapper() {
        let _lock = crate::test_lock();
        crate::allocation::start_tracking(true);
        static SITE: Location = Location::new("app.prism", 12, 5);
        static DESCRIPTOR: TypeDescriptor = TypeDescriptor::new(
            "prism/core/exceptions::IllegalArgumentException",
            std::mem::size_of::<prism_object::ThrowableContents>(),
            std::mem::align_of::<prism_object::ThrowableContents>() as u32,
            [7; 32],
        );
        unsafe extern "C" fn throw_it(object: u64) {
            prism_rt_throw(object as *mut u8)
        }
        // SAFETY: allocates a mock ThrowableContents object, throws it through a protected call,
        // verifies `is_runtime_error` is false and `report_text` uses its simple name and site,
        // and releases both the message and the object cleanly.
        unsafe {
            let object = crate::object::prism_rt_object_allocate(&DESCRIPTOR, &SITE);
            let message = crate::string::SharedString::new("bad value");
            let contents = &mut *(object as *mut prism_object::ThrowableContents);
            contents.message = message.reference();
            contents.cause = std::ptr::null_mut();
            contents.location = &SITE;
            let (word, _) =
                crate::unwind::protected_call1(throw_it as *const () as usize, object as u64);
            assert!(word.is_error());
            assert_eq!(word.0, object as u64);
            assert!(!is_runtime_error(word));
            assert_eq!(
                report_text(word),
                "IllegalArgumentException\n  at app.prism:12:5\n"
            );
            assert_eq!(
                format_throwable_without_code(object, "IllegalArgumentException"),
                "IllegalArgumentException: bad value"
            );
            contents.message = std::ptr::null_mut();
            assert_eq!(
                format_throwable_without_code(object, "IllegalArgumentException"),
                "IllegalArgumentException"
            );
            crate::object::prism_rt_object_release(word.0 as *mut u8);
            drop(message);
        }
        assert_eq!(crate::allocation_statistics().live_allocations, 0);
        crate::allocation::start_tracking(false);
    }
}
