//! The node property setters and handler registration of the toolkit's composables (D3, D10,
//! D17 and D23 of `ui-toolkit`), as Rust functions; task 9.1's `prism_ui_*` entry points
//! decode their C arguments, call these and raise what they return.
//!
//! Each setter checks, in this order, that a pass is running, that it is the running app's
//! (the first pass of an app is adopted as the app's), and that the node is live; then it
//! compares the new value with the node's and invalidates only what changed (the tree's
//! updates). Released handler entries go to the thread's `drops`, which the app drops after
//! the pass.

use crate::error::{
    UiError, UiResult, HANDLER_WITHOUT_APP, NOT_A_MEASURABLE, OUTSIDE_COMPOSITION, OUTSIDE_RUN_APP,
    STALE_NODE,
};
use crate::handle::{HandlerId, NodeId};
use crate::handlers::{self, HandlerKind};
use crate::modifier::ModifierMirror;
use crate::properties::{Alignment, Arrangement, Color, TextStyle};
use crate::runtime;
use crate::thread::{with_state, State};
use crate::tree::UiTree;
use std::borrow::Cow;

/// Runs `update` on the tree once the pass and the node are checked.
fn with_node<R>(node: NodeId, update: impl FnOnce(&mut State) -> UiResult<R>) -> UiResult<R> {
    let active = runtime::active_composition().ok_or(OUTSIDE_COMPOSITION)?;
    with_state(|state| {
        let app = state.app.as_mut().ok_or(OUTSIDE_RUN_APP)?;
        match app.composition {
            Some(composition) if composition != active => return Err(OUTSIDE_RUN_APP),
            Some(_) => {}
            None => app.composition = Some(active),
        }
        if state.tree.node(node).is_none() || node == state.tree.root() {
            return Err(STALE_NODE);
        }
        update(state)
    })
}

fn tree_update(node: NodeId, update: impl FnOnce(&mut UiTree)) -> UiResult<()> {
    with_node(node, |state| {
        update(&mut state.tree);
        Ok(())
    })
}

/// A text's text or a text field's value, from Rust text.
pub fn set_text(node: NodeId, text: &str) -> UiResult<()> {
    tree_update(node, |tree| {
        tree.set_text(node, text);
    })
}

/// `prism_ui_set_text`: a text's text or a text field's value, a string the node shares.
pub fn set_shared_text(node: NodeId, text: prism_runtime::SharedString) -> UiResult<()> {
    tree_update(node, |tree| {
        tree.set_shared_text(node, text);
    })
}

/// `prism_ui_set_text_style`: the `argb` word of a colour and a font size, either
/// unspecified.
pub fn set_text_style(node: NodeId, color: i64, font_size: i64) -> UiResult<()> {
    tree_update(node, |tree| {
        tree.set_text_style(
            node,
            TextStyle {
                color: Color(color),
                font_size,
            },
        );
    })
}

/// `prism_ui_set_arrangement`: an arrangement's code and spacing.
pub fn set_arrangement(node: NodeId, code: i64, space: i64) -> UiResult<()> {
    let arrangement = Arrangement::from_words(code, space)
        .ok_or_else(|| UiError::Misuse(Cow::Owned(format!("unknown arrangement {}", code))))?;
    tree_update(node, |tree| {
        tree.set_arrangement(node, arrangement);
    })
}

/// `prism_ui_set_alignment`: an alignment's code.
pub fn set_alignment(node: NodeId, code: i64) -> UiResult<()> {
    let alignment = Alignment::from_code(code)
        .ok_or_else(|| UiError::Misuse(Cow::Owned(format!("unknown alignment {}", code))))?;
    tree_update(node, |tree| {
        tree.set_alignment(node, alignment);
    })
}

/// `prism_ui_set_content_color`.
pub fn set_content_color(node: NodeId, color: i64) -> UiResult<()> {
    tree_update(node, |tree| {
        tree.set_content_color(node, Color(color));
    })
}

/// `prism_ui_set_enabled`.
pub fn set_enabled(node: NodeId, enabled: bool) -> UiResult<()> {
    tree_update(node, |tree| {
        tree.set_enabled(node, enabled);
    })
}

/// `prism_ui_set_modifier`: decodes the chain, checks that each handler it names is live and
/// of its element's kind, and sets it. The node names those handlers without owning them (D11
/// of `shareable-handlers`).
pub fn set_modifier(node: NodeId, modifier: &ModifierMirror) -> UiResult<()> {
    let chain = modifier.decode();
    for element in chain.as_slice() {
        if let Some(handler) = element.handler() {
            handlers::check(handler, element.handler_kind())?;
        }
    }
    with_node(node, |state| {
        state.tree.set_chain(node, chain.as_slice()).map(|_| ())
    })
}

/// `prism_ui_set_on_value_change`: a text field's handler.
pub fn set_on_value_change(node: NodeId, handler: HandlerId) -> UiResult<()> {
    handlers::check(handler, HandlerKind::Text)?;
    with_node(node, |state| {
        state.tree.set_on_value_change(node, handler);
        Ok(())
    })
}

/// `prism_ui_missing_measurable`: the first position of `node`'s chain whose measurable the
/// node lacks (D14 of `kotlin-collections`); none when no app runs or the node is not in its
/// tree, since nothing measures such a node (a composition of node groups without `runApp`,
/// which `/prism/composer`'s `startNodeGroup` serves too).
pub fn missing_measurable(node: NodeId) -> Option<usize> {
    with_state(|state| {
        state.app.as_ref()?;
        if node == state.tree.root() {
            return None;
        }
        let held = state.tree.node(node)?;
        held.measurables.missing(&held.chain)
    })
}

/// `prism_ui_set_measurable`: gives `node` the measurable `word` of its chain from `position`,
/// a reference it takes, released when the node goes. On a misuse the word is released and the
/// misuse returned. Only an object is a measurable, and only a position the node lacks one
/// at, which the node functions ask for one at a time (`prism_ui_missing_measurable`): anything
/// else would leave the position missing and the node functions making objects for it without
/// end, so it is a misuse that ends the program at once.
pub fn set_measurable(node: NodeId, position: usize, word: u64) -> UiResult<()> {
    if !prism_runtime::word_layout::is_reference(word) {
        return Err(NOT_A_MEASURABLE);
    }
    let result = with_node(node, |state| {
        let held = state.tree.node(node).unwrap();
        if held.measurables.missing(&held.chain) != Some(position) {
            return Err(NOT_A_MEASURABLE);
        }
        let held = state.tree.node_mut(node).unwrap();
        held.measurables.set(position, word);
        // The parent's policy is lent the node's own measurable (D14 of `kotlin-collections`).
        if let Some(parent) = held.parent.filter(|_| position == 0) {
            let parent = state.tree.node_mut(parent).unwrap();
            parent.measurables.mark_children_dirty();
        }
        Ok(())
    });
    if result.is_err() {
        // SAFETY: the word is the reference the caller gave up.
        unsafe { prism_runtime::prism_rt_word_release(word) };
    }
    result
}

/// `prism_ui_set_measure_policy`: a layout node's measure policy (D8 of `layout-primitive`),
/// which the node keeps with its measurement when it is the one it names.
pub fn set_measure_policy(node: NodeId, policy: HandlerId) -> UiResult<()> {
    // A toolkit layout's policy is lent its children's own measurables (owner's decision 1 of
    // `kotlin-collections` after its tasks 5.1 to 5.3).
    let lends_nodes = handlers::check_policy(policy)?;
    with_node(node, |state| {
        state.tree.set_measure_policy(node, policy, lends_nodes);
        Ok(())
    })
}

/// `prism_ui_register_measure_policy`: registers a toolkit layout's policy (lent to this
/// call) during a pass of the running app only, as the toolkit's setters check (D8 of
/// `layout-primitive`, `shared-function-values` D10); otherwise the result is the setters'
/// misuse.
///
/// # Safety
///
/// `policy` must refer to a live non-borrowing function value.
pub unsafe fn register_measure_policy(
    policy: &prism_runtime::FunctionValue,
) -> UiResult<HandlerId> {
    register_policy(policy, HandlerKind::Measure)
}

/// `prism_ui_register_node_measure_policy`: [`register_measure_policy`] for a toolkit
/// layout's policy, which is lent its children's own `NodeMeasurable`s (owner's decision 1 of
/// `kotlin-collections` after its tasks 5.1 to 5.3).
///
/// # Safety
///
/// As [`register_measure_policy`].
pub unsafe fn register_node_measure_policy(
    policy: &prism_runtime::FunctionValue,
) -> UiResult<HandlerId> {
    register_policy(policy, HandlerKind::NodeMeasure)
}

/// Registers the lent `policy`, tagged with `kind`, during a pass of the running app.
///
/// # Safety
///
/// As [`register_measure_policy`].
unsafe fn register_policy(
    policy: &prism_runtime::FunctionValue,
    kind: HandlerKind,
) -> UiResult<HandlerId> {
    match runtime::active_composition() {
        None => Err(OUTSIDE_COMPOSITION),
        Some(active) => with_state(|state| {
            let app = state.app.as_mut().ok_or(OUTSIDE_RUN_APP)?;
            match app.composition {
                Some(composition) if composition != active => Err(OUTSIDE_RUN_APP),
                Some(_) => Ok(()),
                None => {
                    app.composition = Some(active);
                    Ok(())
                }
            }
        }),
    }?;
    let handle = prism_compose::handlers::register(policy).map_err(|_| OUTSIDE_COMPOSITION)?;
    handlers::tag(HandlerId(handle.word()), kind)
}

/// `prism_ui_register_click`, `_toggle`, `_text` and `_layout_modifier`: registers the lent
/// function value `handler` with the group open at the call (or with the running app when
/// called outside a pass, such as in an event handler or `SideEffect`), tags it with `kind`
/// and gives its id (`shared-function-values` D10). Each entry owns a promoting share of
/// `handler` and matches by word. With no app on the thread, the result is `ui misuse:
/// modifier handlers are made only while runApp runs`.
///
/// # Safety
///
/// `handler` must refer to a live non-borrowing function value.
pub unsafe fn register(
    kind: HandlerKind,
    handler: &prism_runtime::FunctionValue,
) -> UiResult<HandlerId> {
    if with_state(|state| state.app.is_none()) {
        return Err(HANDLER_WITHOUT_APP);
    }
    match prism_compose::handlers::register(handler) {
        Ok(handle) => handlers::tag(HandlerId(handle.word()), kind),
        Err(prism_compose::handlers::OUTSIDE_PASS) => {
            let owned = handler.share();
            owned.assert_not_in_frame();
            let id = handlers::register(kind, owned);
            with_state(|state| state.app_handlers.push(id));
            Ok(id)
        }
        Err(_) => Err(HANDLER_WITHOUT_APP),
    }
}

/// `prism_ui_modifier_overflow`: the misuse of a seventeenth element.
pub fn modifier_overflow() -> UiError {
    crate::error::CHAIN_OVERFLOW
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{inline_handler, node_group};
    use crate::thread::{install_tree, release_dropped, RunningApp};
    use prism_compose::test_support::content;
    use prism_compose::{Composition, NodeTree};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn a_setter_outside_any_pass() {
        install_tree(10, 10);
        assert_eq!(set_text(NodeId(1), "a"), Err(OUTSIDE_COMPOSITION));
    }

    #[test]
    fn a_setter_in_a_plain_composition() {
        install_tree(10, 10);
        let seen = Rc::new(RefCell::new(None));
        let result = seen.clone();
        let c = Composition::start(
            Box::new(NodeTree::new()),
            content(move |k| {
                let node = k.start_node_group(1, 4).unwrap();
                *result.borrow_mut() = Some(set_text(NodeId(node.0), "a"));
                k.end_group().unwrap();
            }),
        )
        .unwrap();
        assert_eq!(seen.borrow_mut().take(), Some(Err(OUTSIDE_RUN_APP)));
        // With an app running on the thread, a pass of another composition is still not its.
        with_state(|state| {
            state.app = Some(RunningApp {
                composition: Some(prism_compose::Handle(12345)),
            })
        });
        prism_compose::invalidate(Composition::root_scope(c).unwrap());
        Composition::recompose(c).unwrap();
        assert_eq!(seen.borrow_mut().take(), Some(Err(OUTSIDE_RUN_APP)));
        with_state(|state| state.app = None);
        Composition::dispose(c).unwrap();
    }

    #[test]
    fn a_stale_node_handle_and_unknown_codes() {
        install_tree(10, 10);
        with_state(|state| state.app = Some(RunningApp { composition: None }));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let result = seen.clone();
        let c = Composition::start(
            Box::new(crate::UiApplier),
            content(move |k| {
                let node = node_group(k, 1, 3);
                let mut results = result.borrow_mut();
                results.push(set_text(NodeId(node.0 + (1 << 32)), "a"));
                results.push(set_alignment(node, 99));
                results.push(set_arrangement(node, -1, 0));
                results.push(set_alignment(node, 4));
                k.end_group().unwrap();
            }),
        )
        .unwrap();
        assert_eq!(
            seen.borrow()
                .iter()
                .map(|result| result.as_ref().map_err(UiError::message))
                .collect::<Vec<_>>(),
            [
                Err("ui misuse: stale node handle".to_string()),
                Err("ui misuse: unknown alignment 99".to_string()),
                Err("ui misuse: unknown arrangement -1".to_string()),
                Ok(&()),
            ]
        );
        assert_eq!(
            with_state(|state| state.app.unwrap().composition),
            Some(c),
            "the first pass is adopted as the app's"
        );
        Composition::dispose(c).unwrap();
        release_dropped();
        with_state(|state| state.app = None);
    }

    /// Rule C / D10 of `shared-function-values`: registering needs a running app, succeeds
    /// both during a pass (group-owned) and outside a pass while an app runs (app-owned), and
    /// a registration has one kind.
    #[test]
    fn registering_needs_an_app() {
        install_tree(10, 10);
        let function = inline_handler(1);
        assert_eq!(
            unsafe { register(HandlerKind::Click, &function) },
            Err(HANDLER_WITHOUT_APP)
        );
        with_state(|state| state.app = Some(RunningApp { composition: None }));
        let held = unsafe { register(HandlerKind::Click, &function) }.unwrap();
        assert!(handlers::is_live(held));
        let c = Composition::start(
            Box::new(NodeTree::new()),
            content({
                let borrowed = function.borrowed();
                move |_| {
                    let a = unsafe { register(HandlerKind::Click, &borrowed) }.unwrap();
                    assert_eq!(
                        handlers::tag(a, HandlerKind::Toggle),
                        Err(crate::error::HANDLER_OF_ANOTHER_TYPE)
                    );
                }
            }),
        )
        .unwrap();
        Composition::dispose(c).unwrap();
        let app_handlers = with_state(|state| {
            state.app = None;
            std::mem::take(&mut state.app_handlers)
        });
        for handler in app_handlers {
            handlers::release(handler);
        }
        unsafe { function.release() };
        release_dropped();
    }
}
