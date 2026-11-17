//! The error an override of `equals`, `hashCode` or `toString` raised inside a word operation
//! (D9 of `kotlin-collections`).
//!
//! A descriptor's equality, hash and text entries are adapters that call a class's override
//! through the protected call, since an entry has no way to give an error. An adapter whose
//! override raised leaves the error here and returns a neutral result; the word operation that
//! called the entry (`prism_rt_word_equals`, `prism_rt_word_hash`, `prism_rt_word_to_string`,
//! each called only by generated code) raises it as its last action, holding nothing, so the
//! error unwinds to the program's handler as any other, as Kotlin's would. The thread's one
//! slot holds at most one error: a word operation reaches at most one entry.

use crate::errors::ErrorWord;
use std::cell::Cell;

thread_local! {
    static PENDING: Cell<u64> = const { Cell::new(0) };
    /// How many equality and hash entries the runtime is running, called from Rust: a word
    /// operation of the generated code they run (the equality glue of a struct holding a list,
    /// reached by `==` on two words) leaves an error pending rather than raise it through the
    /// Rust frames, and the outermost word operation, called from generated code, raises it.
    static NESTED: Cell<u32> = const { Cell::new(0) };
}

/// Runs `entry`, an equality or hash entry the runtime calls from Rust, so that a word
/// operation inside it leaves its error pending (D9 of `kotlin-collections`).
pub(crate) fn nested<R>(entry: impl FnOnce() -> R) -> R {
    NESTED.with(|nested| nested.set(nested.get() + 1));
    let result = entry();
    NESTED.with(|nested| nested.set(nested.get() - 1));
    result
}

/// Whether an entry the runtime called from Rust is running.
pub(crate) fn is_nested() -> bool {
    NESTED.with(|nested| nested.get() != 0)
}

/// Leaves `error`, raised by an override an adapter called, for the word operation that called
/// the adapter to raise.
#[no_mangle]
pub extern "C" fn prism_rt_pend_error(error: u64) {
    PENDING.with(|pending| {
        // A second error before the first was raised would be lost: release it instead.
        let earlier = pending.replace(error);
        if earlier != 0 {
            // SAFETY: an error word is a reference to a live error object, which the slot owned.
            unsafe { crate::word::prism_rt_word_release(earlier) };
        }
    });
}

/// Takes the pending error, if any.
fn take() -> Option<ErrorWord> {
    let error = PENDING.with(|pending| pending.replace(0));
    (error != 0).then_some(ErrorWord(error))
}

/// Whether an adapter left an error that is not raised yet: a runtime entry that reaches
/// several entries (a data class's walk of its properties, D4 of `data-enum-sealed`) stops at
/// the first, as Kotlin's generated member stops at the exception.
pub(crate) fn is_pending() -> bool {
    PENDING.with(|pending| pending.get() != 0)
}

/// Raises the pending error, if an adapter left one, after releasing `word` (a string glue
/// made, or `0`): the last action of glue that owns shares and called the pending forms of the
/// word operations (D4 of `data-enum-sealed`).
///
/// # Safety
///
/// `word` must be `0` or a share the caller owns; as for [`crate::unwind::raise`].
#[no_mangle]
pub unsafe extern "C" fn prism_rt_raise_pending_releasing(word: u64) {
    if is_pending() && !is_nested() {
        if word != 0 {
            crate::word::prism_rt_word_release(word);
        }
        raise_pending();
    }
}

/// Raises the pending error, if an adapter left one: the last action of a word operation, whose
/// frame holds nothing then.
///
/// # Safety
///
/// As for [`crate::unwind::raise`].
pub(crate) unsafe fn raise_pending() {
    if is_nested() {
        return;
    }
    if let Some(error) = take() {
        crate::unwind::raise(error)
    }
}
