//! Function values and slot types built from Rust, for the tests of this crate and of the
//! crates built on it (`prism-ui`). Not for generated code, which builds its own.
//!
//! - [`content`] wraps a Rust closure in a `(Int) -> Unit` function value: a closure object
//!   on the heap that holds the boxed closure, which the object's drop entry frees, as an
//!   owning closure's would be, and [`composable_content`] in composable root content,
//!   `compose () -> Unit`.
//! - [`inline_function`] gives a function value whose object holds one word and is static,
//!   one per descriptor and word, so asking for it again and calling it allocate nothing, as
//!   a closure that captures nothing does (D2 of `shared-function-values`).
//! - [`slot_type`] gives a record for a Rust type, with drop and equality entries over its
//!   `Drop` and `PartialEq`.
//! - [`effect`] wraps a Rust closure in a `() -> Unit` function value, a side effect.
//! - [`leak_group`], [`leak_slot`] and [`leak_cell`] leave a group, a slot and a state cell
//!   live on the thread that no composition owns, as a runtime bug would, for the tests of the
//!   allocation check's live-object report (D6 of `reactive-app-verification`).

use crate::composer::Composer;
use crate::slot::SlotType;
use prism_runtime::{Descriptor, FrameClosure, FunctionValue};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

type Closure = Box<dyn Fn(Composer)>;

/// The code slot shared by every [`content`] value.
static CONTENT_SLOT: AtomicUsize = AtomicUsize::new(0);

static CONTENT_DESCRIPTOR: Descriptor = Descriptor::new(&CONTENT_SLOT, 8).with_drop(drop_closure);

unsafe extern "C" fn call_closure(environment: *mut u8, composer: u64) -> u64 {
    let closure = &**(environment as *const *const Closure);
    closure(Composer(composer));
    0
}

unsafe extern "C" fn drop_closure(environment: *mut u8) {
    drop(Box::from_raw(*(environment as *mut *mut Closure)));
}

/// A `(Int) -> Unit` function value that calls `body` with the composer it is called with.
pub fn content(body: impl Fn(Composer) + 'static) -> FunctionValue {
    CONTENT_SLOT.store(call_closure as *const () as usize, Ordering::Release);
    let closure: Closure = Box::new(body);
    // SAFETY: the object holds the boxed closure its code and its drop entry expect.
    unsafe { FunctionValue::allocate(&CONTENT_DESCRIPTOR, Box::into_raw(Box::new(closure))) }
}

type RaisingClosure = Box<dyn Fn(Composer) -> bool>;

/// The code slot shared by every [`raising_content`] value.
static RAISING_SLOT: AtomicUsize = AtomicUsize::new(0);

static RAISING_DESCRIPTOR: Descriptor = Descriptor::new(&RAISING_SLOT, 8).with_drop(drop_raising);

unsafe extern "C" fn call_raising(environment: *mut u8, composer: u64) {
    let closure = &**(environment as *const *const RaisingClosure);
    let raises = closure(Composer(composer));
    // A Rust function called through the protected call raises as its last action, holding
    // nothing (D9 of `error-unwinding`).
    if raises {
        let error = prism_runtime::errors::error(
            prism_runtime::PanicKind::DivisionByZero,
            "",
            std::ptr::null(),
        );
        prism_runtime::unwind::raise(error)
    }
}

unsafe extern "C" fn drop_raising(environment: *mut u8) {
    drop(Box::from_raw(*(environment as *mut *mut RaisingClosure)));
}

/// A `(Int) -> Unit` function value that calls `body` with the composer it is called with and
/// returns an error, a division by zero, when `body` gives `true`: content or a restart
/// function that raises (D13 of `error-returns`).
pub fn raising_content(body: impl Fn(Composer) -> bool + 'static) -> FunctionValue {
    RAISING_SLOT.store(call_raising as *const () as usize, Ordering::Release);
    let closure: RaisingClosure = Box::new(body);
    // SAFETY: the object holds the boxed closure its code and its drop entry expect.
    unsafe { FunctionValue::allocate(&RAISING_DESCRIPTOR, Box::into_raw(Box::new(closure))) }
}

/// Takes the error the last pass ended with, which a test of a raising pass expects, and
/// releases it: whether there was one.
pub fn take_pass_error() -> bool {
    let error = crate::Composition::take_error();
    if error.is_error() {
        // SAFETY: the pass's error is a live error object, which this takes over.
        unsafe { prism_runtime::prism_rt_object_release(error.0 as *mut u8) };
        return true;
    }
    false
}

type ComposableClosure = Box<dyn Fn(Composer, u64)>;

/// The code slot shared by every [`composable_content`] value.
static COMPOSABLE_SLOT: AtomicUsize = AtomicUsize::new(0);

static COMPOSABLE_DESCRIPTOR: Descriptor =
    Descriptor::new(&COMPOSABLE_SLOT, 8).with_drop(drop_composable);

unsafe extern "C" fn call_composable(environment: *mut u8, composer: u64, changed: u64) -> u64 {
    let closure = &**(environment as *const *const ComposableClosure);
    closure(Composer(composer), changed);
    0
}

unsafe extern "C" fn drop_composable(environment: *mut u8) {
    drop(Box::from_raw(*(environment as *mut *mut ComposableClosure)));
}

/// A `compose () -> Unit` function value, root content the runtime calls with the composer
/// and the change word (D4 of `compose-library-in-prism`), which `body` receives.
pub fn composable_content(body: impl Fn(Composer, u64) + 'static) -> crate::RootContent {
    COMPOSABLE_SLOT.store(call_composable as *const () as usize, Ordering::Release);
    let closure: ComposableClosure = Box::new(body);
    // SAFETY: the object holds the boxed closure its code and its drop entry expect.
    crate::RootContent::Composable(unsafe {
        FunctionValue::allocate(&COMPOSABLE_DESCRIPTOR, Box::into_raw(Box::new(closure)))
    })
}

type Effect = Box<dyn Fn()>;

/// The code slot shared by every [`effect`] value.
static EFFECT_SLOT: AtomicUsize = AtomicUsize::new(0);

static EFFECT_DESCRIPTOR: Descriptor = Descriptor::new(&EFFECT_SLOT, 8).with_drop(drop_effect);

unsafe extern "C" fn call_effect(environment: *mut u8) -> u64 {
    let effect = &**(environment as *const *const Effect);
    effect();
    0
}

unsafe extern "C" fn drop_effect(environment: *mut u8) {
    drop(Box::from_raw(*(environment as *mut *mut Effect)));
}

/// A `() -> Unit` function value that calls `body`: a side effect or a handler.
pub fn effect(body: impl Fn() + 'static) -> FunctionValue {
    EFFECT_SLOT.store(call_effect as *const () as usize, Ordering::Release);
    let effect: Effect = Box::new(body);
    // SAFETY: the object holds the boxed closure its code and its drop entry expect.
    unsafe { FunctionValue::allocate(&EFFECT_DESCRIPTOR, Box::into_raw(Box::new(effect))) }
}

/// The slot type record of a function value, as generated code gives `keep_value` for a
/// closure the composition keeps: its drop entry releases the value, its equality entry
/// compares through the descriptor's (D4 of `composable-arguments-outlive`).
pub fn function_slot_type() -> &'static SlotType {
    static RECORD: SlotType = SlotType {
        drop: Some(drop_function_value),
        equals: Some(equal_function_values),
        ..SlotType::new(
            "() -> Unit",
            std::mem::size_of::<FunctionValue>(),
            std::mem::align_of::<FunctionValue>() as u32,
            fingerprint([0xf0, 0x5107_7e57, 0, 0]),
        )
    };
    &RECORD
}

unsafe extern "C" fn drop_function_value(value: *mut u8) {
    FunctionValue::read_from(value).release()
}

unsafe extern "C" fn equal_function_values(a: *const u8, b: *const u8) -> u8 {
    (*a.cast::<FunctionValue>()).equals(&*b.cast::<FunctionValue>()) as u8
}

/// Keeps `function` in the group open at `composer`'s cursor, as generated code keeps a closure
/// given to a function-reference parameter (D4 of `composable-arguments-outlive`), and gives the
/// kept value's address, stable while it is kept. A `framed` value's object is in the
/// caller's frame, and is promoted when it is stored.
pub fn kept(
    composer: Composer,
    function: FunctionValue,
    framed: bool,
) -> crate::composer::ComposeResult<*const FunctionValue> {
    let mut function = std::mem::ManuallyDrop::new(function);
    // SAFETY: the record is a function value's, and the value is given up.
    let kept = unsafe {
        composer.keep_value(
            function_slot_type(),
            (&mut *function as *mut FunctionValue).cast(),
            framed,
        )
    }?;
    Ok(kept.cast())
}

/// `function`, leaked so that it outlives whatever refers to it: a side effect or a
/// registration made from Rust.
pub fn leaked(function: FunctionValue) -> *const FunctionValue {
    Box::leak(Box::new(function))
}

/// Registers `function` (taking ownership of it, releasing the caller's share after the entry
/// takes its own), as a toolkit external registers a callback during a pass: the innermost
/// group open owns the registration (`shared-function-values` D10).
pub fn registered(function: FunctionValue) -> crate::composer::ComposeResult<crate::Handle> {
    // SAFETY: `function` is a live non-borrowing function value.
    let result = unsafe { crate::handlers::register(&function) };
    // SAFETY: caller gave up ownership of `function`.
    unsafe { function.release() };
    result
}

/// A static descriptor whose slot holds `code` and whose objects hold one word that needs no
/// drop. Leaked once per call, so tests make it before what they measure.
pub fn descriptor(code: unsafe extern "C" fn(*mut u8, u64) -> u64) -> &'static Descriptor {
    let slot: &'static AtomicUsize =
        Box::leak(Box::new(AtomicUsize::new(code as *const () as usize)));
    Box::leak(Box::new(Descriptor::new(slot, 8)))
}

unsafe extern "C" fn inline_words_equal(a: *const u8, b: *const u8) -> u8 {
    (*(a as *const u64) == *(b as *const u64)) as u8
}

/// A static descriptor of a keepable closure whose slot holds `code` and whose objects hold
/// one `Copy` word, compared by its equality entry (D9 of `compose-transform`): what a
/// handler over one `Int` has. Leaked once per call.
pub fn keepable_descriptor(code: unsafe extern "C" fn(*mut u8, u64) -> u64) -> &'static Descriptor {
    let slot: &'static AtomicUsize =
        Box::leak(Box::new(AtomicUsize::new(code as *const () as usize)));
    Box::leak(Box::new(
        Descriptor::new(slot, 8).with_equals(inline_words_equal),
    ))
}

unsafe extern "C" fn pairs_equal(a: *const u8, b: *const u8) -> u8 {
    (*(a as *const [u64; 2]) == *(b as *const [u64; 2])) as u8
}

/// A static descriptor of a keepable closure whose slot holds `code` and whose objects hold
/// two `Copy` words, with the equality entry generated code gives one; its objects own
/// nothing, so a promotion copies them. Leaked once per call.
pub fn pair_descriptor(code: unsafe extern "C" fn(*mut u8, u64) -> u64) -> &'static Descriptor {
    let slot: &'static AtomicUsize =
        Box::leak(Box::new(AtomicUsize::new(code as *const () as usize)));
    Box::leak(Box::new(Descriptor::new(slot, 16).with_equals(pairs_equal)))
}

/// A closure object of `descriptor` holding the two words of `environment`, for the caller's
/// frame: its value is kept framed, as generated code keeps a keepable closure built in its
/// frame, which the composition promotes only when it keeps it (D10 of
/// `shared-function-values`).
pub fn framed_pair(
    descriptor: &'static Descriptor,
    environment: [u64; 2],
) -> FrameClosure<[u64; 2]> {
    FrameClosure::new(descriptor, environment)
}

thread_local! {
    /// The static objects [`inline_function`] made, by descriptor and word.
    static INLINE_OBJECTS: std::cell::RefCell<std::collections::HashMap<(usize, u64), usize>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// A function value of `descriptor` whose object holds `word`: a static object, made once
/// per descriptor and word and leaked, so asking for it again allocates nothing and releasing
/// it frees nothing.
pub fn inline_function(descriptor: &'static Descriptor, word: u64) -> FunctionValue {
    let key = (descriptor as *const Descriptor as usize, word);
    let reference = INLINE_OBJECTS.with(|objects| {
        *objects.borrow_mut().entry(key).or_insert_with(|| {
            let object: &'static FrameClosure<u64> =
                Box::leak(Box::new(FrameClosure::new_static(descriptor, word)));
            object.value().reference as usize
        })
    });
    FunctionValue::from_reference(std::ptr::with_exposed_provenance_mut(reference))
}

/// The word of a function value built by [`inline_function`], read from the object its code
/// receives.
pub fn inline_word(environment: *mut u8) -> u64 {
    // SAFETY: the object of such a value holds one word.
    unsafe { *(environment as *const u64) }
}

unsafe extern "C" fn drop_value<T>(value: *mut u8) {
    std::ptr::drop_in_place(value as *mut T)
}

unsafe extern "C" fn equal_values<T: PartialEq>(a: *const u8, b: *const u8) -> u8 {
    (*(a as *const T) == *(b as *const T)) as u8
}

static FINGERPRINTS: AtomicU64 = AtomicU64::new(1);

/// A slot type record for `T`, named `name`, with a fingerprint of its own, a drop entry when
/// `T` needs a drop and an equality entry over `PartialEq`. Leaked.
pub fn slot_type<T: PartialEq + 'static>(name: &'static str) -> &'static SlotType {
    let fingerprint = FINGERPRINTS.fetch_add(1, Ordering::Relaxed);
    slot_type_with_fingerprint::<T>(name, [fingerprint, 0x5107_7e57, 0, 0], true)
}

/// A slot type record for `T` with the given fingerprint, with or without an equality entry.
pub fn slot_type_with_fingerprint<T: PartialEq + 'static>(
    name: &'static str,
    fingerprint: [u64; 4],
    equality: bool,
) -> &'static SlotType {
    Box::leak(Box::new(SlotType {
        drop: std::mem::needs_drop::<T>().then_some(drop_value::<T> as _),
        equals: equality.then_some(equal_values::<T> as _),
        ..SlotType::new(
            name,
            std::mem::size_of::<T>(),
            std::mem::align_of::<T>() as u32,
            self::fingerprint(fingerprint),
        )
    }))
}

/// The 256-bit fingerprint whose four words are `words`.
pub const fn fingerprint(words: [u64; 4]) -> [u8; 32] {
    let mut bytes = [0u8; 32];
    let mut index = 0;
    while index < 32 {
        bytes[index] = (words[index / 8] >> (8 * (index % 8))) as u8;
        index += 1;
    }
    bytes
}

/// Leaves a group in this thread's group arena that no composition holds.
pub fn leak_group() {
    crate::thread::with_state(|state| {
        state.groups.insert(crate::group::Group::new(
            crate::group::GroupKind::Replaceable,
            0,
            0,
            crate::handle::Handle::new(0, 0),
        ));
    });
}

/// Leaves a word slot in this thread's release queue that no pass releases.
pub fn leak_slot() {
    crate::thread::with_state(|state| {
        state
            .releases
            .push_back(crate::thread::Release::Slot(crate::slot::Slot::Word {
                tag: 0,
                value: 0,
            }));
    });
}

/// Leaves an observation record in this thread's arena that no state owns.
pub fn leak_record() {
    crate::observation::Observations::create();
}
