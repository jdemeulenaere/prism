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

/// Raises the pending error, if an adapter left one: the last action of a word operation, whose
/// frame holds nothing then.
///
/// # Safety
///
/// As for [`crate::unwind::raise`].
pub(crate) unsafe fn raise_pending() {
    if let Some(error) = take() {
        crate::unwind::raise(error)
    }
}
