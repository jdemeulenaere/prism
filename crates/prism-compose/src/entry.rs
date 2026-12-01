//! The `extern "C"` entry points of the compose runtime (D2, D3, D6, D10 to D12 of
//! `compose-runtime`), each listed in [`crate::COMPOSE_FUNCTIONS`] with its machine signature.
//!
//! Each is a thin wrapper over the Rust API that validates its handles, which are plain 64-bit
//! words (a composer is the active pass's identifier), and turns a misuse into the runtime
//! error `composition misuse: <detail>`, which writes no location: an entry point has none.
//! Function values passed by address are taken over, as a Prism callee owns a value moved into
//! it. Compositions started here use the built-in node tree applier.

use crate::applier::{NodeHandle, NodeTree};
use crate::composer::{invalidate, ComposeResult, Composer, Misuse};
use crate::composition::{Composition, RootContent};
use crate::group::GroupKind;
use crate::handle::Handle;
use crate::observation::Observations;
use crate::slot::SlotType;
use prism_runtime::errors::ErrorWord;
use prism_runtime::unwind::raise_on_error;
use prism_runtime::{
    panic_without_location, CallerLocation, FunctionValue, PanicKind, SharedString,
};

/// The value of `result`, or the runtime error of its misuse.
fn or_misuse<T>(result: ComposeResult<T>) -> T {
    match result {
        Ok(value) => value,
        Err(Misuse(detail)) => panic_without_location(PanicKind::CompositionMisuse, detail),
    }
}

/// Starts a composition of `content` with the node tree applier and runs its first pass. A
/// composition whose first pass raised is disposed, and the pass's error raised once the pass
/// ended (D9 of `error-unwinding`).
///
/// # Safety
///
/// `content` must be a `(Int) -> Unit` function value the caller gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_start(content: *mut u8) -> u64 {
    let content = FunctionValue::from_reference(content);
    content.assert_not_in_frame();
    raise_on_error(start(content.into()))
}

/// Replaces a composition's content and recomposes its root, raising the pass's error.
///
/// # Safety
///
/// `content` must be a `(Int) -> Unit` function value the caller gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_set_content(composition: u64, content: *mut u8) {
    let content = FunctionValue::from_reference(content);
    content.assert_not_in_frame();
    raise_on_error(set_content(composition, content.into()))
}

/// Starts a composition of the composable `content`, a function value lent to this entry
/// (retained/promoted via [`FunctionValue::share_for_keeper`], leaving Group-2 borrowing
/// closures in place while `@Keeper` statically guarantees their frame outlives the
/// composition), with the node tree applier, and runs its first pass, which calls the content
/// with the composer and the force bit (D4 of `compose-library-in-prism`).
///
/// # Safety
///
/// `content` must be a live `compose () -> Unit` function value lent to this call.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_start_composable(content: *mut u8) -> u64 {
    let content = FunctionValue::share_for_keeper(content);
    raise_on_error(start(RootContent::Composable(content)))
}

/// Replaces a composition's content by the composable `content`, a function value lent to this
/// entry (taken via [`FunctionValue::share_for_keeper`]), and recomposes its root.
///
/// # Safety
///
/// `content` must be a live `compose () -> Unit` function value lent to this call.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_set_composable(composition: u64, content: *mut u8) {
    let content = FunctionValue::share_for_keeper(content);
    raise_on_error(set_content(composition, RootContent::Composable(content)))
}

/// Starts a composition of `content`: its handle, or the error of its first pass after the
/// composition was disposed, since its caller never gets it.
fn start(content: RootContent) -> Result<u64, ErrorWord> {
    let composition = or_misuse(Composition::start(Box::new(NodeTree::new()), content));
    let error = Composition::take_error();
    if error.is_error() {
        or_misuse(Composition::dispose(composition));
        return Err(error);
    }
    Ok(composition.word())
}

/// Replaces the content of `composition`: the error of the pass that recomposed it, if any.
fn set_content(composition: u64, content: RootContent) -> Result<(), ErrorWord> {
    or_misuse(Composition::set_content(Handle(composition), content));
    match Composition::take_error() {
        error if error.is_error() => Err(error),
        _ => Ok(()),
    }
}

/// Runs a pass when a scope of the composition is invalid; 1 when it ran one. The pass's error
/// is raised once it ended.
#[no_mangle]
pub extern "C" fn prism_compose_recompose(composition: u64) -> u8 {
    // SAFETY: this frame holds nothing once `recompose` returned.
    unsafe { raise_on_error(recompose(composition)) }
}

/// Recomposes `composition`: whether a pass ran, or its error.
fn recompose(composition: u64) -> Result<u8, ErrorWord> {
    let ran = or_misuse(Composition::recompose(Handle(composition)));
    match Composition::take_error() {
        error if error.is_error() => Err(error),
        _ => Ok(u8::from(ran)),
    }
}

/// Disposes a composition.
#[no_mangle]
pub extern "C" fn prism_compose_dispose(composition: u64) {
    or_misuse(Composition::dispose(Handle(composition)))
}

/// The root scope of a composition.
#[no_mangle]
pub extern "C" fn prism_compose_root_scope(composition: u64) -> u64 {
    or_misuse(Composition::root_scope(Handle(composition))).word()
}

/// The dump of a composition, a new string the caller owns.
///
/// # Safety
///
/// `composition` must be a composition's handle.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_dump(composition: u64) -> *mut u8 {
    let text = or_misuse(Composition::dump(Handle(composition)));
    SharedString::new(&text).into_owned()
}

/// Starts a replaceable group of `key`.
#[no_mangle]
pub extern "C" fn prism_compose_start_group(composer: u64, key: i64) {
    or_misuse(Composer(composer).start_group(GroupKind::Replaceable, key, 0))
}

/// Starts a movable group of `key` and `data_key`.
#[no_mangle]
pub extern "C" fn prism_compose_start_movable_group(composer: u64, key: i64, data_key: i64) {
    or_misuse(Composer(composer).start_group(GroupKind::Movable, key, data_key))
}

/// Starts a restart group of `key`.
#[no_mangle]
pub extern "C" fn prism_compose_start_restart_group(composer: u64, key: i64) {
    or_misuse(Composer(composer).start_group(GroupKind::Restart, key, 0))
}

/// Starts a node group of `key` whose node has `kind`, giving its node.
#[no_mangle]
pub extern "C" fn prism_compose_start_node_group(composer: u64, key: i64, kind: i32) -> u64 {
    let NodeHandle(node) = or_misuse(Composer(composer).start_node_group(key, i64::from(kind)));
    node
}

/// Ends a replaceable, movable or node group.
#[no_mangle]
pub extern "C" fn prism_compose_end_group(composer: u64) {
    or_misuse(Composer(composer).end_group())
}

/// Ends a restart group, which keeps `restart`.
///
/// # Safety
///
/// `restart` must be a `(Int) -> Unit` function value the caller gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_end_restart_group(composer: u64, restart: *mut u8) {
    let restart = FunctionValue::from_reference(restart);
    restart.assert_not_in_frame();
    or_misuse(Composer(composer).end_restart_group(restart))
}

/// 1 when the innermost restart group may skip its body.
#[no_mangle]
pub extern "C" fn prism_compose_skipping(composer: u64) -> u8 {
    or_misuse(Composer(composer).skipping()) as u8
}

/// Keeps the rest of the innermost group as it is.
#[no_mangle]
pub extern "C" fn prism_compose_skip_to_group_end(composer: u64) {
    or_misuse(Composer(composer).skip_to_group_end())
}

/// The current scope of the composer.
#[no_mangle]
pub extern "C" fn prism_compose_current_scope(composer: u64) -> u64 {
    or_misuse(Composer(composer).current_scope()).word()
}

/// Invalidates a scope; a word that names no live scope is ignored.
#[no_mangle]
pub extern "C" fn prism_compose_invalidate(scope: u64) {
    invalidate(Handle(scope))
}

/// 1 when the slot at the cursor is a word slot of `tag`.
#[no_mangle]
pub extern "C" fn prism_compose_has_word(composer: u64, tag: i32) -> u8 {
    or_misuse(Composer(composer).has_word(i64::from(tag))) as u8
}

/// The word slot at the cursor, moving past it.
#[no_mangle]
pub extern "C" fn prism_compose_word(composer: u64) -> i64 {
    or_misuse(Composer(composer).word())
}

/// Writes a word slot of `tag` at the cursor.
#[no_mangle]
pub extern "C" fn prism_compose_set_word(composer: u64, tag: i32, value: i64) {
    or_misuse(Composer(composer).set_word(i64::from(tag), value))
}

/// Compares `value` with the word slot of `tag` at the cursor, storing it when it differs.
#[no_mangle]
pub extern "C" fn prism_compose_changed_word(composer: u64, tag: i32, value: i64) -> u8 {
    or_misuse(Composer(composer).changed_word(i64::from(tag), value)) as u8
}

/// The address of the value of the slot at the cursor when it has `slot_type`, else null.
///
/// # Safety
///
/// `slot_type` must point at a valid slot type record.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_slot(
    composer: u64,
    slot_type: *const SlotType,
) -> *const u8 {
    or_misuse(Composer(composer).slot(slot_type))
}

/// Moves the value at `value` into the slot at the cursor, giving the stored value's address.
///
/// # Safety
///
/// `slot_type` must be a valid record and `value` a value of it that the caller gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_set_slot(
    composer: u64,
    slot_type: *const SlotType,
    value: *mut u8,
) -> *const u8 {
    or_misuse(Composer(composer).set_slot(slot_type, value))
}

/// Moves the value `remember` lends into a new block at the cursor, forgetting the old slot
/// there, and gives its address (D19 of `strong-skipping`).
///
/// # Safety
///
/// `slot_type` must be a valid record and `value` a value of it that the caller gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_remember_slot(
    composer: u64,
    slot_type: *const SlotType,
    value: *mut u8,
) -> *const u8 {
    or_misuse(Composer(composer).remember_slot(slot_type, value))
}

/// Compares the value at `value` with the slot at the cursor; 1 when it changed and was
/// stored.
///
/// # Safety
///
/// `slot_type` must be a valid record and `value` a value of it that the caller gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_changed(
    composer: u64,
    slot_type: *const SlotType,
    value: *mut u8,
) -> u8 {
    or_misuse(Composer(composer).changed(slot_type, value)) as u8
}

/// Keeps an argument of a skippable composable in the slot at the cursor by the change bits
/// `passed` its caller gave it; the bits the body now knows, plus 4 when the value changed
/// (D8 of `compose-transform`).
///
/// # Safety
///
/// `slot_type` must be a valid record and `value` a value of it that the caller gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_keep(
    composer: u64,
    slot_type: *const SlotType,
    value: *mut u8,
    passed: i64,
) -> i64 {
    or_misuse(Composer(composer).keep(slot_type, value, passed))
}

/// During a restart, the address of kept slot `index` of the restarted scope's group when it
/// has `slot_type`; the misuse `no slot to read` otherwise (D10 of `compose-transform`).
///
/// # Safety
///
/// `slot_type` must point at a valid slot type record.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_kept_slot(
    composer: u64,
    index: i64,
    slot_type: *const SlotType,
) -> *const u8 {
    let index = usize::try_from(index).unwrap_or(usize::MAX);
    or_misuse(Composer(composer).kept_slot(index, slot_type))
}

/// Keeps the value at `value`, of `slot_type`, moved in, in the slot at the cursor of the group
/// open at a call, giving the address where it is kept, which does not change while it is
/// kept (D10 of `composable-arguments-outlive`). When `framed` is 1, the value is a function
/// value whose environment is in the caller's frame, duplicated only when it is stored.
///
/// # Safety
///
/// `slot_type` must be a valid record and `value` a value of it that the caller gives up,
/// whose environment can be duplicated when `framed`.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_keep_value(
    composer: u64,
    slot_type: *const SlotType,
    value: *mut u8,
    framed: u8,
) -> *const u8 {
    or_misuse(Composer(composer).keep_value(slot_type, value, framed != 0))
}

/// Keeps a share of the `Rc` whose contents are at `share`, of `slot_type`, in the slot at the
/// cursor of the group open at a call: counted only when it is another share than the one kept
/// there (D3 of `composable-arguments-outlive`).
///
/// # Safety
///
/// `slot_type` must be the record of an `Rc` type and `share` a live share's word.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_keep_share(
    composer: u64,
    slot_type: *const SlotType,
    share: *mut u8,
) {
    or_misuse(Composer(composer).keep_share(slot_type, share))
}

// Observation records and kept values (D9 and D13 of `library-state`): what the state library
// of `/prism/compose/runtime` observes through, and its run-time rules (D6), whose errors are
// located at the program's call through the caller location the library forwards.

/// Creates an observation record without readers, giving its word.
#[no_mangle]
pub extern "C" fn prism_compose_observable_create() -> u64 {
    Observations::create()
}

/// Registers the current scope of the running pass as a reader of `record`, once; nothing
/// outside a pass. While no pass runs anywhere it returns at once, without looking `record`
/// up: the state library's own words are never stale, and a read registers nothing then.
#[no_mangle]
pub extern "C" fn prism_compose_observable_read(record: u64) {
    if !crate::observation::passes_may_run() {
        return;
    }
    or_misuse(Observations::read(record))
}

/// Invalidates the readers of `record` and forgets them: a write of its state.
#[no_mangle]
pub extern "C" fn prism_compose_observable_write(record: u64) {
    or_misuse(Observations::write(record))
}

/// Releases `record`, its state dropped.
#[no_mangle]
pub extern "C" fn prism_compose_observable_release(record: u64) {
    or_misuse(Observations::release(record))
}

/// Keeps the value at `value`, of `slot_type`, moved in, until every composition that read
/// `record` since its last write has ended a later pass, or drops it at once without readers:
/// what `keepForReaders` lowers to (D13 of `library-state`).
///
/// # Safety
///
/// `slot_type` must be a valid record and `value` a value of it that the caller gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_keep_for_readers(
    record: u64,
    slot_type: *const SlotType,
    value: *mut u8,
) {
    crate::composer::assert_slot_value_not_in_frame(slot_type, value);
    or_misuse(Observations::keep_for_readers(record, slot_type, value))
}

/// Raises `state written during composition` at the caller's `location` while
/// a pass runs on the thread (D6 of `library-state`).
///
/// # Safety
///
/// `location` must point at a caller location record of generated code.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_check_write(location: *const CallerLocation) {
    raise_on_error(check(
        Observations::check_write(),
        PanicKind::StateWrittenDuringComposition,
        location,
    ))
}

/// The state check that `passed`, or the error `kind` at the caller's `location`, which the
/// entry raises as its last action (D9 of `error-unwinding`).
///
/// # Safety
///
/// `location` must point at a caller location record of generated code.
unsafe fn check(
    passed: bool,
    kind: PanicKind,
    location: *const CallerLocation,
) -> Result<(), ErrorWord> {
    if passed {
        return Ok(());
    }
    Err(prism_runtime::errors::error(kind, "", location))
}

/// Raises `state created during composition outside remember` at the caller's
/// `location` while a pass runs on the thread, outside a `remember` calculation and a
/// top-level initializer (D6 of `library-state`).
///
/// # Safety
///
/// `location` must point at a caller location record of generated code.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_check_create(location: *const CallerLocation) {
    raise_on_error(check(
        Observations::check_create(),
        PanicKind::StateCreatedDuringComposition,
        location,
    ))
}

/// Starts program code, a top-level value's initializer, a creation window: it may create
/// states even during a pass (D11 of `state-handles`, D6 of `library-state`). Gives 1 when it
/// opened the window and 0 when compose is unused, for `prism_compose_end_program`.
#[no_mangle]
pub extern "C" fn prism_compose_begin_program() -> u8 {
    u8::from(Observations::begin_program())
}

/// Ends the program code of `prism_compose_begin_program`, given what it returned.
#[no_mangle]
pub extern "C" fn prism_compose_end_program(pushed: u8) {
    Observations::end_program(pushed != 0)
}

/// Opens the window of a `remember` calculation that runs.
#[no_mangle]
pub extern "C" fn prism_compose_begin_remember(composer: u64) {
    or_misuse(Composer(composer).begin_remember())
}

/// Closes the window of a `remember` calculation, after its slot was written.
#[no_mangle]
pub extern "C" fn prism_compose_end_remember(composer: u64) {
    or_misuse(Composer(composer).end_remember())
}

/// Queues the side effect `effect`, a lent `() -> Unit` function value (closure object
/// reference), to run after the pass (`shared-function-values` D10): the composition takes a
/// promoting share and releases it when the effect finishes or is discarded.
///
/// # Safety
///
/// `effect` must refer to a live non-borrowing `() -> Unit` closure object.
#[no_mangle]
pub unsafe extern "C" fn prism_compose_side_effect(composer: u64, effect: *mut u8) {
    let function = FunctionValue::from_reference(effect);
    or_misuse(Composer(composer).side_effect(&function))
}
