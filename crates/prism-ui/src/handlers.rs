//! Handlers as the UI names them (D12 of `composable-arguments-outlive`): the handlers of
//! `clickable`, `toggleable` and text fields, the measure policies of layout nodes (D8 of
//! `layout-primitive`) and the steps of `Modifier.layout` (D3 of `layout-in-prism`) are
//! registrations of function values that outlive them, entries of the compose runtime's
//! registration table named by [`HandlerId`]s, the handles' words.
//!
//! The UI keeps no table and owns no handler: the group that made a registration owns it
//! (compose, "Handlers Belong to the Group That Made Them"), and a node only names it, so
//! any number of nodes may name one handler, whatever its captures. Registering one for the UI sets its
//! entry's tag to its kind, so a handler of another kind given to a modifier is a misuse; a
//! node given a released handler is `stale modifier handler`. The UI calls a handler by copying
//! its function value out of the compose table, and lets go of every borrow before it calls
//! (D2 of `ui-toolkit`).

use crate::error::{UiResult, HANDLER_OF_ANOTHER_TYPE, STALE_HANDLER};
use crate::handle::HandlerId;
use prism_compose::Handle;
use prism_runtime::FunctionValue;

/// The type of a handler, the tag of its entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandlerKind {
    /// `() -> Unit`, of `clickable`.
    Click,
    /// `(Bool) -> Unit`, of `toggleable`.
    Toggle,
    /// `(String) -> Unit`, of a text field.
    Text,
    /// `MeasureScope.(&List<Measurable>, Constraints) -> MeasureResult`, a node's measure
    /// policy (D8 of `layout-primitive`).
    Measure,
    /// `MeasureScope.(Measurable, Constraints) -> MeasureResult`, the step of a
    /// `Modifier.layout` (D3 of `layout-in-prism`).
    LayoutModifier,
    /// `MeasureScope.(&ModifierElement, Measurable, Constraints) -> MeasureResult`, the
    /// element measurer of `/prism/compose/ui` (D2 of `layout-in-prism`).
    ElementMeasurer,
    /// `MeasureScope.(&List<NodeMeasurable>, Constraints) -> MeasureResult`, the measure
    /// policy of a toolkit layout (`Box`, `Row`, `Column`, `Surface`, `Spacer`), which is lent
    /// each child's own `NodeMeasurable` and never a node without one (owner's decision 1 of
    /// `kotlin-collections` after its tasks 5.1 to 5.3): its loops read a child's node with no
    /// cast.
    NodeMeasure,
}

impl HandlerKind {
    /// The tag of the kind's entries, never 0.
    fn tag(self) -> u8 {
        match self {
            HandlerKind::Click => 1,
            HandlerKind::Toggle => 2,
            HandlerKind::Text => 3,
            HandlerKind::Measure => 4,
            HandlerKind::LayoutModifier => 5,
            HandlerKind::ElementMeasurer => 6,
            HandlerKind::NodeMeasure => 7,
        }
    }
}

/// Tags the live handler `id` with `kind`, giving `id`: a handler tagged with another kind is
/// `a handler of another type was given to a modifier`, a released one `stale modifier
/// handler`.
pub fn tag(id: HandlerId, kind: HandlerKind) -> UiResult<HandlerId> {
    match prism_compose::handlers::set_tag(Handle(id.0), kind.tag()) {
        Some(tag) if tag == kind.tag() => Ok(id),
        Some(_) => Err(HANDLER_OF_ANOTHER_TYPE),
        None => Err(STALE_HANDLER),
    }
}

/// Checks that `id` names a live handler of `kind`, as a node given it requires.
pub fn check(id: HandlerId, kind: HandlerKind) -> UiResult<()> {
    match prism_compose::handlers::tag(Handle(id.0)) {
        Some(tag) if tag == kind.tag() || tag == 0 => Ok(()),
        Some(_) => Err(HANDLER_OF_ANOTHER_TYPE),
        None => Err(STALE_HANDLER),
    }
}

/// Checks that `id` names a live measure policy, and gives whether it is a toolkit layout's
/// ([`HandlerKind::NodeMeasure`]), lent only its children's own measurables.
pub fn check_policy(id: HandlerId) -> UiResult<bool> {
    match prism_compose::handlers::tag(Handle(id.0)) {
        Some(tag) if tag == HandlerKind::NodeMeasure.tag() => Ok(true),
        Some(tag) if tag == HandlerKind::Measure.tag() || tag == 0 => Ok(false),
        Some(_) => Err(HANDLER_OF_ANOTHER_TYPE),
        None => Err(STALE_HANDLER),
    }
}

/// A bitwise copy of the function value of the live handler `id`, to call with no borrow
/// held; the compose table keeps owning it.
pub fn function(id: HandlerId) -> Option<FunctionValue> {
    prism_compose::handlers::function(Handle(id.0))
}

/// Whether `id` names a live handler.
pub fn is_live(id: HandlerId) -> bool {
    prism_compose::handlers::is_live(Handle(id.0))
}

/// Registers `function`, a function value the UI takes, as a handler of `kind` held outside
/// any composition: for Rust tests and [`crate::test_support`], which build handlers that
/// program code would register. The UI keeps the function value until [`release`] releases the
/// registration and drops it.
pub fn register(kind: HandlerKind, function: FunctionValue) -> HandlerId {
    let function = Box::new(function);
    // SAFETY: the boxed function value lives until `release` drops it, after the registration.
    let handle = unsafe { prism_compose::handlers::register_held(&*function) };
    let id = HandlerId(handle.word());
    HELD.with(|held| held.borrow_mut().push((id, function)));
    tag(id, kind).expect("a handler just registered");
    id
}

/// Releases a handler [`register`] made, and drops its function value.
pub fn release(id: HandlerId) {
    prism_compose::handlers::release_held(Handle(id.0));
    let function = HELD.with(|held| {
        let mut held = held.borrow_mut();
        let index = held.iter().position(|(held, _)| *held == id)?;
        Some(held.swap_remove(index).1)
    });
    if let Some(function) = function {
        // SAFETY: the UI owned the function value, and no registration refers to it any more.
        unsafe { function.release() }
    }
}

thread_local! {
    /// The function values of the handlers [`register`] made, with their ids.
    static HELD: std::cell::RefCell<Vec<(HandlerId, Box<FunctionValue>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Drops the function values in `drops`, emptying it and keeping its capacity: what every
/// caller does once it no longer borrows any state.
pub fn release_functions(drops: &mut Vec<FunctionValue>) {
    for function in drops.drain(..) {
        // SAFETY: every value in `drops` is owned by the caller and dropped once.
        unsafe { function.release() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{drops, handler, inline_handler, reset_drops};

    /// ui, "Toolkit Handler Misuse": a handler tagged with one kind is not another's, and a
    /// released one is stale.
    #[test]
    fn handlers_are_tagged_with_their_kind() {
        reset_drops();
        let id = register(HandlerKind::Click, handler("a", || {}));
        assert_eq!(check(id, HandlerKind::Click), Ok(()));
        assert_eq!(tag(id, HandlerKind::Click), Ok(id));
        assert_eq!(tag(id, HandlerKind::Toggle), Err(HANDLER_OF_ANOTHER_TYPE));
        assert_eq!(check(id, HandlerKind::Toggle), Err(HANDLER_OF_ANOTHER_TYPE));
        assert!(is_live(id));
        release(id);
        assert_eq!(drops(), ["drop a"]);
        assert!(!is_live(id));
        assert_eq!(check(id, HandlerKind::Click), Err(STALE_HANDLER));
        assert!(function(id).is_none());
    }

    /// One handler may be named by any number of nodes: its function value is copied out,
    /// never taken.
    #[test]
    fn a_handler_is_copied_out_to_call() {
        let id = register(HandlerKind::Click, inline_handler(5));
        let a = function(id).unwrap();
        let b = function(id).unwrap();
        assert_eq!(a, b);
        release(id);
    }
}
