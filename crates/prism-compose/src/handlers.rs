//! The handler table (D4 to D8, D11 and D12 of `shareable-handlers`): the closures of attached
//! function values, which generated code names by `Copy` handles.
//!
//! An entry holds a function value, which it owns, its owner, the next entry of the same owner
//! in registration order, and one tag the UI may set. Each entry has exactly one owner; owners
//! are not reference counts:
//!
//! - **A group** owns what is registered while it is the innermost group open during a pass.
//!   When the group runs again, its registrations are matched in order with those of its last
//!   run (D5): one whose match has the same descriptor and an environment its equality entry
//!   finds equal gives the matched handle, and the new value is discarded; any other gets a new
//!   entry, and the replaced entry, and every entry of the last run left unmatched when the
//!   group ends, is released at the end of the pass. A skipped group keeps its entries.
//! - **A `remember` slot** owns what its calculation registers (the window between
//!   `begin_remember` and `end_remember`).
//! - **A temporary** of the code that registered it owns what is registered outside a pass,
//!   until the code releases it ([`release_temporary`]) at the end of the registration local
//!   that holds it, or until a composition takes it as its content ([`take_content`]).
//! - **A composition** owns its content, until it is disposed or its content replaced.
//!
//! Comparing two environments runs program code (an equality entry may call `equals`
//! operators), and so does duplicating a framed environment, so both run with no borrow of the
//! thread's state held: the registration copies what it needs out, compares, and goes back in.
//! The entries and the owner lists reuse their storage, so a steady-state pass that rebuilds
//! equal handlers allocates nothing.

use crate::composer::{ComposeResult, Misuse};
use crate::handle::Handle;
use crate::thread::{with_state, FrameKind, Release, State};
use prism_runtime::FunctionValue;

/// The misuse of giving a composition content that another composition owns (D8).
pub const CONTENT_KEPT: Misuse = Misuse("content kept by another composition");

/// Who owns an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The group that made it during a pass.
    Group(Handle),
    /// The `remember` slot whose calculation made it, or the window of a calculation running.
    Slot,
    /// A temporary of the code that made it outside a pass.
    Temporary,
    /// A composition, as its content.
    Content(Handle),
    /// The release queue of the current pass, which releases it at the pass's end.
    Released,
}

/// One registration.
#[derive(Debug)]
pub struct HandlerEntry {
    pub(crate) function: FunctionValue,
    pub(crate) owner: Owner,
    /// The next entry of the same owner, in registration order.
    pub(crate) next: Option<Handle>,
    pub(crate) tag: u8,
}

/// A bitwise copy of a function value the table keeps owning, to call or compare it outside the
/// state.
fn borrowed(function: &FunctionValue) -> FunctionValue {
    FunctionValue {
        descriptor: function.descriptor,
        environment: function.environment,
    }
}

/// Where a registration made now goes.
enum Position {
    /// Outside a pass: a new entry owned by a temporary.
    Temporary,
    /// In a `remember` calculation's window: a new entry appended to the window's list.
    Window,
    /// In a group: matched with `old` when there is one, then linked after the last entry this
    /// run registered.
    Group { group: Handle, old: Option<Handle> },
    /// In the window of a scope recomposed alone, before its group starts: released at the end
    /// of the pass.
    Pass,
}

/// Registers `function`, giving its handle (D4 and D5). When `framed`, the function value's
/// environment lives in the caller's frame: the table never drops it, and duplicates it through
/// its descriptor's duplicate entry when it keeps it. Otherwise the table takes the value over,
/// and drops it when it is equal to the entry it matched.
///
/// # Safety
///
/// `function` must be a live function value; when `framed`, its descriptor must have a
/// duplicate entry or its environment word must own nothing.
pub unsafe fn register(function: FunctionValue, framed: bool) -> Handle {
    crate::state::mark_in_use();
    let (position, cursor) = with_state(|state| {
        let position = position(state);
        let cursor = state.frames.last().map(|frame| frame.handler_cursor);
        (position, cursor)
    });
    if let Position::Group {
        group,
        old: Some(old),
    } = position
    {
        let old_function = with_state(|state| {
            state
                .handlers
                .get(old)
                .map(|entry| borrowed(&entry.function))
        });
        if let Some(old_function) = old_function {
            if old_function.equals(&function) {
                // The comparison ran program code: the match holds only if the group's cursor
                // is still where it was.
                let kept = with_state(|state| {
                    let frame = state.frames.last_mut()?;
                    if frame.group != group || Some(frame.handler_cursor) != cursor {
                        return None;
                    }
                    let next = state.handlers.get(old)?.next;
                    frame.handler_last = Some(old);
                    frame.handler_cursor = next;
                    Some(old)
                });
                if let Some(old) = kept {
                    if !framed {
                        function.release();
                    }
                    return old;
                }
            }
        }
    }
    // A framed environment ends with its frame, so a new entry holds a duplicate; generated
    // code frames only keepable closures, whose descriptors can duplicate them.
    let function = if framed {
        function
            .duplicate()
            .expect("a framed environment belongs to a keepable closure")
    } else {
        function
    };
    with_state(|state| insert(state, function))
}

/// Where a registration made now goes in `state`.
fn position(state: &State) -> Position {
    if state.active.is_none() {
        return Position::Temporary;
    }
    if !state.remember_windows.is_empty() {
        return Position::Window;
    }
    match state.frames.last() {
        Some(frame) if frame.kind == FrameKind::Window => Position::Pass,
        Some(frame) => Position::Group {
            group: frame.group,
            old: frame.handler_cursor,
        },
        None => Position::Temporary,
    }
}

/// Inserts `function` where a registration made now goes, giving its handle: in place of the
/// group's next old entry, which is then released at the end of the pass, or after the last
/// entry the group registered in this run.
fn insert(state: &mut State, function: FunctionValue) -> Handle {
    match position(state) {
        Position::Temporary => state.handlers.insert(HandlerEntry {
            function,
            owner: Owner::Temporary,
            next: None,
            tag: 0,
        }),
        Position::Pass => {
            let handle = state.handlers.insert(HandlerEntry {
                function,
                owner: Owner::Released,
                next: None,
                tag: 0,
            });
            state.releases.push_back(Release::Handler(handle));
            handle
        }
        Position::Window => {
            let handle = state.handlers.insert(HandlerEntry {
                function,
                owner: Owner::Slot,
                next: None,
                tag: 0,
            });
            let window = state.remember_windows.last_mut().expect("an open window");
            match window {
                Some((_, tail)) => {
                    let previous = *tail;
                    *tail = handle;
                    state.handlers.get_mut(previous).expect("a live entry").next = Some(handle);
                }
                None => *window = Some((handle, handle)),
            }
            handle
        }
        Position::Group { group, old } => {
            let next = old.and_then(|old| state.handlers.get(old).and_then(|entry| entry.next));
            let handle = state.handlers.insert(HandlerEntry {
                function,
                owner: Owner::Group(group),
                next,
                tag: 0,
            });
            // The replaced entry leaves the group's list, and is released at the pass's end.
            if let Some(old) = old {
                if let Some(entry) = state.handlers.get_mut(old) {
                    entry.owner = Owner::Released;
                    entry.next = None;
                }
                state.releases.push_back(Release::Handler(old));
            }
            let frame = state.frames.last_mut().expect("a frame");
            match frame.handler_last {
                Some(last) => {
                    state.handlers.get_mut(last).expect("a live entry").next = Some(handle)
                }
                None => state.groups.get_mut(group).expect("a live group").handlers = Some(handle),
            }
            frame.handler_last = Some(handle);
            frame.handler_cursor = next;
            handle
        }
    }
}

/// Ends the registrations of the innermost frame's group, as the frame ends: the entries of
/// its last run that this run did not match are released at the end of the pass, unless the
/// group was skipped, which keeps them.
pub(crate) fn finish_group(
    state: &mut State,
    group: Handle,
    cursor: Option<Handle>,
    last: Option<Handle>,
) {
    if cursor.is_none() {
        return;
    }
    release_list_at_end_of_pass(state, cursor);
    match last {
        Some(last) => {
            if let Some(entry) = state.handlers.get_mut(last) {
                entry.next = None;
            }
        }
        None => {
            if let Some(record) = state.groups.get_mut(group) {
                record.handlers = None;
            }
        }
    }
}

/// Removes the first entry of the list starting at `head`, giving its function value and the
/// next entry: how a removed group and a released slot release their entries in order.
pub(crate) fn take_first(
    state: &mut State,
    head: Handle,
) -> (Option<FunctionValue>, Option<Handle>) {
    match state.handlers.remove(head) {
        Some(entry) => (Some(entry.function), entry.next),
        None => (None, None),
    }
}

/// Releases the registration `handle` when a temporary still owns it: what the end of a
/// registration local does (D8). Anything else owned by then (a group, a slot, a composition)
/// is left as it is.
pub fn release_temporary(handle: Handle) {
    let function = with_state(|state| match state.handlers.get(handle) {
        Some(entry) if entry.owner == Owner::Temporary => {
            state.handlers.remove(handle).map(|entry| entry.function)
        }
        _ => None,
    });
    if let Some(function) = function {
        // SAFETY: the table owned the function value, which it releases once.
        unsafe { function.release() }
    }
}

/// A bitwise copy of the function value `handle` names, to call outside the table, which keeps
/// owning it; `None` for a released handle (`stale handler`).
pub fn function(handle: Handle) -> Option<FunctionValue> {
    with_state(|state| {
        state
            .handlers
            .get(handle)
            .map(|entry| borrowed(&entry.function))
    })
}

/// Whether `handle` names a live entry.
pub fn is_live(handle: Handle) -> bool {
    with_state(|state| state.handlers.contains(handle))
}

/// The UI tag of the live entry `handle`, 0 when none was set.
pub fn tag(handle: Handle) -> Option<u8> {
    with_state(|state| state.handlers.get(handle).map(|entry| entry.tag))
}

/// Sets the UI tag of the live entry `handle` to `tag` unless it has another one, giving the
/// tag it has from then on, or `None` for a released handle.
pub fn set_tag(handle: Handle, tag: u8) -> Option<u8> {
    with_state(|state| {
        let entry = state.handlers.get_mut(handle)?;
        if entry.tag == 0 {
            entry.tag = tag;
        }
        Some(entry.tag)
    })
}

/// How many entries are live on this thread.
pub fn live_count() -> usize {
    with_state(|state| state.handlers.len())
}

/// Makes the entry `handle` the content of `composition` (D8): an entry a temporary owns
/// becomes the composition's, and one the composition already owns stays; any other is the
/// misuse `content kept by another composition`.
pub(crate) fn take_content(
    state: &mut State,
    handle: Handle,
    composition: Handle,
) -> ComposeResult<()> {
    match state.handlers.get_mut(handle) {
        Some(entry) if entry.owner == Owner::Temporary => {
            entry.owner = Owner::Content(composition);
            Ok(())
        }
        Some(entry) if entry.owner == Owner::Content(composition) => Ok(()),
        Some(_) => Err(CONTENT_KEPT),
        None => Err(crate::composer::STALE_HANDLER),
    }
}

/// Whether the entry `handle` may become a composition's content: a temporary owns it.
pub(crate) fn may_take_content(state: &State, handle: Handle) -> ComposeResult<()> {
    match state.handlers.get(handle) {
        Some(entry) if entry.owner == Owner::Temporary => Ok(()),
        Some(_) => Err(CONTENT_KEPT),
        None => Err(crate::composer::STALE_HANDLER),
    }
}

/// Queues the release of every entry of the owner list starting at `head`, in order, at the end
/// of the pass: the handlers of a `remember` slot whose calculation ran again.
pub(crate) fn release_list_at_end_of_pass(state: &mut State, head: Option<Handle>) {
    let mut next = head;
    while let Some(handle) = next {
        let Some(entry) = state.handlers.get_mut(handle) else {
            break;
        };
        next = entry.next.take();
        entry.owner = Owner::Released;
        state.releases.push_back(Release::Handler(handle));
    }
}

/// Queues the release of `handle`, a composition's replaced content, at the end of the pass.
pub(crate) fn release_at_end_of_pass(state: &mut State, handle: Handle) {
    if let Some(entry) = state.handlers.get_mut(handle) {
        entry.owner = Owner::Released;
        entry.next = None;
        state.releases.push_back(Release::Handler(handle));
    }
}
