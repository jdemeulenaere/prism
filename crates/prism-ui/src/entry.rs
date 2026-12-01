//! The `extern "C"` entry points of the UI toolkit (D2, D3, D15, D17 and D23 of `ui-toolkit`),
//! each listed in [`crate::UI_FUNCTIONS`] with its machine signature.
//!
//! Each is a thin wrapper over the Rust API ([`crate::setters`], [`crate::app`]) that decodes
//! its words and addresses and turns an error into the runtime error it names, without a
//! location: an entry point has none. Node and handler handles are one-word intrinsic structs,
//! passed as their words; strings and modifiers are passed by address and borrowed; function
//! values passed by address are taken over, as a Prism callee owns a value moved into it.

use crate::app::run_app;
use crate::error::{raise, UiResult};
use crate::handle::{HandlerId, NodeId};
use crate::handlers::HandlerKind;
use crate::layout::{self, Position};
use crate::modifier::ModifierMirror;
use crate::runtime::{
    narrow, AlignmentMirror, ConstraintsMirror, LinePropertiesMirror, MeasuredChildMirror,
    MeasuredSizeMirror, ParentDataMirror,
};
use crate::setters;
use crate::thread::with_state;
use prism_runtime::{SharedString, StringView};

/// The value of `result`, or the runtime error it holds.
fn or_raise<T>(result: UiResult<T>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => raise(&error),
    }
}

/// Sets a text's text or a text field's value.
///
/// # Safety
///
/// `text` must be the address of a place holding a live string (a `&String`), which the
/// caller keeps: the node takes a reference of its own when it keeps it.
#[no_mangle]
pub unsafe extern "C" fn prism_ui_set_text(node: u64, text: *const *const u8) {
    or_raise(setters::set_shared_text(
        NodeId(node),
        SharedString::from_borrowed(*text),
    ))
}

/// Sets a node's text style: a colour's `argb` word and a font size, either unspecified.
#[no_mangle]
pub extern "C" fn prism_ui_set_text_style(node: u64, color: i64, font_size: i32) {
    let font_size = i64::from(font_size);
    or_raise(setters::set_text_style(NodeId(node), color, font_size))
}

/// Sets a node's modifier chain.
///
/// # Safety
///
/// `modifier` must point at a `Modifier`.
#[no_mangle]
pub unsafe extern "C" fn prism_ui_set_modifier(node: u64, modifier: *const u8) {
    let modifier = &*(modifier as *const ModifierMirror);
    or_raise(setters::set_modifier(NodeId(node), modifier))
}

/// Sets a row's or column's arrangement: its code and spacing.
#[no_mangle]
pub extern "C" fn prism_ui_set_arrangement(node: u64, code: i32, space: i32) {
    let code = i64::from(code);
    let space = i64::from(space);
    or_raise(setters::set_arrangement(NodeId(node), code, space))
}

/// Sets a box's, row's or column's alignment code.
#[no_mangle]
pub extern "C" fn prism_ui_set_alignment(node: u64, code: i32) {
    let code = i64::from(code);
    or_raise(setters::set_alignment(NodeId(node), code))
}

/// Sets a node's content colour.
#[no_mangle]
pub extern "C" fn prism_ui_set_content_color(node: u64, color: i64) {
    or_raise(setters::set_content_color(NodeId(node), color))
}

/// Sets whether a text field is enabled.
#[no_mangle]
pub extern "C" fn prism_ui_set_enabled(node: u64, enabled: u8) {
    or_raise(setters::set_enabled(NodeId(node), enabled != 0))
}

/// Gives a text field its value-change handler.
#[no_mangle]
pub extern "C" fn prism_ui_set_on_value_change(node: u64, handler: u64) {
    or_raise(setters::set_on_value_change(
        NodeId(node),
        HandlerId(handler),
    ))
}

/// Registers a `clickable`'s lent `() -> Unit` handler (closure object reference) and gives
/// its id (`shared-function-values` D10).
///
/// # Safety
///
/// `handler` must refer to a live non-borrowing `() -> Unit` closure object.
#[no_mangle]
pub unsafe extern "C" fn prism_ui_register_click(handler: *mut u8) -> u64 {
    let function = prism_runtime::FunctionValue::from_reference(handler);
    or_raise(setters::register(HandlerKind::Click, &function)).word()
}

/// Registers a `toggleable`'s lent `(Bool) -> Unit` handler and gives its id.
///
/// # Safety
///
/// As [`prism_ui_register_click`].
#[no_mangle]
pub unsafe extern "C" fn prism_ui_register_toggle(handler: *mut u8) -> u64 {
    let function = prism_runtime::FunctionValue::from_reference(handler);
    or_raise(setters::register(HandlerKind::Toggle, &function)).word()
}

/// Registers a text field's lent `(String) -> Unit` handler and gives its id.
///
/// # Safety
///
/// As [`prism_ui_register_click`].
#[no_mangle]
pub unsafe extern "C" fn prism_ui_register_text(handler: *mut u8) -> u64 {
    let function = prism_runtime::FunctionValue::from_reference(handler);
    or_raise(setters::register(HandlerKind::Text, &function)).word()
}

/// Ends the program: a seventeenth element was appended to a modifier chain.
#[no_mangle]
pub extern "C" fn prism_ui_modifier_overflow() -> ! {
    raise(&setters::modifier_overflow())
}

/// Registers a layout's lent measure policy and gives its id (D8 of `layout-primitive`).
///
/// # Safety
///
/// As [`prism_ui_register_click`].
#[no_mangle]
pub unsafe extern "C" fn prism_ui_register_measure_policy(policy: *mut u8) -> u64 {
    let function = prism_runtime::FunctionValue::from_reference(policy);
    or_raise(setters::register_measure_policy(&function)).word()
}

/// Registers a toolkit layout's lent measure policy, lent its children's own `NodeMeasurable`s,
/// and gives its id (owner's decision 1 of `kotlin-collections` after its tasks 5.1 to 5.3).
///
/// # Safety
///
/// As [`prism_ui_register_click`].
#[no_mangle]
pub unsafe extern "C" fn prism_ui_register_node_measure_policy(policy: *mut u8) -> u64 {
    let function = prism_runtime::FunctionValue::from_reference(policy);
    or_raise(setters::register_node_measure_policy(&function)).word()
}

/// Registers a `Modifier.layout`'s lent step and gives its id (D3 of `layout-in-prism`).
///
/// # Safety
///
/// As [`prism_ui_register_click`].
#[no_mangle]
pub unsafe extern "C" fn prism_ui_register_layout_modifier(step: *mut u8) -> u64 {
    let function = prism_runtime::FunctionValue::from_reference(step);
    or_raise(setters::register(HandlerKind::LayoutModifier, &function)).word()
}

/// Gives a layout node its measure policy.
#[no_mangle]
pub extern "C" fn prism_ui_set_measure_policy(node: u64, policy: u64) {
    or_raise(setters::set_measure_policy(NodeId(node), HandlerId(policy)))
}

/// `Measurable.measure(constraints)`: measures a child of the running policy's node, or the
/// rest of the running step's chain, and writes its size to `result` (D6 of
/// `layout-primitive`).
///
/// # Safety
///
/// `result` must point at storage for a `MeasuredSize`, and `constraints` at a `Constraints`.
#[no_mangle]
pub unsafe extern "C" fn prism_ui_measure(
    result: *mut MeasuredSizeMirror,
    node: u64,
    element: i32,
    constraints: *const ConstraintsMirror,
) {
    let element = element as u64;
    let position = Position::of_words(node, element);
    let size = or_raise(layout::measure_position(position, (*constraints).into()));
    result.write(MeasuredSizeMirror {
        width: narrow(size.width),
        height: narrow(size.height),
    });
}

/// The first position of `node`'s chain whose measurable the node lacks, or -1: the node
/// functions of `/prism/compose/ui` make one for each (D14 of `kotlin-collections`).
#[no_mangle]
pub extern "C" fn prism_ui_missing_measurable(node: u64) -> i32 {
    setters::missing_measurable(NodeId(node)).map_or(-1, |position| position as i32)
}

/// Gives `node` the measurable of its chain from `element`: `measurable`, a `NodeMeasurable`
/// passed by value as every class value is, whose reference it takes and holds until it goes.
#[no_mangle]
pub extern "C" fn prism_ui_set_measurable(node: u64, element: i32, measurable: u64) {
    let position = usize::try_from(element).unwrap_or(usize::MAX);
    or_raise(setters::set_measurable(NodeId(node), position, measurable))
}

/// The size and own alignment of a child measured by the running policy, which a container's
/// placement block reads in one call (D9 and D25 of `layout-primitive`).
///
/// # Safety
///
/// `result` must point at storage for a `MeasuredChild`.
#[no_mangle]
pub unsafe extern "C" fn prism_ui_measured(result: *mut MeasuredChildMirror, node: u64) {
    let (size, alignment) = or_raise(layout::measured_child(NodeId(node)));
    result.write(MeasuredChildMirror {
        width: narrow(size.width),
        height: narrow(size.height),
        alignment: alignment.map_or(-1, |alignment| narrow(alignment.code())),
    });
}

/// The start of `layout(width, height) { ... }` in the measurement of `node` from `element`.
#[no_mangle]
pub extern "C" fn prism_ui_begin_placement(node: u64, element: i32, width: i32, height: i32) {
    let element = element as u64;
    let width = i64::from(width);
    let height = i64::from(height);
    or_raise(layout::begin_placement(
        Position::of_words(node, element),
        width,
        height,
    ))
}

/// The end of `layout`'s placement block.
#[no_mangle]
pub extern "C" fn prism_ui_end_placement(node: u64, element: i32) {
    let element = element as u64;
    or_raise(layout::end_placement(Position::of_words(node, element)))
}

/// `Placeable.place(x, y)` in the placement block of the measurement of `parent` from
/// `parent_element`.
#[no_mangle]
pub extern "C" fn prism_ui_place(
    parent: u64,
    parent_element: i32,
    child: u64,
    child_element: i32,
    x: i32,
    y: i32,
) {
    let parent_element = parent_element as u64;
    let child_element = child_element as u64;
    let x = i64::from(x);
    let y = i64::from(y);
    or_raise(layout::place(
        Position::of_words(parent, parent_element),
        Position::of_words(child, child_element),
        x,
        y,
    ))
}

/// A built-in step's `layout(width, height) { rest.place(x, y) }`, in one call.
#[no_mangle]
pub extern "C" fn prism_ui_layout_rest(
    node: u64,
    element: i32,
    width: i32,
    height: i32,
    x: i32,
    y: i32,
) {
    let element = element as u64;
    let width = i64::from(width);
    let height = i64::from(height);
    let x = i64::from(x);
    let y = i64::from(y);
    or_raise(layout::layout_rest(
        Position::of_words(node, element),
        width,
        height,
        x,
        y,
    ))
}

/// A row's or column's arrangement and alignment, as its policy reads them in one call.
///
/// # Safety
///
/// `result` must point at storage for a `LineProperties`.
#[no_mangle]
pub unsafe extern "C" fn prism_ui_line_properties(result: *mut LinePropertiesMirror, node: u64) {
    let (arrangement, alignment) = or_raise(layout::line_properties(NodeId(node)));
    let (code, space) = arrangement.words();
    result.write(LinePropertiesMirror {
        code: narrow(code),
        space: narrow(space),
        alignment: narrow(alignment.code()),
    });
}

/// A box's, row's or column's alignment, as its policy reads it.
///
/// # Safety
///
/// `result` must point at storage for an `Alignment`.
#[no_mangle]
pub unsafe extern "C" fn prism_ui_alignment(result: *mut AlignmentMirror, node: u64) {
    let alignment = or_raise(layout::alignment(NodeId(node)));
    result.write(AlignmentMirror {
        code: narrow(alignment.code()),
    });
}

/// A child's parent data: its first `weight` and `fill`, and its first `align`.
///
/// # Safety
///
/// `result` must point at storage for a `ParentData`.
#[no_mangle]
pub unsafe extern "C" fn prism_ui_parent_data(result: *mut ParentDataMirror, node: u64) {
    let (weight, fill, alignment) = or_raise(layout::parent_data(NodeId(node)));
    result.write(ParentDataMirror {
        weight,
        alignment: alignment.map_or(-1, |alignment| narrow(alignment.code())),
        fill: fill as u8,
    });
}

/// Runs an app titled `title` of `width` × `height` composing `content`, `runApp`'s composable
/// content, which its composition takes and calls with the composer and the force bit (D4 of
/// `compose-library-in-prism`, D13 of `composable-arguments-outlive`), measuring its layout
/// modifiers with the function value at `element_measurer`, borrowed for the call (D2 of
/// `layout-in-prism`), and returns when its events end.
///
/// # Safety
///
/// `title` must be the address of a place holding a live string, `content` a live
/// `compose () -> Unit` function value lent to this call (taken via
/// [`FunctionValue::share_for_keeper`]), and `element_measurer` a function value that outlives
/// the call.
#[no_mangle]
pub unsafe extern "C" fn prism_ui_run_app(
    title: *const *const u8,
    width: i32,
    height: i32,
    content: *mut u8,
    element_measurer: *mut u8,
    list_maker: *mut u8,
) {
    let width = i64::from(width);
    let height = i64::from(height);
    let content = prism_runtime::FunctionValue::share_for_keeper(content);
    let content = prism_compose::RootContent::Composable(content);
    // Held for the call, owning a share: the app releases the registration when it ends.
    let element_measurer_fn =
        prism_runtime::FunctionValue::from_reference(element_measurer).share();
    let element_measurer =
        HandlerId(prism_compose::handlers::register_held(element_measurer_fn).word());
    // The maker of the lists measure policies are lent (D14 of `kotlin-collections`), held
    // likewise; given to the app only when no app runs, and let go here if none started.
    if !list_maker.is_null()
        && with_state(|state| state.app.is_none() && state.layout.list_maker.is_none())
    {
        let list_maker_fn = prism_runtime::FunctionValue::from_reference(list_maker).share();
        let maker = HandlerId(prism_compose::handlers::register_held(list_maker_fn).word());
        with_state(|state| state.layout.list_maker = Some(maker));
    }
    let result = run_app(
        &StringView::of(*title).to_text(),
        width,
        height,
        content,
        element_measurer,
    );
    if result.is_err() && with_state(|state| state.app.is_none()) {
        if let Some(maker) = with_state(|state| state.layout.release_list_maker()) {
            crate::handlers::release(maker);
        }
    }
    or_raise(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::host::{Host, HostEvent};
    use crate::test_support::{inline_handler, run_in_child};
    use crate::text::FixedAdvanceMetrics;
    use prism_compose::test_support::content;
    use prism_runtime::FunctionValue;
    use std::cell::Cell;
    use std::rc::Rc;

    struct NoEvents;

    impl Host for NoEvents {
        fn size(&self) -> (i64, i64) {
            (100, 100)
        }

        fn next_event(&mut self) -> Option<HostEvent> {
            None
        }

        fn present(&mut self, _list: &crate::draw::DisplayList) {}
    }

    fn stderr(output: &std::process::Output) -> String {
        assert_eq!(output.status.code(), Some(101));
        String::from_utf8_lossy(&output.stderr).into_owned()
    }

    /// The scenario "A stale node handle": the text setter, during a pass of an app, given a
    /// released node.
    fn stale_node_in_child() -> ! {
        let released = Rc::new(Cell::new(None));
        let seen = released.clone();
        let pass = Rc::new(Cell::new(0));
        let content = content(move |k| {
            pass.set(pass.get() + 1);
            if pass.get() == 1 {
                let node = k.start_node_group(1, 4).unwrap();
                seen.set(Some(node.0));
                k.end_group().unwrap();
            } else {
                let text = SharedString::new("a");
                let place = text.reference() as *const u8;
                unsafe { prism_ui_set_text(seen.get().unwrap(), &place) };
            }
        });
        let mut app =
            App::start(Box::new(NoEvents), Box::new(FixedAdvanceMetrics), content).unwrap();
        // The second pass stops starting the node group, whose node is released at its end,
        // and the third uses the handle.
        let root = prism_compose::Composition::root_scope(app.composition()).unwrap();
        prism_compose::invalidate(root);
        app.settle().unwrap();
        assert!(released.get().is_some());
        prism_compose::invalidate(root);
        let _ = app.settle();
        unreachable!("the setter ends the program")
    }

    #[test]
    fn a_stale_node_handle() {
        let output = run_in_child("entry::tests::a_stale_node_handle", stale_node_in_child);
        assert_eq!(stderr(&output), "panic: ui misuse: stale node handle\n");
    }

    fn unknown_kind_in_child() -> ! {
        let content = content(|k| {
            k.start_node_group(1, 42).unwrap();
        });
        let _ = App::start(Box::new(NoEvents), Box::new(FixedAdvanceMetrics), content);
        unreachable!("the applier ends the program")
    }

    #[test]
    fn an_unknown_node_kind() {
        let output = run_in_child("entry::tests::an_unknown_node_kind", unknown_kind_in_child);
        assert_eq!(stderr(&output), "panic: ui misuse: unknown node kind 42\n");
    }

    fn outside_composition_in_child() -> ! {
        prism_ui_set_text_style(1, 0, 16);
        unreachable!()
    }

    #[test]
    fn a_node_property_set_outside_composition() {
        let output = run_in_child(
            "entry::tests::a_node_property_set_outside_composition",
            outside_composition_in_child,
        );
        assert_eq!(
            stderr(&output),
            "panic: ui misuse: node property set outside composition\n"
        );
    }

    fn register_without_app_in_child() -> ! {
        let handler = inline_handler(0);
        unsafe { prism_ui_register_click(handler.reference) };
        unreachable!()
    }

    #[test]
    fn registering_with_no_app() {
        let output = run_in_child(
            "entry::tests::registering_with_no_app",
            register_without_app_in_child,
        );
        assert_eq!(
            stderr(&output),
            "panic: ui misuse: modifier handlers are made only while runApp runs\n"
        );
    }

    fn overflow_in_child() -> ! {
        prism_ui_modifier_overflow()
    }

    #[test]
    fn a_seventeenth_element() {
        let output = run_in_child("entry::tests::a_seventeenth_element", overflow_in_child);
        assert_eq!(
            stderr(&output),
            "panic: ui misuse: a modifier chain holds more than 16 elements\n"
        );
    }

    fn no_host_in_child() -> ! {
        crate::host::configure(crate::host::HostConfiguration::None);
        let title = SharedString::new("Prism");
        let prism_compose::RootContent::Composable(content) =
            prism_compose::test_support::composable_content(|_, _| {})
        else {
            unreachable!()
        };
        // Given up by value, as `runApp` gives its content.
        let content = std::mem::ManuallyDrop::new(content);
        let steps = crate::test_support::element_measurer();
        unsafe {
            prism_ui_run_app(
                &(title.reference() as *const u8),
                10,
                10,
                content.reference,
                steps.reference,
                std::ptr::null_mut(),
            )
        };
        unreachable!()
    }

    #[test]
    fn no_window_and_no_headless_mode() {
        let output = run_in_child(
            "entry::tests::no_window_and_no_headless_mode",
            no_host_in_child,
        );
        assert_eq!(
            stderr(&output),
            "panic: ui misuse: no window system is available; run with --headless\n"
        );
    }

    /// D10 of `shareable-handlers`: an id is the handle's word, so two ids are equal exactly
    /// when they name one handler.
    #[test]
    fn handler_ids_are_handle_words() {
        let a = crate::handlers::register(HandlerKind::Click, inline_handler(3));
        let b = crate::handlers::register(HandlerKind::Click, inline_handler(3));
        assert_ne!(a, b, "two registrations are two handlers");
        crate::handlers::release(a);
        crate::handlers::release(b);
    }

    /// The scenario "Measuring with no layout running": the measure entry point, called by a
    /// click handler of a running app with a child of a laid-out column.
    fn measure_outside_layout_in_child() -> ! {
        use crate::test_support::{clickable, node_group, registered};
        let child = Rc::new(Cell::new(0u64));
        let seen = child.clone();
        let content = content(move |k| {
            let column = node_group(k, 1, 1);
            let text = node_group(k, 2, 4);
            setters::set_text(text, "a").unwrap();
            seen.set(text.word());
            k.end_group().unwrap();
            let target = child.clone();
            let probe = crate::test_support::handler("measure", move || {
                let constraints = crate::runtime::ConstraintsMirror::from(
                    crate::geometry::Constraints::up_to(100, 100),
                );
                let mut placeable = std::mem::MaybeUninit::uninit();
                unsafe { prism_ui_measure(placeable.as_mut_ptr(), target.get(), 0, &constraints) };
            });
            let handler = registered(HandlerKind::Click, probe).unwrap();
            let chain = ModifierMirror::encode(&[
                crate::test_support::size(100, 100),
                clickable(handler, true, None),
            ]);
            setters::set_modifier(column, &chain).unwrap();
            k.end_group().unwrap();
        });
        let mut app =
            App::start(Box::new(NoEvents), Box::new(FixedAdvanceMetrics), content).unwrap();
        app.settle().unwrap();
        app.handle(HostEvent::Press(50, 50)).unwrap();
        app.handle(HostEvent::Release(50, 50)).unwrap();
        unreachable!("the entry point ends the program")
    }

    #[test]
    fn measuring_with_no_layout_running() {
        let output = run_in_child(
            "entry::tests::measuring_with_no_layout_running",
            measure_outside_layout_in_child,
        );
        assert_eq!(
            stderr(&output),
            "panic: ui misuse: a measurable was measured outside its parent's measure policy\n"
        );
    }

    /// The scenario "A policy that never calls layout": a policy that measures its child and
    /// returns.
    fn no_layout_in_child() -> ! {
        use crate::node::NodeKind;
        use crate::test_support::{probe_policy, TreeBuilder};
        let mut b = TreeBuilder::new(100, 100);
        let root = b.root();
        let node = b.add(root, NodeKind::Layout);
        b.text(node, "a");
        b.set_policy(
            node,
            probe_policy(|_, measurables, c| {
                crate::layout::measure_child(NodeId(measurables[0].node), c).unwrap()
            }),
        );
        b.lay_out();
        unreachable!("the layout pass ends the program")
    }

    #[test]
    fn a_policy_that_never_calls_layout() {
        let output = run_in_child(
            "entry::tests::a_policy_that_never_calls_layout",
            no_layout_in_child,
        );
        assert_eq!(
            stderr(&output),
            "panic: ui misuse: a measure policy returned without calling layout\n"
        );
    }
}
