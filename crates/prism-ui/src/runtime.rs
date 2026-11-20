//! What this crate takes from `prism-runtime` and `prism-compose` for running program code:
//! calling handler function values with their closure code signatures, their keepability,
//! duplicates and environment equality (D9 of `compose-transform`), the composition of the
//! thread's active pass, running a handler as one of a composition (D12 of `state-handles`),
//! and writing to the program's output. One place for these seams, so that the rest of the
//! crate does not depend on how the two runtimes spell them.

use crate::geometry::Constraints;
use crate::modifier::ElementMirror;
use prism_compose::Handle;
use prism_runtime::errors::ErrorWord;
use prism_runtime::{FunctionValue, SharedString};

/// Calls a `() -> Unit` function value, giving the error word it returns (D12 of
/// `error-returns`): every call of program code here does.
///
/// # Safety
///
/// `function` must be a live function value of type `() -> Unit`.
pub unsafe fn call_unit(function: &FunctionValue) -> ErrorWord {
    function.call_unit()
}

/// Calls a `(Bool) -> Unit` function value with `value`.
///
/// # Safety
///
/// `function` must be a live function value of type `(Bool) -> Unit`.
pub unsafe fn call_with_bool(function: &FunctionValue, value: bool) -> ErrorWord {
    function.call_with_bool(value)
}

/// Calls a `(String) -> Unit` function value with `value`, which the callee is lent and which
/// is released once the call returned.
///
/// # Safety
///
/// `function` must be a live function value of type `(String) -> Unit`.
pub unsafe fn call_with_string(function: &FunctionValue, value: SharedString) -> ErrorWord {
    function.call_with_string(value)
}

/// `MeasureScope` of `/prism/compose/ui` as generated code lays it out: its node's word and the
/// chain position it measures from (D5 of `layout-in-prism`). An `Int` field is an `i32` (D10
/// of `numeric-tower`), and the fields are in the order generated code places them: by
/// decreasing alignment, then as declared.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeasureScopeMirror {
    pub node: u64,
    pub element: i32,
}

/// `Constraints` of `/prism/compose/ui`: `minWidth`, `maxWidth`, `minHeight`, `maxHeight`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConstraintsMirror {
    pub min_width: i32,
    pub max_width: i32,
    pub min_height: i32,
    pub max_height: i32,
}

/// An `Int` of the layout pass's `i64` arithmetic, at the boundary: clamped to `Int`'s range,
/// which positions and sizes already are (the `ui` spec, "Layout Sizes and Positions Are
/// Bounded").
pub fn narrow(value: i64) -> i32 {
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

impl From<Constraints> for ConstraintsMirror {
    fn from(c: Constraints) -> ConstraintsMirror {
        ConstraintsMirror {
            min_width: narrow(c.min_width),
            max_width: narrow(c.max_width),
            min_height: narrow(c.min_height),
            max_height: narrow(c.max_height),
        }
    }
}

impl From<ConstraintsMirror> for Constraints {
    /// `Constraints.Infinity`, the largest `Int`, is the layout pass's unbounded maximum.
    fn from(c: ConstraintsMirror) -> Constraints {
        let widen = |value: i32| {
            if value == i32::MAX {
                crate::geometry::UNBOUNDED
            } else {
                i64::from(value)
            }
        };
        Constraints {
            min_width: widen(c.min_width),
            max_width: widen(c.max_width),
            min_height: widen(c.min_height),
            max_height: widen(c.max_height),
        }
    }
}

/// `MeasuredSize` of `/prism/compose/ui/measurable`: the `width` and `height` a measurement
/// gave.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeasuredSizeMirror {
    pub width: i32,
    pub height: i32,
}

/// `MeasureResult`: `width`, `height`, `node` and `element`, laid out node first.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MeasureResultMirror {
    pub node: u64,
    pub width: i32,
    pub height: i32,
    pub element: i32,
}

/// `LineProperties` of `/prism/compose/layout`: a row's or column's arrangement (`code` and
/// `space`) and alignment, read in one call by its policy.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinePropertiesMirror {
    pub code: i32,
    pub space: i32,
    pub alignment: i32,
}

/// `MeasuredChild` of `/prism/compose/ui`: a child's measured `width` and `height` and its own
/// alignment code (-1 for none), read in one call by a container's placement block.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeasuredChildMirror {
    pub width: i32,
    pub height: i32,
    pub alignment: i32,
}

/// `Alignment` of `/prism/compose/ui`: `code`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlignmentMirror {
    pub code: i32,
}

/// `ParentData` of `/prism/compose/ui`: `weight` (0.0 for none), `alignment` (-1 for none)
/// and `fill`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParentDataMirror {
    pub weight: f64,
    pub alignment: i32,
    pub fill: u8,
}

/// Calls a measure policy with its scope, its measurables and its constraints, and gives its
/// result (D8 of `layout-primitive`).
///
/// # Safety
///
/// `function` must be a live function value of type `MeasureScope.(&List<Measurable>,
/// Constraints) -> MeasureResult`, and `list` must hold a live `ArrayList<Measurable>`, untouched
/// during the call (D14 of `kotlin-collections`), or 0 for the Rust tests' policies.
pub unsafe fn call_measure_policy(
    function: &FunctionValue,
    scope: &MeasureScopeMirror,
    list: &u64,
    constraints: &ConstraintsMirror,
) -> (MeasureResultMirror, ErrorWord) {
    let mut result = MeasureResultMirror::default();
    let error = function.call_with_addresses(
        (&mut result as *mut MeasureResultMirror).cast(),
        (scope as *const MeasureScopeMirror).cast(),
        (list as *const u64).cast(),
        (constraints as *const ConstraintsMirror).cast(),
    );
    (result, error)
}

/// Calls the app's element measurer with its scope, a built-in layout element, the measurable of
/// the rest of the chain and the constraints (D2 of `layout-in-prism`). The measurable is lent:
/// the address of the word its node holds (D14 of `kotlin-collections`), so a built-in step
/// takes no share of it.
///
/// # Safety
///
/// `function` must be a live function value of type `MeasureScope.(&ModifierElement,
/// &Measurable, Constraints) -> MeasureResult`, `element` must hold a `ModifierElement` laid
/// out as Prism lays it out, and `measurable` must hold a live reference, or an immediate,
/// that stays during the call.
pub unsafe fn call_element_measurer(
    function: &FunctionValue,
    scope: &MeasureScopeMirror,
    element: &ElementMirror,
    measurable: &u64,
    constraints: &ConstraintsMirror,
) -> (MeasureResultMirror, ErrorWord) {
    let mut result = MeasureResultMirror::default();
    let error = function.call_with_four_addresses(
        (&mut result as *mut MeasureResultMirror).cast(),
        (scope as *const MeasureScopeMirror).cast(),
        (element as *const ElementMirror).cast(),
        (measurable as *const u64).cast(),
        (constraints as *const ConstraintsMirror).cast(),
    );
    (result, error)
}

/// Calls a `Modifier.layout` step with its scope, the measurable of the rest of the chain and
/// the constraints (D3 of `layout-in-prism`), the measurable passed as
/// [`call_element_measurer`] passes it.
///
/// # Safety
///
/// `function` must be a live function value of type `MeasureScope.(Measurable, Constraints) ->
/// MeasureResult`, and `measurable` a reference the caller holds for the whole call, or an
/// immediate.
pub unsafe fn call_layout_modifier(
    function: &FunctionValue,
    scope: &MeasureScopeMirror,
    measurable: u64,
    constraints: &ConstraintsMirror,
) -> (MeasureResultMirror, ErrorWord) {
    let mut result = MeasureResultMirror::default();
    let error = function.call_with_addresses(
        (&mut result as *mut MeasureResultMirror).cast(),
        (scope as *const MeasureScopeMirror).cast(),
        std::ptr::without_provenance(measurable as usize),
        (constraints as *const ConstraintsMirror).cast(),
    );
    (result, error)
}

/// Whether a handler may be given to a second node, by a share of it: its descriptor has an
/// equality entry.
pub fn is_keepable(function: &FunctionValue) -> bool {
    // SAFETY: a handler's function value is live while its entry holds it.
    unsafe { function.is_keepable() }
}

/// A share of a keepable handler, promoted when its object is in a frame; `None` when the
/// handler is not keepable.
pub fn duplicate(function: &FunctionValue) -> Option<FunctionValue> {
    // SAFETY: a handler's function value is live while its entry holds it.
    unsafe { function.is_keepable().then(|| function.share()) }
}

/// Whether two handlers have the same code and equal captures: the same descriptor, and
/// environments that its equality entry finds equal. A handler that is not keepable is equal to
/// no other.
pub fn environments_equal(a: &FunctionValue, b: &FunctionValue) -> bool {
    // SAFETY: both function values are live while their entries hold them.
    unsafe { a.equals(b) }
}

/// The descriptor and the captured word that identify a handler whose object holds at most
/// one word and owns nothing: a keepable closure (it has an equality entry) without a drop
/// entry, which captures nothing or one `Copy` word. `None` for every other.
pub fn intern_key(function: &FunctionValue) -> Option<(usize, usize)> {
    // SAFETY: a handler's descriptor is static data of the program, live while it runs, and
    // its object holds the bytes its descriptor says.
    unsafe {
        let descriptor = &*function.descriptor();
        let word_only = descriptor.equals.is_some()
            && descriptor.drop.is_none()
            && descriptor.size <= std::mem::size_of::<usize>();
        word_only.then(|| {
            let mut word = 0usize;
            std::ptr::copy_nonoverlapping(
                function.reference.cast_const(),
                (&mut word as *mut usize).cast::<u8>(),
                descriptor.size,
            );
            (descriptor as *const _ as usize, word)
        })
    }
}

/// The composition of the pass running on this thread, if one is.
pub fn active_composition() -> Option<Handle> {
    prism_compose::active_composition()
}

/// Runs `handler` as a handler of `composition`, so that the cells it creates belong to it.
pub fn run_handler<R>(composition: Handle, handler: impl FnOnce() -> R) -> R {
    prism_compose::Composition::run_handler(composition, handler)
}

/// Appends `text` to the program's output, in order with what the program prints.
pub fn write_output(text: &str) {
    prism_runtime::write_output(text)
}

/// Bitwise copy of a function value the handler table keeps owning, to call it outside the
/// table (D2: a handler's function value is copied out of its entry before it is called).
pub fn borrowed(function: &FunctionValue) -> FunctionValue {
    function.borrowed()
}
