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
//! One thread runs generated code, the program thread of the current run ([`reset`]): the heads
//! are process statics, as the stack limit is.
//!
//! The trampoline is written for aarch64 with Mach-O objects (macOS, iOS) and with ELF objects
//! (Linux, Android); every other target fails to build (D15).

use crate::errors::ErrorWord;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
/// shadow head at the call and the arguments' array of the array form (null for the register
/// forms). The trampoline's assembly addresses its fields by these offsets.
#[repr(C)]
pub struct ProtectedRecord {
    frame: [u64; 2],
    general: [u64; 10],
    floating: [u64; 8],
    previous: *mut ProtectedRecord,
    shadow_head: *mut ShadowFrame,
    arguments: *mut u64,
    pad: u64,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<ProtectedRecord>() == 192);

/// The innermost protected call's record.
#[no_mangle]
pub static mut prism_rt_protected_head: *mut ProtectedRecord = std::ptr::null_mut();

/// Whether a walk runs: a raise from cleanup is fatal (D8).
static WALKING: AtomicBool = AtomicBool::new(false);

/// Whether checked runs' checks are armed (D11, D12).
static CHECKS: AtomicBool = AtomicBool::new(false);

/// The identity of the program thread, which [`reset`] records: the address of its
/// [`THREAD_MARK`].
static PROGRAM_THREAD: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// A byte whose address identifies the thread.
    static THREAD_MARK: u8 = const { 0 };
}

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
/// `.size` or landing pad; `$page`, `$low` and `$offset` spell the relocations of an address.
#[allow(unused_macros)]
macro_rules! trampoline {
    ($elf:literal, $page:literal, $low:literal, $offset:literal) => {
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
trampoline!("//", "@PAGE", "", "@PAGEOFF");

#[cfg(all(
    target_arch = "aarch64",
    any(target_os = "linux", target_os = "android")
))]
trampoline!("", "", ":lo12:", "");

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
/// written over `arguments` after a normal return. In checked runs, a call from another thread
/// than the program's is an internal error (D12).
///
/// # Safety
///
/// `code` must be the address of code taking at most eight integer words, which raises only
/// by [`prism_rt_unwind`].
#[inline]
pub unsafe fn protected_call(code: usize, arguments: &mut [u64; 8]) -> ErrorWord {
    check_thread();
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
    check_thread();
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
    check_thread();
    let result = prism_rt_protected_call2(code, a, b);
    (ErrorWord(result.error), result.result)
}

/// The report of a protected call on another thread than the program's (D12).
pub const THREAD_MESSAGE: &str =
    "panic: internal error: generated code called from a thread that is not the program's\n";

/// The first line of the report of a raise that would leave a frame of the runtime (D11).
pub const FRAME_MESSAGE: &str = "panic: internal error: a raise would leave a frame of the runtime";

/// With the checks armed, ends the program when the current thread is not the program's.
#[inline]
fn check_thread() {
    if CHECKS.load(Ordering::Relaxed) && !on_program_thread() {
        crate::panic::report_fatal(THREAD_MESSAGE)
    }
}

/// Whether the current thread is the one [`reset`] recorded.
fn on_program_thread() -> bool {
    THREAD_MARK.with(|mark| std::ptr::from_ref(mark) as usize)
        == PROGRAM_THREAD.load(Ordering::Relaxed)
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

/// Clears the heads and records the current thread as the program's: called when a run starts,
/// before any generated code runs on it (D12). A run that a fatal error ended under `--watch`
/// left its thread parked with stale heads, which this clears.
pub fn reset() {
    // SAFETY: called on the program thread before generated code runs; no other thread reads
    // the heads.
    unsafe {
        *std::ptr::addr_of_mut!(prism_rt_shadow_head) = std::ptr::null_mut();
        *std::ptr::addr_of_mut!(prism_rt_protected_head) = std::ptr::null_mut();
    }
    WALKING.store(false, Ordering::Relaxed);
    PROGRAM_THREAD.store(
        THREAD_MARK.with(|mark| std::ptr::from_ref(mark) as usize),
        Ordering::Relaxed,
    );
}

/// Arms the checks of checked runs (`--check-allocations`): the frames a raise leaves (D11) and
/// the thread of protected calls (D12).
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
    if let Err(symbol) = classify_frames(frame_pointer(), record as usize) {
        crate::panic::report_fatal(&format!("{}\n  in {}\n", FRAME_MESSAGE, symbol))
    }
}

/// [`check_frames`] from the frame record at `fp`: `Err` with the symbol of the first image
/// frame below a frame of generated code.
///
/// # Safety
///
/// As for [`check_frames`].
unsafe fn classify_frames(mut fp: usize, record: usize) -> Result<(), String> {
    let mut generated = false;
    loop {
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
