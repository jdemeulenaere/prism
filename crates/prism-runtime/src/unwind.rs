//! Unwinding over shadow frames (D2, D7, D8, D11 and D12 of `error-unwinding`).
//!
//! Calls of generated code carry no error. A body that holds a value needing a drop across a
//! point that can raise keeps a *shadow frame* in its stack frame ([`ShadowFrame`]): a link to
//! the previous one, the address of a static table of the body ([`ShadowTable`]), and one word
//! per record, which holds the value's address (an *address* record), the value itself (an
//! *inline* record: a share, a box or a word kept in a register), or the address of an access
//! record of the field guard (an *access* record), and zero while the frame does not hold it.
//! The head of the list is [`prism_rt_shadow_head`], which generated code imports by
//! [`SHADOW_HEAD_SYMBOL`].
//!
//! The runtimes call generated code that can raise only through the *protected call*, an
//! assembly trampoline that saves the registers the platform's calling convention preserves
//! in a [`ProtectedRecord`] on its own frame, with the shadow head at the call
//! ([`protected_call`], [`protected_call1`], [`protected_call2`]). A raise
//! ([`prism_rt_unwind`]) walks the shadow frames from the head down to the head the innermost
//! protected record saved, releasing each set record in its table's order, newest frame first,
//! ends the field accesses those frames began, and returns from that protected call with the
//! error. Nothing is registered per module, and nothing reads a return address except the frame
//! check of checked runs ([`arm_checks`]).
//!
//! A runtime entry that fails returns through its own frames and raises as its last action
//! ([`raise_on_error`]), so that a raise never leaves a frame of the runtime that holds
//! anything.
//!
//! One thread at a time runs generated code: the thread that holds the *program role*
//! ([`take_role`], D23). A run's thread holds it for the whole run; any other thread that calls
//! generated code through the runtime takes it around its outermost protected call, and waits
//! while another thread holds it. The heads are process statics, as the stack limit is, and a
//! raise checks that the protected record and the frames it walks are its own thread's, so that
//! two threads in generated code at once end the program instead of walking each other's
//! frames.
//!
//! The trampoline is written for aarch64 with Mach-O objects (macOS, iOS) and with ELF objects
//! (Linux, Android); every other target fails to build (D15).

use crate::errors::ErrorWord;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

#[cfg(not(all(
    target_arch = "aarch64",
    any(target_vendor = "apple", target_os = "linux", target_os = "android")
)))]
compile_error!(
    "the protected-call trampoline of prism-runtime (src/unwind.rs) is not written for this \
     target; see ROADMAP.md, error-unwinding-targets"
);

/// A shadow frame, in the stack frame of the generated function that owns it; `count` record
/// words, the table's count, follow it.
#[repr(C)]
pub struct ShadowFrame {
    pub previous: *mut ShadowFrame,
    pub table: *const ShadowTable,
}

/// The static table of a body's shadow frame: the number of records, then for each the drop
/// glue of its value's type (null for an access record) and its kind ([`ADDRESS_RECORD`],
/// [`INLINE_RECORD`], [`ACCESS_RECORD`]), in the order the walk releases them (D5).
#[repr(C)]
pub struct ShadowTable {
    pub count: usize,
}

/// The record holds the address of a value in memory; it is released by `glue(record)`.
pub const ADDRESS_RECORD: usize = 0;
/// The record holds the value itself, a share, a box or a word; it is released by
/// `glue(&record)`.
pub const INLINE_RECORD: usize = 1;
/// The record holds the address of an access record of the field guard, whose position the
/// walk reads: the access stack is truncated to the lowest one the frames left hold.
pub const ACCESS_RECORD: usize = 2;

/// The symbol under which generated code imports the shadow head.
pub const SHADOW_HEAD_SYMBOL: &str = "prism_rt_shadow_head";

/// The head of the shadow frames of the program thread.
#[no_mangle]
pub static mut prism_rt_shadow_head: *mut ShadowFrame = std::ptr::null_mut();

/// A protected call's record, at the bottom of the trampoline's frame: the frame record, the
/// registers the calling convention preserves (x19 to x28, d8 to d15), the previous record, the
/// shadow head at the call, the arguments' array of the array form (null for the register
/// forms) and the thread register of the thread that made the call ([`thread_register`]),
/// which a raise compares with its own (D23). The trampoline's assembly addresses its fields by
/// these offsets.
#[repr(C)]
pub struct ProtectedRecord {
    frame: [u64; 2],
    general: [u64; 10],
    floating: [u64; 8],
    previous: *mut ProtectedRecord,
    shadow_head: *mut ShadowFrame,
    arguments: *mut u64,
    thread: u64,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<ProtectedRecord>() == 192);

/// The innermost protected call's record.
#[no_mangle]
pub static mut prism_rt_protected_head: *mut ProtectedRecord = std::ptr::null_mut();

/// Whether a walk runs: a raise from cleanup is fatal (D8).
static WALKING: AtomicBool = AtomicBool::new(false);

/// Whether the runtime is currently unwinding shadow frames on the program thread.
pub(crate) fn is_walking() -> bool {
    WALKING.load(Ordering::Relaxed)
}

/// Whether checked runs' check of the frames a raise leaves is armed (D11).
static CHECKS: AtomicBool = AtomicBool::new(false);

/// The thread register ([`thread_register`]) of the thread that holds the program role, or 0
/// when none does (D23).
static ROLE: AtomicUsize = AtomicUsize::new(0);

/// Held while the role changes hands; [`ROLE_FREED`] wakes the threads waiting for it.
static ROLE_LOCK: Mutex<()> = Mutex::new(());
static ROLE_FREED: Condvar = Condvar::new();

/// The two words the register forms of the protected call return: the error, or zero, and
/// the callee's integer result after a normal return.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtectedResult {
    pub error: u64,
    pub result: u64,
}

/// The entries of the protected call that return two words: the error and the result.
pub const PAIR_RESULT_ENTRIES: [&str; 2] = ["prism_rt_protected_call1", "prism_rt_protected_call2"];

/// Writes the trampoline: the three entries of the protected call and the resume, for one
/// object format. `$elf` is `""` on ELF and `"//"` (a comment) on Mach-O, which has no `.type`,
/// `.size` or landing pad; `$page`, `$low` and `$offset` spell the relocations of an address;
/// `$thread` names the thread register ([`thread_register`]), which the record keeps.
#[allow(unused_macros)]
macro_rules! trampoline {
    ($elf:literal, $page:literal, $low:literal, $offset:literal, $thread:literal) => {
        std::arch::global_asm!(
            // prism_rt_protected_call(code, arguments) -> error
            ".p2align 2",
            ".globl {call}",
            concat!($elf, ".type {call}, %function"),
            "{call}:",
            concat!($elf, "hint #34"),
            "sub sp, sp, #192",
            "stp x29, x30, [sp, #0]",
            "mov x29, sp",
            "stp x19, x20, [sp, #16]",
            "stp x21, x22, [sp, #32]",
            "stp x23, x24, [sp, #48]",
            "stp x25, x26, [sp, #64]",
            "stp x27, x28, [sp, #80]",
            "stp d8, d9, [sp, #96]",
            "stp d10, d11, [sp, #112]",
            "stp d12, d13, [sp, #128]",
            "stp d14, d15, [sp, #144]",
            concat!("adrp x9, {protected}", $page),
            concat!("add x9, x9, ", $low, "{protected}", $offset),
            "ldr x10, [x9]",
            "str x10, [sp, #160]",
            concat!("adrp x11, {shadow}", $page),
            concat!("add x11, x11, ", $low, "{shadow}", $offset),
            "ldr x12, [x11]",
            "str x12, [sp, #168]",
            "str x1, [sp, #176]",
            concat!("mrs x10, ", $thread),
            "str x10, [sp, #184]",
            "mov x10, sp",
            "str x10, [x9]",
            "mov x16, x0",
            "mov x17, x1",
            "ldp x0, x1, [x17, #0]",
            "ldp x2, x3, [x17, #16]",
            "ldp x4, x5, [x17, #32]",
            "ldp x6, x7, [x17, #48]",
            "blr x16",
            // A normal return: the results over the arguments, the record unlinked.
            "ldr x9, [sp, #176]",
            "stp x0, x1, [x9, #0]",
            "str d0, [x9, #16]",
            "ldr x10, [sp, #160]",
            concat!("adrp x9, {protected}", $page),
            concat!("add x9, x9, ", $low, "{protected}", $offset),
            "str x10, [x9]",
            "mov x0, #0",
            "ldp x29, x30, [sp, #0]",
            "add sp, sp, #192",
            "ret",
            concat!($elf, ".size {call}, . - {call}"),
            "",
            // prism_rt_protected_call1(code, a) -> (error, result)
            ".p2align 2",
            ".globl {call1}",
            concat!($elf, ".type {call1}, %function"),
            "{call1}:",
            concat!($elf, "hint #34"),
            "sub sp, sp, #192",
            "stp x29, x30, [sp, #0]",
            "mov x29, sp",
            "stp x19, x20, [sp, #16]",
            "stp x21, x22, [sp, #32]",
            "stp x23, x24, [sp, #48]",
            "stp x25, x26, [sp, #64]",
            "stp x27, x28, [sp, #80]",
            "stp d8, d9, [sp, #96]",
            "stp d10, d11, [sp, #112]",
            "stp d12, d13, [sp, #128]",
            "stp d14, d15, [sp, #144]",
            concat!("adrp x9, {protected}", $page),
            concat!("add x9, x9, ", $low, "{protected}", $offset),
            "ldr x10, [x9]",
            "str x10, [sp, #160]",
            concat!("adrp x11, {shadow}", $page),
            concat!("add x11, x11, ", $low, "{shadow}", $offset),
            "ldr x12, [x11]",
            "str x12, [sp, #168]",
            "str xzr, [sp, #176]",
            concat!("mrs x10, ", $thread),
            "str x10, [sp, #184]",
            "mov x10, sp",
            "str x10, [x9]",
            "mov x16, x0",
            "mov x0, x1",
            "blr x16",
            "mov x1, x0",
            "ldr x10, [sp, #160]",
            concat!("adrp x9, {protected}", $page),
            concat!("add x9, x9, ", $low, "{protected}", $offset),
            "str x10, [x9]",
            "mov x0, #0",
            "ldp x29, x30, [sp, #0]",
            "add sp, sp, #192",
            "ret",
            concat!($elf, ".size {call1}, . - {call1}"),
            "",
            // prism_rt_protected_call2(code, a, b) -> (error, result)
            ".p2align 2",
            ".globl {call2}",
            concat!($elf, ".type {call2}, %function"),
            "{call2}:",
            concat!($elf, "hint #34"),
            "sub sp, sp, #192",
            "stp x29, x30, [sp, #0]",
            "mov x29, sp",
            "stp x19, x20, [sp, #16]",
            "stp x21, x22, [sp, #32]",
            "stp x23, x24, [sp, #48]",
            "stp x25, x26, [sp, #64]",
            "stp x27, x28, [sp, #80]",
            "stp d8, d9, [sp, #96]",
            "stp d10, d11, [sp, #112]",
            "stp d12, d13, [sp, #128]",
            "stp d14, d15, [sp, #144]",
            concat!("adrp x9, {protected}", $page),
            concat!("add x9, x9, ", $low, "{protected}", $offset),
            "ldr x10, [x9]",
            "str x10, [sp, #160]",
            concat!("adrp x11, {shadow}", $page),
            concat!("add x11, x11, ", $low, "{shadow}", $offset),
            "ldr x12, [x11]",
            "str x12, [sp, #168]",
            "str xzr, [sp, #176]",
            concat!("mrs x10, ", $thread),
            "str x10, [sp, #184]",
            "mov x10, sp",
            "str x10, [x9]",
            "mov x16, x0",
            "mov x0, x1",
            "mov x1, x2",
            "blr x16",
            "mov x1, x0",
            "ldr x10, [sp, #160]",
            concat!("adrp x9, {protected}", $page),
            concat!("add x9, x9, ", $low, "{protected}", $offset),
            "str x10, [x9]",
            "mov x0, #0",
            "ldp x29, x30, [sp, #0]",
            "add sp, sp, #192",
            "ret",
            concat!($elf, ".size {call2}, . - {call2}"),
            "",
            // prism_rt_resume(record, error) -> !: returns from the record's protected call
            // with the error, its registers, its stack pointer and the heads it saved restored.
            ".p2align 2",
            ".globl {resume}",
            concat!($elf, ".type {resume}, %function"),
            "{resume}:",
            concat!($elf, "hint #34"),
            "mov sp, x0",
            "ldp x19, x20, [sp, #16]",
            "ldp x21, x22, [sp, #32]",
            "ldp x23, x24, [sp, #48]",
            "ldp x25, x26, [sp, #64]",
            "ldp x27, x28, [sp, #80]",
            "ldp d8, d9, [sp, #96]",
            "ldp d10, d11, [sp, #112]",
            "ldp d12, d13, [sp, #128]",
            "ldp d14, d15, [sp, #144]",
            "ldr x10, [sp, #160]",
            concat!("adrp x9, {protected}", $page),
            concat!("add x9, x9, ", $low, "{protected}", $offset),
            "str x10, [x9]",
            "ldr x12, [sp, #168]",
            concat!("adrp x11, {shadow}", $page),
            concat!("add x11, x11, ", $low, "{shadow}", $offset),
            "str x12, [x11]",
            "mov x0, x1",
            "mov x1, #0",
            "ldp x29, x30, [sp, #0]",
            "add sp, sp, #192",
            "ret",
            concat!($elf, ".size {resume}, . - {resume}"),
            call = sym prism_rt_protected_call,
            call1 = sym prism_rt_protected_call1,
            call2 = sym prism_rt_protected_call2,
            resume = sym prism_rt_resume,
            protected = sym prism_rt_protected_head,
            shadow = sym prism_rt_shadow_head,
        );
    };
}

#[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
trampoline!("//", "@PAGE", "", "@PAGEOFF", "tpidrro_el0");

#[cfg(all(
    target_arch = "aarch64",
    any(target_os = "linux", target_os = "android")
))]
trampoline!("", "", ":lo12:", "", "tpidr_el0");

extern "C" {
    /// Calls `code` with the eight words at `arguments` in the eight integer argument
    /// registers. Returns 0 after a normal return, with the callee's two integer results and
    /// its first floating result written over the first three words of `arguments`, or the
    /// error a raise inside it unwound to here.
    pub fn prism_rt_protected_call(code: usize, arguments: *mut u64) -> u64;
    /// Calls `code` with `a`: the error, or zero and the callee's result.
    pub fn prism_rt_protected_call1(code: usize, a: u64) -> ProtectedResult;
    /// Calls `code` with `a` and `b`: the error, or zero and the callee's result.
    pub fn prism_rt_protected_call2(code: usize, a: u64, b: u64) -> ProtectedResult;
    /// Restores the registers of `record` and returns from its protected call with `error`.
    fn prism_rt_resume(record: *mut ProtectedRecord, error: u64) -> !;
}

/// Calls the generated code at `code` with `arguments` through the trampoline
/// ([`prism_rt_protected_call`]): the error a raise inside it unwound to, or none, the results
/// written over `arguments` after a normal return. The calling thread holds the program role
/// for the call, waiting for it while another thread holds it (D23).
///
/// # Safety
///
/// `code` must be the address of code taking at most eight integer words, which raises only
/// by [`prism_rt_unwind`].
#[inline]
pub unsafe fn protected_call(code: usize, arguments: &mut [u64; 8]) -> ErrorWord {
    let _role = take_role();
    ErrorWord(prism_rt_protected_call(code, arguments.as_mut_ptr()))
}

/// [`protected_call`] of code taking one word, through the register form: the error, or none
/// and the callee's integer result.
///
/// # Safety
///
/// As for [`protected_call`].
#[inline]
pub unsafe fn protected_call1(code: usize, a: u64) -> (ErrorWord, u64) {
    let _role = take_role();
    let result = prism_rt_protected_call1(code, a);
    (ErrorWord(result.error), result.result)
}

/// [`protected_call`] of code taking two words, through the register form.
///
/// # Safety
///
/// As for [`protected_call`].
#[inline]
pub unsafe fn protected_call2(code: usize, a: u64, b: u64) -> (ErrorWord, u64) {
    let _role = take_role();
    let result = prism_rt_protected_call2(code, a, b);
    (ErrorWord(result.error), result.result)
}

/// The report of a raise that finds a protected record or a shadow frame of another thread
/// than its own: two threads ran generated code at once, one of them without the program role
/// (D12, D23).
pub const THREAD_MESSAGE: &str =
    "panic: internal error: generated code called from a thread that is not the program's\n";

/// The first line of the report of a raise that would leave a frame of the runtime (D11).
pub const FRAME_MESSAGE: &str = "panic: internal error: a raise would leave a frame of the runtime";

/// A word that tells the calling thread from every other live thread, never 0, and that the
/// trampoline reads the same way: the thread register (`TPIDRRO_EL0` on Apple's systems, whose
/// three low bits hold the processor number and are masked, `TPIDR_EL0` on Linux and
/// Android).
#[inline(always)]
pub fn thread_register() -> usize {
    let register: usize;
    // SAFETY: reading the thread register has no effect.
    #[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
    unsafe {
        std::arch::asm!(
            "mrs {register}, tpidrro_el0",
            register = out(reg) register,
            options(nomem, nostack, preserves_flags, pure)
        )
    };
    // SAFETY: as above.
    #[cfg(all(
        target_arch = "aarch64",
        any(target_os = "linux", target_os = "android")
    ))]
    unsafe {
        std::arch::asm!(
            "mrs {register}, tpidr_el0",
            register = out(reg) register,
            options(nomem, nostack, preserves_flags, pure)
        )
    };
    register & !7
}

/// The program role, held by the thread that runs generated code (D23): [`take_role`] gives
/// it, and dropping what it gave releases it if that call took it. A thread that already holds
/// the role gets a guard that releases nothing, so the role is taken once, around the
/// outermost protected call of a thread that is not a run's, or for a whole run.
#[must_use]
pub struct ProgramRole {
    taken: bool,
}

/// Takes the program role for the calling thread, waiting while another thread holds it
/// (D23). A thread that holds it already pays one comparison of its thread register.
#[inline]
pub fn take_role() -> ProgramRole {
    let thread = thread_register();
    if ROLE.load(Ordering::Relaxed) == thread {
        return ProgramRole { taken: false };
    }
    take_role_slowly(thread)
}

#[cold]
#[inline(never)]
fn take_role_slowly(thread: usize) -> ProgramRole {
    let mut lock = ROLE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    while ROLE.load(Ordering::Acquire) != 0 {
        lock = ROLE_FREED
            .wait(lock)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
    }
    ROLE.store(thread, Ordering::Release);
    drop(lock);
    // A role released or abandoned leaves no frame and no protected call linked.
    if !heads_are_clear() {
        crate::panic::report_fatal(
            "panic: internal error: the program role was taken with frames still linked\n",
        )
    }
    ProgramRole { taken: true }
}

impl Drop for ProgramRole {
    #[inline]
    fn drop(&mut self) {
        if self.taken {
            release_role();
        }
    }
}

#[cold]
#[inline(never)]
fn release_role() {
    // Every protected call of the thread returned and every frame it linked is unlinked.
    if !heads_are_clear() {
        crate::panic::report_fatal(
            "panic: internal error: the program role was released with frames still linked\n",
        )
    }
    let lock = ROLE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    ROLE.store(0, Ordering::Release);
    drop(lock);
    ROLE_FREED.notify_all();
}

/// Makes the calling thread hold the program role until it ends, taking it as [`take_role`]
/// does: for Rust tests that call generated code directly, without a protected call, on a
/// thread of the test harness that ends with the test. A run must not start on such a thread,
/// whose role its own thread would wait for.
pub fn hold_role_on_this_thread() {
    thread_local! {
        static HELD: std::cell::RefCell<Option<ProgramRole>> =
            const { std::cell::RefCell::new(None) };
    }
    if holds_role() {
        return;
    }
    let role = take_role();
    HELD.with(|held| *held.borrow_mut() = Some(role));
}

/// Whether the calling thread holds the program role.
pub fn holds_role() -> bool {
    ROLE.load(Ordering::Relaxed) == thread_register()
}

/// Gives up the program role of a thread that never runs generated code again: one that a
/// fatal error parked under `--watch` (`panic::stop_program`). Its heads, stale, are cleared,
/// so that the next run's thread can take the role. Does nothing on a thread without it.
pub fn abandon_role() {
    if !holds_role() {
        return;
    }
    // SAFETY: the calling thread holds the role, and never runs generated code again.
    unsafe {
        *std::ptr::addr_of_mut!(prism_rt_shadow_head) = std::ptr::null_mut();
        *std::ptr::addr_of_mut!(prism_rt_protected_head) = std::ptr::null_mut();
    }
    WALKING.store(false, Ordering::Relaxed);
    crate::errors::reset_reports();
    let lock = ROLE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    ROLE.store(0, Ordering::Release);
    drop(lock);
    ROLE_FREED.notify_all();
}

/// Whether no shadow frame and no protected call is linked.
fn heads_are_clear() -> bool {
    // SAFETY: the calling thread holds the role, or takes it under the lock its last holder
    // released it with: no other thread writes the heads.
    unsafe {
        (*std::ptr::addr_of!(prism_rt_shadow_head)).is_null()
            && (*std::ptr::addr_of!(prism_rt_protected_head)).is_null()
    }
}

/// The stack pointer of the caller.
#[inline(always)]
fn stack_pointer() -> usize {
    let sp: usize;
    // SAFETY: reads a register.
    unsafe { std::arch::asm!("mov {}, sp", out(reg) sp, options(nomem, nostack, preserves_flags)) };
    sp
}

/// Raises the error `word`: releases what the shadow frames above the innermost protected
/// call hold, ends the field accesses they began, and returns from that call with the error
/// (D8). A raise while a walk runs, or with no protected call, is fatal: the error is reported
/// and the program ends. In checked runs, the frames the raise would leave are verified first
/// (D11).
///
/// # Safety
///
/// `word` must refer to a live error object, which the protected call's caller takes over.
/// Every frame between here and the protected call must be generated code, or a frame of the
/// runtime entry that raises, holding nothing.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_unwind(word: u64) -> ! {
    let record = *std::ptr::addr_of!(prism_rt_protected_head);
    // The frames of this raise lie between its stack pointer and the protected record, on this
    // thread's stack; a record or a frame elsewhere is another thread's, which ran generated
    // code at the same time as this one (D23).
    let floor = stack_pointer();
    if !record.is_null()
        && (((*record).thread as usize & !7) != thread_register() || (record as usize) <= floor)
    {
        crate::panic::report_fatal(THREAD_MESSAGE)
    }
    if record.is_null() || WALKING.load(Ordering::Relaxed) {
        crate::errors::fatal(ErrorWord(word))
    }
    if CHECKS.load(Ordering::Relaxed) {
        check_frames(record);
    }
    WALKING.store(true, Ordering::Relaxed);
    let stop = (*record).shadow_head;
    let head = std::ptr::addr_of_mut!(prism_rt_shadow_head);
    let mut frame = *head;
    // The lowest access position the frames left hold: every access above it is theirs (D8
    // of `error-returns`).
    let mut lowest = i64::MAX;
    while frame != stop {
        if frame.is_null() {
            crate::panic::report_fatal(
                "panic: internal error: the shadow frames do not reach the protected call\n",
            )
        }
        if (frame as usize) <= floor || (frame as usize) >= record as usize {
            crate::panic::report_fatal(THREAD_MESSAGE)
        }
        let table = (*frame).table;
        let count = (*table).count;
        let entries = table.cast::<usize>().add(1);
        let records = frame.cast::<usize>().add(2);
        for index in 0..count {
            let held = *records.add(index);
            if held == 0 {
                continue;
            }
            *records.add(index) = 0;
            let glue = *entries.add(2 * index);
            match *entries.add(2 * index + 1) {
                ACCESS_RECORD => {
                    let position = *(held as *const i64);
                    if position >= 0 && position < lowest {
                        lowest = position;
                    }
                }
                INLINE_RECORD => {
                    let glue: unsafe extern "C" fn(*mut u8) = std::mem::transmute(glue);
                    let mut value = held;
                    glue(std::ptr::addr_of_mut!(value).cast());
                }
                _ => {
                    let glue: unsafe extern "C" fn(*mut u8) = std::mem::transmute(glue);
                    glue(held as *mut u8);
                }
            }
        }
        frame = (*frame).previous;
        *head = frame;
    }
    if lowest != i64::MAX {
        crate::access::prism_rt_access_truncate(lowest);
    }
    WALKING.store(false, Ordering::Relaxed);
    prism_rt_resume(record, word)
}

/// [`prism_rt_unwind`] for the runtimes: the raise as the last action of an entry point.
///
/// # Safety
///
/// As for [`prism_rt_unwind`].
#[inline]
pub unsafe fn raise(word: ErrorWord) -> ! {
    prism_rt_unwind(word.0)
}

/// The value of `result`, or its error raised: what a runtime entry that fails does as its last
/// action, once the inner function that made the error has returned and freed what it held
/// (D9). The entry's own frame must hold nothing that needs a drop.
///
/// # Safety
///
/// As for [`prism_rt_unwind`].
#[inline(always)]
pub unsafe fn raise_on_error<T>(result: Result<T, ErrorWord>) -> T {
    match result {
        Ok(value) => value,
        Err(word) => raise(word),
    }
}

/// Clears the heads: called by a run's thread, which holds the program role ([`take_role`]),
/// before any generated code runs on it (D12, D23). A thread without the role is an internal
/// error.
pub fn reset() {
    if !holds_role() {
        crate::panic::report_fatal(
            "panic: internal error: a run started on a thread without the program role\n",
        )
    }
    // SAFETY: the calling thread holds the role: no other thread reads the heads.
    unsafe {
        *std::ptr::addr_of_mut!(prism_rt_shadow_head) = std::ptr::null_mut();
        *std::ptr::addr_of_mut!(prism_rt_protected_head) = std::ptr::null_mut();
    }
    WALKING.store(false, Ordering::Relaxed);
    crate::errors::reset_reports();
}

/// Arms the check of checked runs (`--check-allocations`): the frames a raise leaves (D11).
pub fn arm_checks() {
    CHECKS.store(true, Ordering::Relaxed);
}

/// Disarms the checks, for tests.
pub fn disarm_checks() {
    CHECKS.store(false, Ordering::Relaxed);
}

/// The shadow head, for tests that check it is restored.
pub fn shadow_head() -> *mut ShadowFrame {
    // SAFETY: a read on the program thread.
    unsafe { *std::ptr::addr_of!(prism_rt_shadow_head) }
}

/// What `dladdr` gives.
#[repr(C)]
struct ImageInfo {
    file: *const std::ffi::c_char,
    base: *mut std::ffi::c_void,
    symbol: *const std::ffi::c_char,
    address: *mut std::ffi::c_void,
}

extern "C" {
    fn dladdr(address: *const std::ffi::c_void, info: *mut ImageInfo) -> std::ffi::c_int;
}

/// The function `dladdr` names for the code address `pc`, or `None` when `pc` is in no loaded
/// image: generated code, which the JIT maps outside images.
fn image_symbol(pc: usize) -> Option<String> {
    let mut info = ImageInfo {
        file: std::ptr::null(),
        base: std::ptr::null_mut(),
        symbol: std::ptr::null(),
        address: std::ptr::null_mut(),
    };
    // SAFETY: `dladdr` only reads the loader's tables.
    if unsafe { dladdr(pc as *const std::ffi::c_void, &mut info) } == 0 {
        return None;
    }
    let symbol = if info.symbol.is_null() {
        format!("{:#x}", pc)
    } else {
        // SAFETY: a symbol `dladdr` returns is a C string of the image.
        unsafe { std::ffi::CStr::from_ptr(info.symbol) }
            .to_string_lossy()
            .into_owned()
    };
    Some(symbol)
}

/// The frame pointer of the caller of this function.
#[inline(always)]
fn frame_pointer() -> usize {
    let fp: usize;
    // SAFETY: reads a register.
    #[cfg(target_arch = "aarch64")]
    unsafe {
        std::arch::asm!("mov {}, x29", out(reg) fp, options(nomem, nostack, preserves_flags))
    };
    #[cfg(not(target_arch = "aarch64"))]
    {
        fp = 0;
    }
    fp
}

/// Classifies the frames between the raise and the protected record `record` (D11): those of
/// the runtime entry that raises (code in a loaded image), then only generated code (in no
/// image), and never an image's frame again. A violation ends the program before anything is
/// released, naming the frame's function.
///
/// # Safety
///
/// Every frame between here and `record` must keep a frame record.
#[inline(never)]
unsafe fn check_frames(record: *mut ProtectedRecord) {
    if let Err(symbol) = classify_frames(frame_pointer(), stack_pointer(), record as usize) {
        crate::panic::report_fatal(&format!("{}\n  in {}\n", FRAME_MESSAGE, symbol))
    }
}

/// [`check_frames`] from the frame record at `fp`: `Err` with the symbol of the first image
/// frame below a frame of generated code. Only a record between `floor`, the stack pointer of
/// the raise, and the protected record is read, so that a frame pointer that is not one (Rust
/// code built without frame pointers, where `x29` may hold anything) ends the walk instead of
/// being read: the check then fails open, as it does where the chain does not reach the record
/// (review R2 of `error-unwinding`).
///
/// # Safety
///
/// As for [`check_frames`]; the memory between `floor` and `record` must be readable.
unsafe fn classify_frames(mut fp: usize, floor: usize, record: usize) -> Result<(), String> {
    let mut generated = false;
    loop {
        if fp < floor || fp >= record || !fp.is_multiple_of(8) {
            return Ok(());
        }
        let next = *(fp as *const usize);
        let pc = *((fp + 8) as *const usize);
        // The frame whose record is `next` runs the code `pc` returns to; the trampoline's is
        // the protected record itself.
        if next == record || next == 0 || next <= fp || next > record {
            return Ok(());
        }
        match image_symbol(pc) {
            None => generated = true,
            Some(symbol) if generated => return Err(symbol),
            Some(_) => {}
        }
        fp = next;
    }
}

#[cfg(test)]
mod tests;
