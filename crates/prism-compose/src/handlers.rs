//! The registration table (D10 and D12 of `composable-arguments-outlive`): the callbacks a
//! node names, which the UI calls through `HandlerId`s, each a registration's handle.
//!
//! A registration refers to a function value without owning it: the function value outlives
//! the group that made the registration, since whatever a composable is given outlives it, and
//! a closure written in a composable body is kept by the composition in a slot of the group open
//! where it is written. An entry holds the function value's address, its owner, the next entry
//! of the same owner in registration order, and one tag the UI may set. Each entry has exactly
//! one owner:
//!
//! - **A group** owns what is registered while it is the innermost group open during a pass.
//!   When the group runs again, its registrations are matched in order with those of its last
//!   run: one whose match refers to the same function value, by address alone, gives the
//!   matched handle; any other gets a new entry, and the replaced entry, and every entry of the
//!   last run left unmatched when the group ends, is released at the end of the pass. A skipped
//!   group keeps its entries. The old function value is never read: a kept value changes its
//!   address when it changes.
//! - **A `remember` slot** owns what its calculation registers (the window between
//!   `begin_remember` and `end_remember`).
//! - **The release queue** of the current pass, for what is registered in the window of a scope
//!   recomposed alone before its group starts.
//!
//! Releasing an entry frees only the entry. The entries and the owner lists reuse their
//! storage, so a steady-state pass that registers the same callbacks allocates nothing.

use crate::composer::{ComposeResult, Misuse};
use crate::handle::Handle;
use crate::thread::{with_state, FrameKind, Release, State};
use prism_runtime::FunctionValue;

/// The misuse of registering a callback outside a pass.
pub const OUTSIDE_PASS: Misuse = Misuse("callback registered outside a pass");

/// Who owns an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The group that made it during a pass.
    Group(Handle),
    /// The `remember` slot whose calculation made it, or the window of a calculation running.
    Slot,
    /// The release queue of the current pass, which releases it at the pass's end.
    Released,
    /// Rust code outside any composition, which releases it with [`release_held`]: the element
    /// measurer `runApp` registers for the length of its call.
    Held,
}

/// One registration.
#[derive(Debug)]
pub struct HandlerEntry {
    /// The function value the entry refers to, which it does not own.
    pub(crate) function: *const FunctionValue,
    pub(crate) owner: Owner,
    /// The next entry of the same owner, in registration order.
    pub(crate) next: Option<Handle>,
    pub(crate) tag: u8,
}

/// Where a registration made now goes.
enum Position {
    /// In a `remember` calculation's window: a new entry appended to the window's list.
    Window,
    /// In a group: matched with `old` when there is one, then linked after the last entry this
    /// run registered.
    Group { group: Handle, old: Option<Handle> },
    /// In the window of a scope recomposed alone, before its group starts: released at the end
    /// of the pass.
    Pass,
}

/// Registers the function value at `function`, which the registration refers to without
/// owning it, giving its handle: the handle of the entry its position held in the group's last
/// run when that entry refers to the same function value, else a new one. Outside a pass, the
/// misuse `callback registered outside a pass`.
///
/// # Safety
///
/// `function` must point at a function value that lives as long as the registration.
pub unsafe fn register(function: *const FunctionValue) -> ComposeResult<Handle> {
    with_state(|state| {
        let position = position(state).ok_or(OUTSIDE_PASS)?;
        if let Position::Group {
            old: Some(old),
            group,
        } = position
        {
            if state
                .handlers
                .get(old)
                .is_some_and(|entry| std::ptr::eq(entry.function, function))
            {
                let frame = state.frames.last_mut().expect("a frame");
                debug_assert_eq!(frame.group, group);
                let next = state.handlers.get(old).and_then(|entry| entry.next);
                frame.handler_last = Some(old);
                frame.handler_cursor = next;
                return Ok(old);
            }
        }
        Ok(insert(state, position, function))
    })
}

/// Registers the function value at `function` outside any composition, for Rust code that
/// releases the registration with [`release_held`] before the function value ends: how `runApp`
/// registers the element measurer it borrows for its call.
///
/// # Safety
///
/// `function` must point at a function value that lives until [`release_held`].
pub unsafe fn register_held(function: *const FunctionValue) -> Handle {
    with_state(|state| {
        state.handlers.insert(HandlerEntry {
            function,
            owner: Owner::Held,
            next: None,
            tag: 0,
        })
    })
}

/// Releases a registration [`register_held`] made.
pub fn release_held(handle: Handle) {
    with_state(|state| {
        if state
            .handlers
            .get(handle)
            .is_some_and(|entry| entry.owner == Owner::Held)
        {
            state.handlers.remove(handle);
        }
    })
}

/// Where a registration made now goes in `state`, or `None` outside a pass.
fn position(state: &State) -> Option<Position> {
    state.active?;
    if !state.remember_windows.is_empty() {
        return Some(Position::Window);
    }
    match state.frames.last() {
        Some(frame) if frame.kind == FrameKind::Window => Some(Position::Pass),
        Some(frame) => Some(Position::Group {
            group: frame.group,
            old: frame.handler_cursor,
        }),
        None => None,
    }
}

/// Inserts an entry for `function` at `position`, giving its handle: in place of the group's
/// next old entry, which is then released at the end of the pass, or after the last entry the
/// group registered in this run.
fn insert(state: &mut State, position: Position, function: *const FunctionValue) -> Handle {
    match position {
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
            // The replaced entry leaves the group's list, and is released at the pass's end,
            // unless the pass raises while the group is open: a node the error left as it was
            // may still name it, and the group keeps it as it keeps a replaced slot (D13 of
            // `error-returns`, review R5 of `error-unwinding`).
            if let Some(old) = old {
                if let Some(entry) = state.handlers.get_mut(old) {
                    entry.owner = Owner::Released;
                    entry.next = None;
                }
                state.replaced_slots.push((group, state.releases.len()));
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

/// Removes the first entry of the list starting at `head`, giving the next entry: how a removed
/// group and a released slot release their entries in order.
pub(crate) fn take_first(state: &mut State, head: Handle) -> Option<Handle> {
    state.handlers.remove(head).and_then(|entry| entry.next)
}

/// A bitwise copy of the function value `handle` refers to, to call outside the table; `None`
/// for a released handle.
pub fn function(handle: Handle) -> Option<FunctionValue> {
    with_state(|state| {
        state.handlers.get(handle).map(|entry| {
            // SAFETY: a live registration's function value outlives it.
            let function = unsafe { &*entry.function };
            FunctionValue {
                descriptor: function.descriptor,
                environment: function.environment,
            }
        })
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

/// Queues the release of every entry of the owner list starting at `head`, in order, at the end
/// of the pass: the registrations of a `remember` slot whose calculation ran again.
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
