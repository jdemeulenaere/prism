//! Function values seen from Rust (D1 to D3 and D9 of `shared-function-values`): calling,
//! comparing, promoting and releasing the closure objects that generated code builds, for the
//! runtimes that hold program code (`prism-compose`'s restart functions and contents,
//! `prism-ui`'s handlers), and the entries of every closure's descriptor.
//!
//! A function value is one word, never null: a reference to a closure object
//! (`prism_object::closure`). The object has the header of every object and holds the
//! closure's captures; its descriptor is followed by the closure's table, whose first word is
//! the address of the function-table slot of the closure's code. Closure code takes
//! `(result?, environment, parameters...)` with the host's C calling convention, the
//! environment being the object's reference.
//!
//! A closure object is static (it captures nothing), in the frame of the function that built
//! it, or on the heap. Giving up a reference is the release of an object, which does nothing
//! to the first two. Keeping one takes a share ([`FunctionValue::share`]), which promotes an
//! object in a frame: the runtime allocates an object of the descriptor's size, copies the
//! captures, takes a share of each counted one, and gives the new reference.
//!
//! The descriptor of a closure whose captures its table describes names the entries here:
//! [`prism_rt_closure_drop`], [`prism_rt_closure_trace`], [`prism_rt_closure_equals`],
//! [`prism_rt_closure_hash`] and [`prism_rt_closure_text`], which read the table through the
//! object's header. No unit generates glue for such a closure.
//!
//! Every call is a protected call ([`crate::unwind`], D7 of `error-unwinding`): an error the
//! code raised unwinds to it, and the call gives it as an [`ErrorWord`].
//!
//! Calls load the code from the slot each time, so a slot repointed by a hot reload is followed
//! by every value built before it. Nothing here keeps a code address.

use crate::errors::ErrorWord;
use crate::string::SharedString;
use prism_object::closure::{
    self, Capture, ClosureTable, CAPTURE_BITS_16, CAPTURE_BITS_32, CAPTURE_BITS_8, CAPTURE_DOUBLE,
    CAPTURE_FLOAT, CAPTURE_FUNCTION, CAPTURE_OBJECT, CAPTURE_STRING, CAPTURE_WORD,
};
use prism_object::{
    DropEntry, EqualsEntry, ObjectHeader, TypeDescriptor, VisitFunction, CLOSURE_FLAG, FRAME_BIT,
    FRAME_COUNT_WORD, ONE_REFERENCE, PART_FLAG, STATIC_COUNT_WORD,
};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The message when a closure object in a frame reaches a runtime entry that keeps a function
/// value without being promoted (task 2.1b of `shared-function-values`).
pub const FRAME_CLOSURE_KEPT_MESSAGE: &str =
    "allocation check: a frame closure was kept without promotion";

/// Ends the program when a closure object in a frame reaches an entry that stores a function
/// value beyond its frame.
#[cold]
#[inline(never)]
fn frame_closure_kept() -> ! {
    if crate::allocation::is_checking() {
        crate::allocation::report_check_failure(FRAME_CLOSURE_KEPT_MESSAGE)
    }
    crate::panic::report_fatal("internal error: a frame closure was kept without promotion")
}

/// The descriptor of a closure written in Rust: a type descriptor followed by its closure
/// table, as generated code lays out a closure's. For the runtimes' tests and test support,
/// which build the function values program code would. Its objects hold `size` bytes that a
/// promotion copies as they are; what they own, its drop entry releases.
#[repr(C)]
#[derive(Debug)]
pub struct Descriptor {
    pub descriptor: TypeDescriptor,
    pub table: ClosureTable,
}

impl Descriptor {
    /// A descriptor of a closure with the code in `slot`, whose objects hold `size` bytes of
    /// captures, with no drop and no equality entry.
    pub const fn new(slot: *const AtomicUsize, size: usize) -> Descriptor {
        let mut descriptor = TypeDescriptor::new("() -> Unit", size, 8, [0; 32]);
        descriptor.flags = CLOSURE_FLAG;
        Descriptor {
            descriptor,
            table: ClosureTable {
                slot: slot.cast(),
                site: std::ptr::null(),
                flags: closure::DESCRIBED,
                capture_count: 0,
            },
        }
    }

    /// The slot that holds the closure's code.
    pub fn slot(&self) -> &AtomicUsize {
        // SAFETY: a descriptor is built with the address of a slot that outlives it.
        unsafe { &*self.table.slot.cast::<AtomicUsize>() }
    }

    /// The descriptor with `drop` as its drop entry, called with an object's reference when
    /// the object is destroyed.
    pub const fn with_drop(mut self, drop: DropEntry) -> Descriptor {
        self.descriptor.drop = Some(drop);
        self
    }

    /// The descriptor with `equals` as its equality entry, called with two objects'
    /// references: its closures are comparable.
    pub const fn with_equals(mut self, equals: EqualsEntry) -> Descriptor {
        self.descriptor.equals = Some(equals);
        self
    }
}

// SAFETY: a descriptor is read-only static data; its slot is only accessed atomically.
unsafe impl Sync for Descriptor {}
unsafe impl Send for Descriptor {}

/// A closure object in a frame, built by Rust code: the header generated code writes in a
/// stack slot, then the captures.
#[repr(C, align(16))]
#[derive(Debug)]
pub struct FrameClosure<T> {
    count: std::cell::UnsafeCell<u64>,
    descriptor: *const TypeDescriptor,
    pub captures: T,
}

impl<T> FrameClosure<T> {
    /// A frame object of `descriptor` holding `captures`.
    pub fn new(descriptor: &'static Descriptor, captures: T) -> FrameClosure<T> {
        debug_assert_eq!(std::mem::size_of::<T>(), descriptor.descriptor.size);
        debug_assert_eq!(
            std::mem::offset_of!(FrameClosure<T>, captures),
            prism_object::HEADER_SIZE
        );
        FrameClosure {
            count: std::cell::UnsafeCell::new(FRAME_COUNT_WORD),
            descriptor: &descriptor.descriptor,
            captures,
        }
    }

    /// An object of `descriptor` holding `captures` with the count word of a static object,
    /// for Rust code that never frees it: what generated code makes of a closure that
    /// captures nothing.
    pub fn new_static(descriptor: &'static Descriptor, captures: T) -> FrameClosure<T> {
        FrameClosure {
            count: std::cell::UnsafeCell::new(STATIC_COUNT_WORD),
            ..FrameClosure::new(descriptor, captures)
        }
    }

    /// The function value that refers to this object, valid while the object is.
    pub fn value(&self) -> FunctionValue {
        // SAFETY: `captures` begins at offset `HEADER_SIZE` after the header, and deriving
        // the pointer from `self` preserves provenance over the whole object (including its
        // header when `ObjectHeader::of` steps back by `HEADER_SIZE`).
        let reference = unsafe {
            (self as *const Self)
                .cast::<u8>()
                .add(prism_object::HEADER_SIZE)
                .cast_mut()
        };
        FunctionValue { reference }
    }
}

/// The static object of a closure that captures nothing, built by Rust code: what generated
/// code emits as data for such a closure. Its count word is a static object's, so nothing
/// ever destroys it.
#[repr(C, align(16))]
#[derive(Debug)]
pub struct StaticClosure {
    count: std::cell::UnsafeCell<u64>,
    descriptor: *const TypeDescriptor,
    /// Where the object's reference points: the captures it does not have.
    unused: u64,
}

const _: () = assert!(std::mem::offset_of!(StaticClosure, unused) == prism_object::HEADER_SIZE);

// SAFETY: the object is static data whose count word is written only by the thread that runs
// the program, as every object's is.
unsafe impl Sync for StaticClosure {}

impl StaticClosure {
    /// The static object of `descriptor`, whose closure captures nothing.
    pub const fn new(descriptor: &'static Descriptor) -> StaticClosure {
        StaticClosure {
            count: std::cell::UnsafeCell::new(STATIC_COUNT_WORD),
            descriptor: &descriptor.descriptor,
            unused: 0,
        }
    }

    /// The function value that refers to this object.
    pub fn value(&'static self) -> FunctionValue {
        // SAFETY: `unused` sits at offset `HEADER_SIZE`, and deriving from `self` preserves
        // provenance over the entire `StaticClosure` including its header.
        let reference = unsafe {
            (self as *const Self)
                .cast::<u8>()
                .add(prism_object::HEADER_SIZE)
                .cast_mut()
        };
        FunctionValue { reference }
    }
}

/// A function value: a reference to a closure object.
#[repr(transparent)]
#[derive(Debug, PartialEq, Eq)]
pub struct FunctionValue {
    pub reference: *mut u8,
}

impl FunctionValue {
    /// The function value that is the reference `reference`, which the result takes over when
    /// the caller owned it.
    pub const fn from_reference(reference: *mut u8) -> FunctionValue {
        FunctionValue { reference }
    }

    /// Reads the function value stored at `address`, taking it over: the memory at `address`
    /// no longer owns it. What an entry point does with a function value passed by address.
    ///
    /// # Safety
    ///
    /// `address` must point at a function value that the caller gives up.
    pub unsafe fn read_from(address: *const u8) -> FunctionValue {
        std::ptr::read(address.cast::<FunctionValue>())
    }

    /// A new closure object of `descriptor` on the heap, counted once, holding `captures`:
    /// what Rust code builds where program code would build an owning closure.
    ///
    /// # Safety
    ///
    /// `T` must be the captures the descriptor's code and entries expect.
    pub unsafe fn allocate<T>(descriptor: &'static Descriptor, captures: T) -> FunctionValue {
        debug_assert_eq!(std::mem::size_of::<T>(), descriptor.descriptor.size);
        debug_assert!(std::mem::align_of::<T>() <= 16);
        let reference =
            crate::object::prism_rt_object_allocate(&descriptor.descriptor, std::ptr::null());
        reference.cast::<T>().write(captures);
        FunctionValue { reference }
    }

    /// A bitwise copy of the value, which counts nothing: to call a function value a table
    /// keeps owning, outside the table.
    pub fn borrowed(&self) -> FunctionValue {
        FunctionValue {
            reference: self.reference,
        }
    }

    /// The descriptor of the value's object.
    ///
    /// # Safety
    ///
    /// The value must be live.
    pub unsafe fn descriptor(&self) -> *const TypeDescriptor {
        (*ObjectHeader::of(self.reference)).descriptor
    }

    /// The table of the value's closure.
    unsafe fn table(&self) -> &ClosureTable {
        &*ClosureTable::of(self.descriptor())
    }

    /// The slot that holds this value's code.
    ///
    /// # Safety
    ///
    /// The value must be live.
    pub unsafe fn slot(&self) -> *const AtomicUsize {
        self.table().slot.cast()
    }

    /// The value's code now: loaded from the slot with acquire ordering, so that code a reload
    /// published is seen whole.
    #[inline(always)]
    unsafe fn code(&self) -> usize {
        (*self.slot()).load(Ordering::Acquire)
    }

    /// Calls the value as a `(Int) -> Unit` function with `word`: loads the code from the
    /// descriptor's slot and calls it with the object's reference and `word`.
    ///
    /// # Safety
    ///
    /// The value must be a live function value of type `(Int) -> Unit`.
    pub unsafe fn call_with_word(&self, word: u64) -> ErrorWord {
        crate::unwind::protected_call2(self.code(), self.reference as u64, word).0
    }

    /// Calls the value as a composable `compose () -> Unit` function, with the composer word
    /// `composer` and the one change word `changed`, the calling convention of composable
    /// function values (`code-generation`, composable signatures): what Compose's runtime does
    /// in `invokeComposable` (D4 of `compose-library-in-prism`).
    ///
    /// # Safety
    ///
    /// The value must be a live function value of type `compose () -> Unit`.
    pub unsafe fn call_composable(&self, composer: u64, changed: u64) -> ErrorWord {
        let mut arguments = [self.reference as u64, composer, changed, 0, 0, 0, 0, 0];
        crate::unwind::protected_call(self.code(), &mut arguments)
    }

    /// Calls the value as a `() -> Unit` function.
    ///
    /// # Safety
    ///
    /// The value must be a live function value of type `() -> Unit`.
    pub unsafe fn call(&self) -> ErrorWord {
        crate::unwind::protected_call1(self.code(), self.reference as u64).0
    }

    /// Calls the value as a `() -> T` function whose `T` is one word (an object, an interface
    /// value, a word), and gives its error and the word it returned, owned by the caller.
    ///
    /// # Safety
    ///
    /// The value must be a live function value of such a type.
    pub unsafe fn call_returning_word(&self) -> (ErrorWord, u64) {
        crate::unwind::protected_call1(self.code(), self.reference as u64)
    }

    /// Calls the value as a `(Bool) -> Unit` function with `value`, passed as one byte, 0 or 1,
    /// as closure code takes a `Bool`.
    ///
    /// # Safety
    ///
    /// The value must be a live function value of type `(Bool) -> Unit`.
    pub unsafe fn call_with_bool(&self, value: bool) -> ErrorWord {
        crate::unwind::protected_call2(self.code(), self.reference as u64, u64::from(value)).0
    }

    /// Calls the value as a `(String) -> Unit` function with `value`, which the callee is lent
    /// (D3 of `count-optimizer`): the reference is held for the whole call and released once
    /// it returned, or raised.
    ///
    /// # Safety
    ///
    /// The value must be a live function value of type `(String) -> Unit`.
    pub unsafe fn call_with_string(&self, value: SharedString) -> ErrorWord {
        let error = crate::unwind::protected_call2(
            self.code(),
            self.reference as u64,
            value.reference() as u64,
        )
        .0;
        drop(value);
        error
    }

    /// Calls the value as a function of three parameters held in memory whose result is held
    /// in memory too, as a measure policy `MeasureScope.(&List<Measurable>, Constraints) ->
    /// MeasureResult` is (D8 of `layout-primitive`): the result's address first, then the
    /// object's reference and the three parameters' addresses, the receiver first.
    ///
    /// # Safety
    ///
    /// The value must be a live function value of such a type, `result` must point at
    /// writable storage for its result, and each parameter at a value of its type that the
    /// callee only reads (the receiver and the `Copy` constraints are copies the callee may
    /// not keep, and the list is borrowed).
    pub unsafe fn call_with_addresses(
        &self,
        result: *mut u8,
        first: *const u8,
        second: *const u8,
        third: *const u8,
    ) -> ErrorWord {
        let mut arguments = [
            result as u64,
            self.reference as u64,
            first as u64,
            second as u64,
            third as u64,
            0,
            0,
            0,
        ];
        crate::unwind::protected_call(self.code(), &mut arguments)
    }

    /// [`FunctionValue::call_with_addresses`] with four parameters, as the element measurer
    /// `MeasureScope.(&ModifierElement, Measurable, Constraints) -> MeasureResult` of
    /// `/prism/compose/ui` is called (D2 of `layout-in-prism`).
    ///
    /// # Safety
    ///
    /// As for [`FunctionValue::call_with_addresses`].
    pub unsafe fn call_with_four_addresses(
        &self,
        result: *mut u8,
        first: *const u8,
        second: *const u8,
        third: *const u8,
        fourth: *const u8,
    ) -> ErrorWord {
        let mut arguments = [
            result as u64,
            self.reference as u64,
            first as u64,
            second as u64,
            third as u64,
            fourth as u64,
            0,
            0,
        ];
        crate::unwind::protected_call(self.code(), &mut arguments)
    }

    /// Calls the value as a `() -> Unit` function: [`FunctionValue::call`].
    ///
    /// # Safety
    ///
    /// The value must be a live function value of type `() -> Unit`.
    pub unsafe fn call_unit(&self) -> ErrorWord {
        self.call()
    }

    /// Whether the value may be kept and compared: its descriptor has an equality entry.
    ///
    /// # Safety
    ///
    /// The value must be live.
    pub unsafe fn is_keepable(&self) -> bool {
        (*self.descriptor()).equals.is_some()
    }

    /// Whether the value's object is in the frame of the function that built it.
    ///
    /// # Safety
    ///
    /// The value must be live.
    pub unsafe fn is_in_frame(&self) -> bool {
        (*ObjectHeader::of(self.reference)).count & FRAME_BIT != 0
    }

    /// Ends the program when the value's object is still in a frame: every runtime entry that
    /// keeps a function value must receive a heap or static object (task 2.1b of
    /// `shared-function-values`).
    ///
    /// # Safety
    ///
    /// The value must be live.
    #[inline(always)]
    pub unsafe fn assert_not_in_frame(&self) {
        if self.is_in_frame() {
            frame_closure_kept();
        }
    }

    /// A share of the value, to keep: a heap object counted once more, a static object as it
    /// is, and an object in a frame promoted ([`prism_rt_closure_promote`]). The result is
    /// never in a frame.
    ///
    /// # Safety
    ///
    /// The value must be live, and not a closure that borrows its frame.
    pub unsafe fn share(&self) -> FunctionValue {
        FunctionValue {
            reference: prism_rt_closure_share(self.reference),
        }
    }

    /// Takes ownership of a function value lent to a Group-2 `@Keeper` / `@DrivesComposition`
    /// entry (`prism_compose_start_composable`, `prism_compose_set_composable`,
    /// `prism_ui_run_app`):
    /// - a heap or static closure (`FRAME_BIT == 0`) is retained via [`prism_rt_closure_share`];
    /// - a described non-borrowing frame closure (`FRAME_BIT != 0`, `BORROWING == 0`) is
    ///   promoted to the heap via [`prism_rt_closure_promote`] and asserted not in a frame;
    /// - a borrowing frame closure (`FRAME_BIT != 0`, `BORROWING != 0`), whose frame lifetime
    ///   Group 2's `@Keeper` / `runApp` borrow rules statically enforce, stays in place so
    ///   releasing it on disposal is a no-op.
    ///
    /// # Safety
    ///
    /// `reference` must refer to a live closure object on the program thread.
    pub unsafe fn share_for_keeper(reference: *mut u8) -> FunctionValue {
        let header = ObjectHeader::of(reference);
        if (*header).count & FRAME_BIT != 0 {
            let table = &*ClosureTable::of((*header).descriptor);
            if table.flags & closure::BORROWING != 0 {
                return FunctionValue { reference };
            }
        }
        let owned = FunctionValue {
            reference: prism_rt_closure_share(reference),
        };
        owned.assert_not_in_frame();
        owned
    }

    /// Whether `self` and `other` are equal (D8): one object, or two objects of one
    /// descriptor that has an equality entry, which finds their captures equal. Any other
    /// pair is unequal.
    ///
    /// # Safety
    ///
    /// Both values must be live.
    pub unsafe fn equals(&self, other: &FunctionValue) -> bool {
        if self.reference == other.reference {
            return true;
        }
        if self.reference.is_null() || other.reference.is_null() {
            return false;
        }
        let descriptor = self.descriptor();
        if !std::ptr::eq(descriptor, other.descriptor()) {
            return false;
        }
        match (*descriptor).equals {
            Some(equals) => equals(self.reference, other.reference) != 0,
            None => false,
        }
    }

    /// Compares two live closure objects without ever running program code: returns
    /// `Some(true/false)` when the answer is decided in pure Rust (same pointer, different
    /// descriptors, no equality entry, or same described descriptor with no `CAPTURE_FUNCTION`
    /// capture that might invoke generated equality), and `None` only when a capture may run
    /// user code and must be compared outside any runtime state borrow.
    ///
    /// # Safety
    ///
    /// Both values must be live.
    #[inline]
    pub unsafe fn described_equal_without_user_code(&self, other: &FunctionValue) -> Option<bool> {
        if self.reference == other.reference {
            return Some(true);
        }
        if self.reference.is_null() || other.reference.is_null() {
            return Some(false);
        }
        let descriptor = self.descriptor();
        if !std::ptr::eq(descriptor, other.descriptor()) {
            return Some(false);
        }
        if (*descriptor).equals.is_none() {
            return Some(false);
        }
        let table = &*ClosureTable::of(descriptor);
        if table.flags & closure::DESCRIBED == 0 {
            return None;
        }
        for capture in table.captures() {
            if capture.kind == CAPTURE_FUNCTION {
                return None;
            }
            if !captures_equal(capture, self.reference, other.reference) {
                return Some(false);
            }
        }
        Some(true)
    }

    /// Whether discarding this frame closure invokes a drop entry.
    ///
    /// # Safety
    ///
    /// The value must be a live non-null closure object.
    #[inline(always)]
    pub unsafe fn has_drop(&self) -> bool {
        (*self.descriptor()).drop.is_some()
    }

    /// The value to store of a candidate its one holder gives up: a heap or a static object
    /// as it is, and an object in a frame moved to the heap ([`prism_rt_closure_move`]), the
    /// new object taking over what the frame object held.
    ///
    /// # Safety
    ///
    /// The value must be live, and the caller its one holder; a frame object is dead
    /// afterwards.
    pub unsafe fn keep(self) -> FunctionValue {
        if self.is_in_frame() {
            return FunctionValue {
                reference: prism_rt_closure_move(self.reference),
            };
        }
        self
    }

    /// Gives up a candidate that is not kept ([`prism_rt_closure_discard`]): a heap object is
    /// released, and an object in a frame gives up what it captured.
    ///
    /// # Safety
    ///
    /// The value must be live, and the caller its one holder: nothing may use it afterwards.
    pub unsafe fn discard(self) {
        prism_rt_closure_discard(self.reference)
    }

    /// Releases the value: the release of its object, which destroys a heap object with its
    /// last reference and does nothing to a static object or to one in a frame.
    ///
    /// # Safety
    ///
    /// The value must be live, and is released once: nothing may use it afterwards.
    pub unsafe fn release(self) {
        crate::object::prism_rt_object_release(self.reference)
    }
}

/// The table of the closure object `reference` refers to.
#[inline(always)]
unsafe fn table_of<'a>(reference: *const u8) -> &'a ClosureTable {
    &*ClosureTable::of((*ObjectHeader::of(reference.cast_mut())).descriptor)
}

/// A new object of the closure descriptor `descriptor` on the heap, counted once, whose
/// captures the caller writes: what building an owning closure does. Its creation site is
/// where the closure's lambda is written, which its table holds.
///
/// # Safety
///
/// `descriptor` must be a closure's descriptor, valid for as long as the object lives.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_allocate(descriptor: *const TypeDescriptor) -> *mut u8 {
    crate::object::allocate(descriptor, (*ClosureTable::of(descriptor)).site)
}

/// A new part closure object of the closure descriptor `descriptor` on the heap, counted once
/// with [`prism_object::PART_BIT`] set, whose capture at offset 0 is the owner reference (D11
/// of `shared-function-values`).
///
/// # Safety
///
/// `descriptor` must be a part closure's descriptor, valid for as long as the object lives.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_allocate_part(
    descriptor: *const TypeDescriptor,
) -> *mut u8 {
    crate::object::allocate_part(descriptor, (*ClosureTable::of(descriptor)).site)
}

/// The promoting share of the function value `reference` (D3, D11): what keeping a value of
/// function type does. A heap object is counted once more and a static one too, harmlessly; a
/// part closure counts both itself and its owner; an object in a frame is promoted. The result
/// is the reference to store, which is never in a frame.
///
/// # Safety
///
/// `reference` must refer to a live closure object, on the thread that runs the program.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_share(reference: *mut u8) -> *mut u8 {
    let header = ObjectHeader::of(reference);
    let count = (*header).count;
    if count & PART_FLAG != 0 {
        (*header).count = count.wrapping_add(ONE_REFERENCE);
        crate::object::retain_part_owner(reference);
        return reference;
    }
    if count & FRAME_BIT != 0 {
        return prism_rt_closure_promote(reference);
    }
    (*header).count = count.wrapping_add(ONE_REFERENCE);
    reference
}

/// Retains the function value `reference` in place without promoting a frame object (D11 of
/// `shared-function-values`): for a part closure, counts both the closure and its owner; for
/// any other closure object, increments its count word alone.
///
/// # Safety
///
/// `reference` must refer to a live closure object, on the thread that runs the program.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_retain_in_place(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    let count = (*header).count;
    (*header).count = count.wrapping_add(ONE_REFERENCE);
    if count & PART_FLAG != 0 {
        crate::object::retain_part_owner(reference);
    }
}

/// Adjusts `holder`'s count after storing a function value `reference` (or `null`) directly
/// into a function-typed property of `holder` (D11 of `shared-function-values`): when
/// `reference` is a part closure owned by `holder`, decrements `holder`'s count by one so the
/// property's reference does not keep `holder` alive.
///
/// # Safety
///
/// `reference` must be null or a live closure object whose owned share was just written into
/// `holder`'s property; `holder` must be a live class object whose count is at least 2 when
/// `reference` is a part closure owned by `holder`.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_part_closure_store_to_owner(reference: *mut u8, holder: *mut u8) {
    if reference.is_null() {
        return;
    }
    let header = ObjectHeader::of(reference);
    if (*header).count & PART_FLAG != 0 {
        let owner = *reference.cast::<*mut u8>();
        if owner == holder {
            let holder_header = ObjectHeader::of(holder);
            let next = (*holder_header).count.wrapping_sub(ONE_REFERENCE);
            debug_assert!(
                next >= ONE_REFERENCE,
                "owner count underflowed while storing its own part closure"
            );
            (*holder_header).count = next;
        }
    }
}

/// Releases the function value `reference` (or `null`) held directly in a function-typed
/// property of `holder` (D11 of `shared-function-values`): when `reference` is a part closure
/// owned by `holder`, releases `reference` without decrementing `holder`; otherwise performs
/// an ordinary object release.
///
/// # Safety
///
/// `reference` must be null or a live closure object reference held by `holder`'s property;
/// `holder` must be the class object that held it.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_part_closure_release_from_owner(
    reference: *mut u8,
    holder: *mut u8,
) {
    if reference.is_null() {
        return;
    }
    let header = ObjectHeader::of(reference);
    if (*header).count & PART_FLAG != 0 {
        let owner = *reference.cast::<*mut u8>();
        if owner == holder {
            crate::object::release_without_owner(reference);
            return;
        }
    }
    crate::object::release(reference);
}

/// Traces a function value (or `null`) held in an outside position (a struct, enum, or box
/// field rather than a direct function-typed property of a class): visits the closure object,
/// and for a part closure also visits its owner so self-cycles through nested values are
/// reported (D11 of `shared-function-values`).
///
/// # Safety
///
/// `reference` must be null or a live closure object reference.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_trace_function_outside(
    reference: *mut u8,
    visit: VisitFunction,
    context: *mut u8,
) {
    if reference.is_null() {
        return;
    }
    visit(context, reference);
    if (*ObjectHeader::of(reference)).count & PART_FLAG != 0 {
        let owner = *reference.cast::<*mut u8>();
        visit(context, owner);
    }
}

/// Writes to `destination` a promoting share of the function value (or `null`) at `source`:
/// the clone glue of every function type and nullable function type (D3 of
/// `shared-function-values`).
///
/// # Safety
///
/// `source` must hold a live closure object reference or null, and `destination` must be
/// valid for writing a pointer.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_share_at(
    destination: *mut *mut u8,
    source: *const *mut u8,
) {
    let reference = *source;
    let shared = if reference.is_null() {
        reference
    } else {
        prism_rt_closure_share(reference)
    };
    destination.write(shared);
}

/// Copies `size <= 24` capture bytes from the 16-byte-aligned frame closure `reference` to the
/// 16-byte-aligned heap closure `object` without calling `memcpy`, so the fast path of
/// [`prism_rt_closure_promote`] and [`prism_rt_closure_move`] stays a leaf function with no
/// stack frame.
#[inline(always)]
unsafe fn copy_small_captures(reference: *const u8, object: *mut u8, size: usize) {
    match size {
        4 => object.cast::<u32>().write(reference.cast::<u32>().read()),
        8 => object.cast::<u64>().write(reference.cast::<u64>().read()),
        12 => {
            object.cast::<u64>().write(reference.cast::<u64>().read());
            object
                .add(8)
                .cast::<u32>()
                .write(reference.add(8).cast::<u32>().read());
        }
        16 => {
            object.cast::<u64>().write(reference.cast::<u64>().read());
            object
                .add(8)
                .cast::<u64>()
                .write(reference.add(8).cast::<u64>().read());
        }
        24 => {
            object.cast::<u64>().write(reference.cast::<u64>().read());
            object
                .add(8)
                .cast::<u64>()
                .write(reference.add(8).cast::<u64>().read());
            object
                .add(16)
                .cast::<u64>()
                .write(reference.add(16).cast::<u64>().read());
        }
        _ => {
            let mut copied = 0usize;
            while copied + 8 <= size {
                object
                    .add(copied)
                    .cast::<u64>()
                    .write(reference.add(copied).cast::<u64>().read());
                copied += 8;
            }
            if copied + 4 <= size {
                object
                    .add(copied)
                    .cast::<u32>()
                    .write(reference.add(copied).cast::<u32>().read());
                copied += 4;
            }
            while copied < size {
                object.add(copied).write(reference.add(copied).read());
                copied += 1;
            }
        }
    }
}

/// Cold/slow path of [`prism_rt_closure_move`]: validates flags (ending the program on a
/// borrowing or undescribed closure), allocates via the full allocator path (recording under
/// `--check-allocations` or refilling the pool), and copies environments of any size.
/// Declared `extern "C"` so the entry points tail-call it with no stack frame on their fast path.
#[cold]
#[inline(never)]
unsafe extern "C" fn move_closure_slow(reference: *mut u8) -> *mut u8 {
    let descriptor = (*ObjectHeader::of(reference)).descriptor;
    let table = &*ClosureTable::of(descriptor);
    if table.flags & (closure::BORROWING | closure::PART) != 0
        || table.flags & closure::DESCRIBED == 0
    {
        crate::panic::report_fatal(
            "internal error: a closure that borrows its frame, is a part closure, or holds a value with one owner, was kept by a share",
        );
    }
    let object = crate::object::allocate(descriptor, table.site);
    std::ptr::copy_nonoverlapping(reference.cast_const(), object, (*descriptor).size);
    object
}

/// Cold/slow path of [`prism_rt_closure_promote`]: handles closures with counted captures
/// (`drop.is_some()`), environments larger than 24 bytes, pool refills, checked runs, and
/// invalid flag checks.
/// Declared `extern "C"` so [`prism_rt_closure_promote`] tail-calls it with no stack frame.
#[cold]
#[inline(never)]
unsafe extern "C" fn promote_closure_slow(reference: *mut u8) -> *mut u8 {
    let object = move_closure_slow(reference);
    let descriptor = (*ObjectHeader::of(object)).descriptor;
    if (*descriptor).drop.is_none() {
        return object;
    }
    for capture in (*ClosureTable::of(descriptor)).captures() {
        let place = object.add(capture.offset as usize);
        match capture.kind {
            CAPTURE_STRING | CAPTURE_OBJECT => {
                crate::object::prism_rt_object_retain(*place.cast::<*mut u8>())
            }
            CAPTURE_FUNCTION => {
                let reference = *place.cast::<*mut u8>();
                if !reference.is_null() {
                    *place.cast::<*mut u8>() = prism_rt_closure_share(reference);
                }
            }
            CAPTURE_WORD => crate::word::prism_rt_word_retain(*place.cast::<u64>()),
            _ => {}
        }
    }
    object
}

/// Promotes the closure object in a frame `reference` refers to (D3): a new object of its
/// descriptor on the heap, counted once, holding a copy of its captures with a share of each
/// string, object and word among them. The frame object stays valid for its frame and keeps
/// what it holds. The new object's creation site is where the closure's lambda is written.
///
/// A closure that borrows its frame, or whose captures its table does not describe, is never
/// promoted: reaching here with one is a compiler bug, and ends the program.
///
/// # Safety
///
/// `reference` must refer to a live closure object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_promote(reference: *mut u8) -> *mut u8 {
    let descriptor = (*ObjectHeader::of(reference)).descriptor;
    let table = &*ClosureTable::of(descriptor);
    let size = (*descriptor).size;
    if table.flags & (closure::BORROWING | closure::PART | closure::DESCRIBED) == closure::DESCRIBED
        && (*descriptor).drop.is_none()
        && size <= 24
    {
        let object = crate::object::allocate_quickly(descriptor);
        if !object.is_null() {
            copy_small_captures(reference.cast_const(), object, size);
            return object;
        }
    }
    promote_closure_slow(reference)
}

/// Moves the closure object in a frame `reference` refers to onto the heap: a new object of
/// its descriptor, counted once, holding the frame object's captures, which it takes over
/// without counting them again. What the composition does with a candidate it keeps (D10):
/// the candidate owned what it captured, and is dead afterwards.
///
/// A closure that borrows its frame, or whose captures its table does not describe, is never
/// moved: reaching here with one is a compiler bug, and ends the program.
///
/// # Safety
///
/// `reference` must refer to a live closure object in a frame that its one holder gives up.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_move(reference: *mut u8) -> *mut u8 {
    let descriptor = (*ObjectHeader::of(reference)).descriptor;
    let table = &*ClosureTable::of(descriptor);
    let size = (*descriptor).size;
    if table.flags & (closure::BORROWING | closure::PART | closure::DESCRIBED) == closure::DESCRIBED
        && size <= 24
    {
        let object = crate::object::allocate_quickly(descriptor);
        if !object.is_null() {
            copy_small_captures(reference.cast_const(), object, size);
            return object;
        }
    }
    move_closure_slow(reference)
}

/// Gives up the closure object `reference` refers to, for its one holder: a candidate the
/// composition did not keep, or one its frame held when an error unwound it. A heap object is
/// released, a static one left as it is, and an object in a frame gives up the strings,
/// objects and words it captured, which it owned, through its descriptor's drop entry.
///
/// # Safety
///
/// `reference` must refer to a live closure object that nothing uses afterwards.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_discard(reference: *mut u8) {
    let header = ObjectHeader::of(reference);
    if (*header).count & FRAME_BIT == 0 {
        return crate::object::prism_rt_object_release(reference);
    }
    if let Some(drop) = (*(*header).descriptor).drop {
        drop(reference)
    }
}

/// [`prism_rt_closure_discard`] of the function value the place at `place` holds: the glue of
/// the record of a candidate built in a frame, which an unwinding error runs.
///
/// # Safety
///
/// `place` must hold a function value [`prism_rt_closure_discard`] accepts.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_discard_at(place: *mut u8) {
    prism_rt_closure_discard(*place.cast::<*mut u8>())
}

/// The drop entry of a closure whose table describes its captures: gives up each string,
/// object and word the object at `reference` holds, in capture order.
///
/// # Safety
///
/// `reference` must refer to a closure object being destroyed, whose captures are live.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_drop(reference: *mut u8) {
    for capture in table_of(reference).captures() {
        let place = reference.add(capture.offset as usize);
        match capture.kind {
            CAPTURE_STRING | CAPTURE_OBJECT => {
                crate::object::prism_rt_object_release(*place.cast::<*mut u8>())
            }
            CAPTURE_FUNCTION => {
                let reference = *place.cast::<*mut u8>();
                if !reference.is_null() {
                    crate::object::prism_rt_object_release(reference);
                }
            }
            CAPTURE_WORD => crate::word::prism_rt_word_release(*place.cast::<u64>()),
            _ => {}
        }
    }
}

/// The trace entry of a closure whose table describes its captures: calls `visit` with each
/// object the closure object at `reference` holds, a word's when it is a reference.
///
/// # Safety
///
/// `reference` must refer to a live closure object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_trace(
    reference: *const u8,
    visit: VisitFunction,
    context: *mut u8,
) {
    for capture in table_of(reference).captures() {
        let place = reference.add(capture.offset as usize);
        match capture.kind {
            CAPTURE_STRING | CAPTURE_OBJECT => visit(context, *place.cast::<*mut u8>()),
            CAPTURE_FUNCTION => {
                let reference = *place.cast::<*mut u8>();
                if !reference.is_null() {
                    visit(context, reference);
                }
            }
            CAPTURE_WORD => {
                let word = *place.cast::<u64>();
                if prism_object::word::is_reference(word) {
                    visit(context, word as *mut u8)
                }
            }
            _ => {}
        }
    }
}

/// Whether the captures `capture` describes are equal in the objects at `left` and `right`.
unsafe fn captures_equal(capture: &Capture, left: *const u8, right: *const u8) -> bool {
    let (left, right) = (
        left.add(capture.offset as usize),
        right.add(capture.offset as usize),
    );
    match capture.kind {
        CAPTURE_BITS_8 => *left == *right,
        CAPTURE_BITS_16 => {
            left.cast::<u16>().read_unaligned() == right.cast::<u16>().read_unaligned()
        }
        CAPTURE_BITS_32 => {
            left.cast::<u32>().read_unaligned() == right.cast::<u32>().read_unaligned()
        }
        // Kotlin's boxed comparison (D8 of `shared-function-values`): every NaN equals itself
        // and `-0.0` differs from `0.0`.
        CAPTURE_FLOAT => {
            crate::word::float_bits(left.cast::<u32>().read_unaligned())
                == crate::word::float_bits(right.cast::<u32>().read_unaligned())
        }
        CAPTURE_DOUBLE => {
            crate::word::double_bits(left.cast::<f64>().read_unaligned())
                == crate::word::double_bits(right.cast::<f64>().read_unaligned())
        }
        CAPTURE_STRING => {
            crate::string::prism_rt_string_equals(*left.cast::<*const u8>(), *right.cast()) != 0
        }
        CAPTURE_FUNCTION => FunctionValue::from_reference(*left.cast::<*mut u8>())
            .equals(&FunctionValue::from_reference(*right.cast::<*mut u8>())),
        CAPTURE_WORD => crate::word::prism_rt_word_identical(*left.cast(), *right.cast()) != 0,
        // An object or cell by identity, an address and 8 bytes as they are.
        _ => left.cast::<u64>().read_unaligned() == right.cast::<u64>().read_unaligned(),
    }
}

/// The equality entry of a comparable closure whose table describes its captures: 1 when the
/// two objects of one descriptor at `left` and `right` hold equal captures, each compared by
/// its kind: bits as they are, a number and a string with `==`, an object and an address by
/// identity, a word as a kept word is. A closure that captures nothing equals itself.
///
/// # Safety
///
/// `left` and `right` must refer to live closure objects of one descriptor.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_equals(left: *const u8, right: *const u8) -> u8 {
    u8::from(
        table_of(left)
            .captures()
            .iter()
            .all(|capture| captures_equal(capture, left, right)),
    )
}

/// The hash entry of every closure (D8): a hash of its descriptor's address, the same for two
/// equal function values whatever they capture.
///
/// # Safety
///
/// `reference` must refer to a live closure object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_hash(reference: *const u8) -> i32 {
    let descriptor = (*ObjectHeader::of(reference.cast_mut())).descriptor as usize as u64;
    crate::word::prism_rt_long_hash((descriptor >> 4) as i64)
}

/// The text entry of every closure (D8): its function type's text, the descriptor's name, as
/// a new string the caller owns.
///
/// # Safety
///
/// `reference` must refer to a live closure object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_closure_text(reference: *const u8) -> *mut u8 {
    let descriptor = &*(*ObjectHeader::of(reference.cast_mut())).descriptor;
    SharedString::new(descriptor.name()).into_owned()
}

/// `==` of two function values (D8): [`FunctionValue::equals`] of the closure objects `left`
/// and `right` refer to.
///
/// # Safety
///
/// `left` and `right` must refer to live closure objects.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_function_value_equals(left: *mut u8, right: *mut u8) -> u8 {
    u8::from(FunctionValue::from_reference(left).equals(&FunctionValue::from_reference(right)))
}

/// `f.equals(other: Any?)` (D8): compares the live closure object `left` (which may live in a
/// frame) against the uniform word `right` (`null`, immediate, or object reference), without
/// promoting `left` or taking ownership of `right`.
///
/// # Safety
///
/// `left` must refer to a live closure object, and `right` must be a valid word whose
/// reference, if any, is to a live object.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_function_value_equals_word(left: *const u8, right: u64) -> u8 {
    if !prism_object::word::is_reference(right) {
        return 0;
    }
    u8::from(
        FunctionValue::from_reference(left.cast_mut())
            .equals(&FunctionValue::from_reference(right as *mut u8)),
    )
}

/// The equality glue of every function type (`code-generation`, "Kept Values and References
/// Are Compared by Equality Glue"), which type descriptors and comparisons name rather than
/// each unit generating its own: the function values at `left` and `right` are equal when
/// [`FunctionValue::equals`] finds them so.
///
/// # Safety
///
/// `left` and `right` must hold live function values.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_function_value_equals_at(
    left: *const FunctionValue,
    right: *const FunctionValue,
) -> u8 {
    u8::from((*left).equals(&*right))
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_object::closure::{CAPTURE_ADDRESS, CAPTURE_BITS_64, DESCRIBED};
    use std::cell::Cell;

    thread_local! {
        static SEEN: Cell<u64> = const { Cell::new(0) };
        static DROPS: Cell<u32> = const { Cell::new(0) };
    }

    unsafe extern "C" fn first(environment: *mut u8, word: u64) -> u64 {
        SEEN.with(|seen| seen.set(*environment.cast::<u64>() + word));
        0
    }

    unsafe extern "C" fn second(_: *mut u8, word: u64) -> u64 {
        SEEN.with(|seen| seen.set(word * 100));
        0
    }

    unsafe extern "C" fn count_drop(_: *mut u8) {
        DROPS.with(|drops| drops.set(drops.get() + 1));
    }

    fn leak(descriptor: Descriptor) -> &'static Descriptor {
        Box::leak(Box::new(descriptor))
    }

    fn slot(code: usize) -> &'static AtomicUsize {
        Box::leak(Box::new(AtomicUsize::new(code)))
    }

    #[test]
    fn a_call_goes_through_the_slot_with_the_object_as_its_environment() {
        let _lock = crate::test_lock();
        crate::output::start(Vec::new(), true);
        let slot = slot(first as *const () as usize);
        let descriptor = leak(Descriptor::new(slot, 8));
        let value = unsafe { FunctionValue::allocate(descriptor, 5u64) };
        assert!(unsafe { value.call_with_word(2) }.is_none());
        assert_eq!(SEEN.with(Cell::get), 7, "the object's capture is read");
        // A repointed slot is followed by the value built before.
        slot.store(second as *const () as usize, Ordering::Release);
        assert!(unsafe { value.call_with_word(3) }.is_none());
        assert_eq!(SEEN.with(Cell::get), 300);
        assert_eq!(unsafe { value.slot() }, slot as *const AtomicUsize);
        unsafe { value.release() };
        assert_eq!(crate::finish(), 0, "the object was freed");
    }

    #[test]
    fn release_destroys_a_heap_object_once_and_leaves_a_frame_object() {
        let _lock = crate::test_lock();
        crate::output::start(Vec::new(), true);
        let slot = slot(first as *const () as usize);
        let with_drop = leak(Descriptor::new(slot, 8).with_drop(count_drop));
        DROPS.with(|drops| drops.set(0));
        unsafe {
            let value = FunctionValue::allocate(with_drop, 1u64);
            let other = value.share();
            assert_eq!(other.reference, value.reference, "a heap object is counted");
            value.release();
            assert_eq!(DROPS.with(Cell::get), 0, "another reference holds it");
            other.release();
            assert_eq!(DROPS.with(Cell::get), 1);
            let frame = FrameClosure::new(with_drop, 2u64);
            assert!(frame.value().is_in_frame());
            frame.value().release();
            frame.value().release();
            assert_eq!(
                DROPS.with(Cell::get),
                1,
                "a frame object is never destroyed"
            );
        }
        assert_eq!(crate::finish(), 0);
    }

    #[test]
    fn a_value_is_one_word_read_from_its_address() {
        let slot = slot(first as *const () as usize);
        let descriptor = leak(Descriptor::new(slot, 8));
        let frame = FrameClosure::new(descriptor, 9u64);
        let stored = frame.value();
        let read = unsafe { FunctionValue::read_from((&stored as *const FunctionValue).cast()) };
        assert_eq!(read, stored);
        assert_eq!(std::mem::size_of::<FunctionValue>(), 8);
        assert_eq!(
            unsafe { read.descriptor() },
            &descriptor.descriptor as *const TypeDescriptor
        );
    }

    thread_local! {
        static FLAGS: Cell<u8> = const { Cell::new(0) };
        static STRING: Cell<usize> = const { Cell::new(0) };
    }

    unsafe extern "C" fn take_bool(environment: *mut u8, value: u8) -> u64 {
        FLAGS.with(|flags| flags.set(*environment + value));
        0
    }

    unsafe extern "C" fn take_string(_: *mut u8, value: *mut u8) -> u64 {
        // Closure code is lent its parameters.
        let value = SharedString::from_borrowed(value);
        STRING.with(|length| length.set(value.view().length()));
        0
    }

    #[test]
    fn calls_with_a_bool_and_with_a_string_the_callee_frees() {
        let _lock = crate::test_lock();
        crate::output::start(Vec::new(), true);
        let descriptor = leak(Descriptor::new(slot(take_bool as *const () as usize), 8));
        let frame = FrameClosure::new(descriptor, 10u64);
        assert!(unsafe { frame.value().call_with_bool(true) }.is_none());
        assert_eq!(FLAGS.with(Cell::get), 11);
        let descriptor = leak(Descriptor::new(slot(take_string as *const () as usize), 0));
        let frame = FrameClosure::new(descriptor, ());
        assert!(unsafe { frame.value().call_with_string(SharedString::new("abc")) }.is_none());
        assert_eq!(STRING.with(Cell::get), 3);
        assert_eq!(crate::finish(), 0, "the callee freed the string");
    }

    /// A descriptor as generated code lays one out for a closure the table describes: the
    /// runtime's entries, and one record per capture.
    #[repr(C)]
    struct Described<const N: usize> {
        head: Descriptor,
        captures: [Capture; N],
    }

    fn described<const N: usize>(
        size: usize,
        flags: u32,
        captures: [Capture; N],
    ) -> &'static Descriptor {
        let mut head = Descriptor::new(slot(first as *const () as usize), size)
            .with_drop(prism_rt_closure_drop)
            .with_equals(prism_rt_closure_equals);
        head.descriptor.trace = Some(prism_rt_closure_trace);
        head.table.flags = flags;
        head.table.capture_count = N as u32;
        &Box::leak(Box::new(Described { head, captures })).head
    }

    fn capture(kind: u32, offset: u32) -> Capture {
        Capture { kind, offset }
    }

    #[test]
    fn described_closures_compare_by_their_captures() {
        let _lock = crate::test_lock();
        crate::output::start(Vec::new(), true);
        let numbers = described(
            16,
            DESCRIBED,
            [capture(CAPTURE_BITS_64, 0), capture(CAPTURE_DOUBLE, 8)],
        );
        let frame = |a: u64, b: f64| FrameClosure::new(numbers, (a, b));
        unsafe {
            let (one, same, other) = (frame(1, 2.0), frame(1, 2.0), frame(1, 3.0));
            assert!(one.value().equals(&one.value()), "one object");
            assert!(one.value().equals(&same.value()));
            assert!(!one.value().equals(&other.value()));
            let nan = frame(1, f64::NAN);
            assert!(
                nan.value().equals(&nan.value()),
                "one object, whatever it holds"
            );
            assert!(
                nan.value().equals(&frame(1, f64::NAN).value()),
                "D8: NaN equals NaN"
            );
            assert!(
                !frame(1, 0.0).value().equals(&frame(1, -0.0).value()),
                "D8: -0.0 differs from 0.0"
            );
            let floats = described(4, DESCRIBED, [capture(CAPTURE_FLOAT, 0)]);
            assert!(FrameClosure::new(floats, f32::NAN)
                .value()
                .equals(&FrameClosure::new(floats, f32::NAN).value()));
            assert!(!FrameClosure::new(floats, 0.0f32)
                .value()
                .equals(&FrameClosure::new(floats, -0.0f32).value()));
            // Nested function capture compares by `FunctionValue::equals` and handles null.
            let wrapper = described(8, DESCRIBED, [capture(CAPTURE_FUNCTION, 0)]);
            let inner_a = FrameClosure::new(numbers, (1u64, 2.0f64));
            let inner_b = FrameClosure::new(numbers, (1u64, 2.0f64));
            let inner_c = FrameClosure::new(numbers, (1u64, 3.0f64));
            let wrap_a = FrameClosure::new(wrapper, inner_a.value().reference);
            let wrap_b = FrameClosure::new(wrapper, inner_b.value().reference);
            let wrap_c = FrameClosure::new(wrapper, inner_c.value().reference);
            let wrap_null_1 = FrameClosure::new(wrapper, std::ptr::null_mut::<u8>());
            let wrap_null_2 = FrameClosure::new(wrapper, std::ptr::null_mut::<u8>());
            assert!(wrap_a.value().equals(&wrap_b.value()));
            assert!(!wrap_a.value().equals(&wrap_c.value()));
            assert!(wrap_null_1.value().equals(&wrap_null_2.value()));
            assert!(!wrap_a.value().equals(&wrap_null_1.value()));
            assert_eq!(
                prism_rt_function_value_equals_word(one.value().reference, 0),
                0
            );
            assert_eq!(
                prism_rt_function_value_equals_word(
                    one.value().reference,
                    prism_object::word::narrow(prism_object::word::INT, 1)
                ),
                0
            );
            assert_eq!(
                prism_rt_function_value_equals_word(
                    one.value().reference,
                    same.value().reference as u64
                ),
                1
            );
            assert_eq!(
                prism_rt_function_value_equals_word(
                    one.value().reference,
                    other.value().reference as u64
                ),
                0
            );
            // Another closure with equal captures is another function.
            let twin = described(
                16,
                DESCRIBED,
                [capture(CAPTURE_BITS_64, 0), capture(CAPTURE_DOUBLE, 8)],
            );
            assert!(!one
                .value()
                .equals(&FrameClosure::new(twin, (1u64, 2.0f64)).value()));
            assert_eq!(
                prism_rt_closure_hash(one.value().reference),
                prism_rt_closure_hash(other.value().reference),
                "equal values hash alike, and so do all of one closure"
            );
            // A closure without an equality entry equals only itself.
            let plain = leak(Descriptor::new(slot(first as *const () as usize), 8));
            let (a, b) = (
                FrameClosure::new(plain, 1u64),
                FrameClosure::new(plain, 1u64),
            );
            assert!(a.value().equals(&a.value()));
            assert!(!a.value().equals(&b.value()));
            assert!(!a.value().is_keepable() && one.value().is_keepable());
            // Strings compare by content, words as kept words do.
            let texts = described(
                16,
                DESCRIBED,
                [capture(CAPTURE_STRING, 0), capture(CAPTURE_WORD, 8)],
            );
            let (x, y) = (SharedString::new("ab"), SharedString::new("ab"));
            let left = FrameClosure::new(texts, (x.reference(), 0u64));
            let right = FrameClosure::new(texts, (y.reference(), 0u64));
            assert!(left.value().equals(&right.value()));
            let text = SharedString::from_owned(prism_rt_closure_text(left.value().reference));
            assert_eq!(text.view().to_text(), "() -> Unit");
        }
        assert_eq!(crate::finish(), 0);
    }

    unsafe extern "C" fn collect(context: *mut u8, reference: *mut u8) {
        (*context.cast::<Vec<usize>>()).push(reference as usize)
    }

    #[test]
    fn promotion_copies_the_captures_and_shares_what_they_count() {
        let _lock = crate::test_lock();
        crate::output::start(Vec::new(), true);
        let holder = described(
            24,
            DESCRIBED,
            [
                capture(CAPTURE_STRING, 0),
                capture(CAPTURE_BITS_32, 8),
                capture(CAPTURE_WORD, 16),
            ],
        );
        let text = SharedString::new("held");
        let immediate = prism_object::word::narrow(prism_object::word::INT, 7);
        unsafe {
            let frame = FrameClosure::new(holder, (text.reference(), 41u64, immediate));
            let kept = frame.value().share();
            assert_ne!(kept.reference, frame.value().reference);
            assert!(!kept.is_in_frame());
            assert!(
                kept.equals(&frame.value()),
                "the same closure with equal captures"
            );
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(text.reference())).count),
                2,
                "the promoted object shares the string"
            );
            let mut seen: Vec<usize> = Vec::new();
            prism_rt_closure_trace(
                kept.reference,
                collect,
                (&mut seen as *mut Vec<usize>).cast(),
            );
            assert_eq!(
                seen,
                vec![text.reference() as usize],
                "an immediate is no object"
            );
            let again = kept.share();
            assert_eq!(
                again.reference, kept.reference,
                "a heap object is only counted"
            );
            again.release();
            kept.release();
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(text.reference())).count),
                1,
                "destroying the object gave the string up"
            );
            // A candidate its holder gives up is moved, taking its counts with it, or
            // discarded, giving them up.
            let candidate = FrameClosure::new(
                holder,
                (SharedString::new("moved").into_owned(), 1u64, immediate),
            );
            let moved = candidate.value().keep();
            assert!(!moved.is_in_frame());
            let held = *moved.reference.cast::<*mut u8>();
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(held)).count),
                1,
                "a move counts nothing"
            );
            moved.release();
            let candidate = FrameClosure::new(
                holder,
                (SharedString::new("dropped").into_owned(), 1u64, immediate),
            );
            candidate.value().discard();
            // An address is copied and never counted.
            let borrowed = described(8, DESCRIBED, [capture(CAPTURE_ADDRESS, 0)]);
            let kept = FrameClosure::new(borrowed, 0x1000u64).value().share();
            kept.release();
        }
        drop(text);
        assert_eq!(crate::finish(), 0, "nothing is live");
    }

    #[test]
    fn distinct_equal_size_closures_do_not_match_as_words() {
        let _lock = crate::test_lock();
        crate::output::start(Vec::new(), true);
        let string_closure = described(8, DESCRIBED, [capture(CAPTURE_STRING, 0)]);
        let long_closure = described(8, DESCRIBED, [capture(CAPTURE_BITS_64, 0)]);
        let text = SharedString::new("hello");
        unsafe {
            let a = FunctionValue::allocate(string_closure, text.reference());
            // Share the string since `a` owns it when released.
            crate::object::prism_rt_object_retain(text.reference());
            // Use an invalid pointer value as the `Long` capture: if `TypeDescriptor::matches`
            // falsely matched `string_closure` and `long_closure`, `prism_rt_closure_equals`
            // would dereference `0xdead_beef` as a string reference.
            let b = FunctionValue::allocate(long_closure, 0xdead_beefu64);
            let same_shape_other = described(8, DESCRIBED, [capture(CAPTURE_BITS_64, 0)]);
            let c = FunctionValue::allocate(same_shape_other, 0xdead_beefu64);
            assert_eq!(
                crate::word::prism_rt_word_equals(a.reference as u64, b.reference as u64),
                0
            );
            assert_eq!(
                crate::word::prism_rt_word_equals(b.reference as u64, c.reference as u64),
                0
            );
            assert_eq!(
                crate::word::prism_rt_word_equals(b.reference as u64, b.reference as u64),
                1
            );
            a.release();
            b.release();
            c.release();
        }
        drop(text);
        assert_eq!(crate::finish(), 0, "nothing is live");
    }

    fn run_in_child(test_name: &str, variable: &str, child: fn() -> !) -> std::process::Output {
        if std::env::var_os(variable).is_some() {
            child();
        }
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test_name, "--nocapture", "--test-threads=1"])
            .env(variable, "1")
            .output()
            .unwrap()
    }

    #[test]
    fn retaining_a_frame_closure_directly_fails_the_allocation_check() {
        let output = run_in_child(
            "function_value::tests::retaining_a_frame_closure_directly_fails_the_allocation_check",
            "PRISM_RUNTIME_FRAME_RETAIN_CHILD",
            || {
                crate::output::start(Vec::new(), true);
                let descriptor = described(8, DESCRIBED, [capture(CAPTURE_BITS_64, 0)]);
                let frame = FrameClosure::new(descriptor, 7u64);
                unsafe { crate::object::prism_rt_object_retain(frame.value().reference) };
                unreachable!()
            },
        );
        assert_eq!(
            output.status.code(),
            Some(crate::ALLOCATION_CHECK_EXIT_STATUS)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(crate::FRAME_CLOSURE_RETAINED_MESSAGE),
            "expected frame-closure retain message, got: {stderr}"
        );
    }

    #[test]
    fn retaining_a_frame_closure_as_a_word_fails_the_allocation_check() {
        let output = run_in_child(
            "function_value::tests::retaining_a_frame_closure_as_a_word_fails_the_allocation_check",
            "PRISM_RUNTIME_FRAME_WORD_RETAIN_CHILD",
            || {
                crate::output::start(Vec::new(), true);
                let descriptor = described(8, DESCRIBED, [capture(CAPTURE_BITS_64, 0)]);
                let frame = FrameClosure::new(descriptor, 7u64);
                unsafe { crate::word::prism_rt_word_retain(frame.value().reference as u64) };
                unreachable!()
            },
        );
        assert_eq!(
            output.status.code(),
            Some(crate::ALLOCATION_CHECK_EXIT_STATUS)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(crate::FRAME_CLOSURE_RETAINED_MESSAGE),
            "expected frame-closure retain message, got: {stderr}"
        );
    }

    #[test]
    fn promoting_a_borrowing_closure_fails_fatally() {
        let output = run_in_child(
            "function_value::tests::promoting_a_borrowing_closure_fails_fatally",
            "PRISM_RUNTIME_PROMOTE_BORROWING_CHILD",
            || {
                crate::output::start(Vec::new(), true);
                let descriptor = described(
                    8,
                    DESCRIBED | closure::BORROWING,
                    [capture(CAPTURE_ADDRESS, 0)],
                );
                let frame = FrameClosure::new(descriptor, 0x1000u64);
                unsafe {
                    let _ = frame.value().share();
                }
                unreachable!()
            },
        );
        assert_eq!(output.status.code(), Some(crate::PANIC_EXIT_STATUS));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("borrows its frame"),
            "expected borrowing-closure promotion error, got: {stderr}"
        );
    }

    #[test]
    fn share_for_keeper_promotes_described_retains_heap_and_keeps_borrowing() {
        let _lock = crate::test_lock();
        crate::start(Vec::new(), true);
        let described_desc = described(8, DESCRIBED, [capture(CAPTURE_BITS_64, 0)]);
        let borrowing_desc = described(
            8,
            DESCRIBED | closure::BORROWING,
            [capture(CAPTURE_ADDRESS, 0)],
        );

        // 1. Described non-borrowing frame closure -> promoted onto the heap.
        let frame_described = FrameClosure::new(described_desc, 42u64);
        let promoted =
            unsafe { FunctionValue::share_for_keeper(frame_described.value().reference) };
        assert!(unsafe { !promoted.is_in_frame() });
        assert_eq!(unsafe { *(promoted.reference as *const u64) }, 42);
        // 2. Heap closure -> retained, and both shares release cleanly.
        let retained = unsafe { FunctionValue::share_for_keeper(promoted.reference) };
        assert_eq!(retained.reference, promoted.reference);
        unsafe {
            retained.release();
            promoted.release();
        }

        // 3. Borrowing frame closure -> stays in frame without aborting; release is a no-op.
        let frame_borrowing = FrameClosure::new(borrowing_desc, 0x1000u64);
        let kept_borrowing =
            unsafe { FunctionValue::share_for_keeper(frame_borrowing.value().reference) };
        assert_eq!(kept_borrowing.reference, frame_borrowing.value().reference);
        assert!(unsafe { kept_borrowing.is_in_frame() });
        unsafe { kept_borrowing.release() };

        assert_eq!(crate::finish(), 0, "nothing is live");
    }

    #[test]
    fn part_closure_lifecycle_and_cycle_reporting() {
        let _lock = crate::test_lock();
        crate::start(Vec::new(), true);

        // An owner class holding two function-typed properties and an `Any?` word property.
        #[repr(C)]
        struct Owner {
            p1: *mut u8,
            p2: *mut u8,
            any: u64,
        }
        unsafe extern "C" fn drop_owner(owner: *mut u8) {
            let fields = owner.cast::<Owner>();
            prism_rt_part_closure_release_from_owner((*fields).p1, owner);
            prism_rt_part_closure_release_from_owner((*fields).p2, owner);
            crate::word::prism_rt_word_release((*fields).any);
        }
        unsafe extern "C" fn trace_owner(owner: *const u8, visit: VisitFunction, context: *mut u8) {
            let fields = owner.cast::<Owner>();
            if !(*fields).p1.is_null() {
                visit(context, (*fields).p1);
            }
            if !(*fields).p2.is_null() {
                visit(context, (*fields).p2);
            }
            crate::word::prism_rt_word_trace((*fields).any, visit, context);
        }
        static OWNER_DESC: TypeDescriptor = TypeDescriptor {
            drop: Some(drop_owner),
            trace: Some(trace_owner),
            ..TypeDescriptor::new("Owner", std::mem::size_of::<Owner>(), 8, [9; 32])
        };

        let part_desc = described(
            16,
            DESCRIBED | closure::PART,
            [
                capture(closure::CAPTURE_PART_OWNER, 0),
                capture(CAPTURE_STRING, 8),
            ],
        );

        unsafe {
            // 1. Freed together: owner + part closure + extra captured string.
            let owner =
                crate::object::prism_rt_object_allocate_zeroed(&OWNER_DESC, std::ptr::null());
            let extra = SharedString::new("tag").into_owned();
            // Building the part closure shares `owner` first (matches MIR capture 0).
            crate::object::prism_rt_object_retain(owner);
            let part = prism_rt_closure_allocate_part(&part_desc.descriptor);
            part.cast::<(*mut u8, *mut u8)>().write((owner, extra));
            (*owner.cast::<Owner>()).p1 = part;
            prism_rt_part_closure_store_to_owner(part, owner);
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(owner)).count),
                1
            );
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(part)).count),
                1
            );

            // 2. Copy into second property p2 + self-assign p1 = p1.
            let shared = prism_rt_closure_share(part);
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(owner)).count),
                2
            );
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(part)).count),
                2
            );
            (*owner.cast::<Owner>()).p2 = shared;
            prism_rt_part_closure_store_to_owner(shared, owner);
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(owner)).count),
                1
            );
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(part)).count),
                2
            );

            // 3. Held from outside: outside share outlives first reference to owner.
            let outside = prism_rt_closure_share(part);
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(owner)).count),
                2
            );
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(part)).count),
                3
            );
            crate::object::prism_rt_object_release(owner);
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(owner)).count),
                1
            );
            // Releasing `outside` drops `owner` to 0, which destroys `owner`, `p1`, `p2`, `part`, `extra`.
            crate::object::prism_rt_object_release(outside);

            // 4. Unwinding before store: part closure released before being stored into owner.
            let owner2 =
                crate::object::prism_rt_object_allocate_zeroed(&OWNER_DESC, std::ptr::null());
            let extra2 = SharedString::new("unwind").into_owned();
            crate::object::prism_rt_object_retain(owner2);
            let unstored = prism_rt_closure_allocate_part(&part_desc.descriptor);
            unstored
                .cast::<(*mut u8, *mut u8)>()
                .write((owner2, extra2));
            crate::object::prism_rt_object_release(unstored);
            assert_eq!(
                prism_object::reference_count((*ObjectHeader::of(owner2)).count),
                1
            );
            crate::object::prism_rt_object_release(owner2);

            // 5. Cycle reporting: storing part in `owner.any` (`Any?`) creates a real self-cycle.
            let owner3 =
                crate::object::prism_rt_object_allocate_zeroed(&OWNER_DESC, std::ptr::null());
            let extra3 = SharedString::new("cycle").into_owned();
            crate::object::prism_rt_object_retain(owner3);
            let part3 = prism_rt_closure_allocate_part(&part_desc.descriptor);
            part3.cast::<(*mut u8, *mut u8)>().write((owner3, extra3));
            (*owner3.cast::<Owner>()).p1 = part3;
            prism_rt_part_closure_store_to_owner(part3, owner3);
            // Before putting into `any`, if `owner3` were leaked externally, NO cycle is reported.
            let report_no_cycle = crate::object::object_report().unwrap();
            assert!(
                !report_no_cycle.contains("reference cycles"),
                "direct part closure must not report a false cycle: {report_no_cycle}"
            );
            // Storing into `any` takes an outside share (self-cycle!).
            (*owner3.cast::<Owner>()).any = prism_rt_closure_share(part3) as u64;
            let report_cycle = crate::object::object_report().unwrap();
            assert!(
                report_cycle.contains("reference cycles: 1"),
                "storing part closure in Any? must report a cycle: {report_cycle}"
            );
            // Break the cycle and release cleanly.
            let old_any = std::mem::replace(&mut (*owner3.cast::<Owner>()).any, 0);
            crate::word::prism_rt_word_release(old_any);
            crate::object::prism_rt_object_release(owner3);
        }

        assert_eq!(crate::finish(), 0, "nothing is live");
    }
}
