//! Tests of the trampoline and the walk, over Rust functions and hand-built shadow frames: the
//! scenarios of `code-generation`'s "A Raise Unwinds to the Nearest Protected Call" and "Runtime
//! Calls of Generated Code Are Protected" that need no generated code. Those that do are in
//! `prism-codegen`'s `unwind_tests.rs`.

use super::*;
use std::sync::Mutex;

/// An error word the walk never reads: these tests raise no error object.
const ERROR: ErrorWord = ErrorWord(0x5151);

extern "C" fn add_and_swap(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {
    a + b + c + d + e + f + g + h
}

#[test]
fn a_protected_call_that_returns_writes_its_results_back() {
    let _lock = crate::test_lock();
    let _role = take_role();
    reset();
    let mut arguments = [1, 2, 3, 4, 5, 6, 7, 8];
    // SAFETY: a Rust function of eight words.
    let error = unsafe { protected_call(add_and_swap as *const () as usize, &mut arguments) };
    assert!(error.is_none());
    assert_eq!(arguments[0], 36);
    // SAFETY: a read on this thread.
    assert!(unsafe { *std::ptr::addr_of!(prism_rt_protected_head) }.is_null());
}

extern "C" fn double(a: u64) -> u64 {
    2 * a
}

extern "C" fn subtract(a: u64, b: u64) -> u64 {
    a - b
}

#[test]
fn the_register_forms_give_the_result() {
    let _lock = crate::test_lock();
    let _role = take_role();
    reset();
    // SAFETY: Rust functions of one and two words.
    unsafe {
        assert_eq!(
            protected_call1(double as *const () as usize, 21),
            (ErrorWord::NONE, 42)
        );
        assert_eq!(
            protected_call2(subtract as *const () as usize, 50, 8),
            (ErrorWord::NONE, 42)
        );
    }
}

extern "C" fn raises_last(a: u64) -> u64 {
    let result: Result<u64, ErrorWord> = if a == 0 { Err(ERROR) } else { Ok(a) };
    // SAFETY: this frame holds nothing.
    unsafe { raise_on_error(result) }
}

#[test]
fn a_rust_function_that_raises_last_returns_its_error() {
    let _lock = crate::test_lock();
    let _role = take_role();
    reset();
    // SAFETY: a Rust function that holds nothing when it raises.
    unsafe {
        assert_eq!(
            protected_call1(raises_last as *const () as usize, 7),
            (ErrorWord::NONE, 7)
        );
        let (error, result) = protected_call1(raises_last as *const () as usize, 0);
        assert_eq!((error, result), (ERROR, 0));
        let mut arguments = [0; 8];
        assert_eq!(
            protected_call(raises_last as *const () as usize, &mut arguments),
            ERROR
        );
    }
    assert!(shadow_head().is_null());
}

static INNER_ERROR: Mutex<Option<ErrorWord>> = Mutex::new(None);

extern "C" fn calls_inner(a: u64) -> u64 {
    // SAFETY: the inner call raises; this frame goes on.
    let (error, _) = unsafe { protected_call1(raises_last as *const () as usize, 0) };
    *INNER_ERROR.lock().unwrap() = Some(error);
    a + 1
}

#[test]
fn nested_protected_calls_unwind_to_the_inner_one() {
    let _lock = crate::test_lock();
    let _role = take_role();
    reset();
    // SAFETY: Rust functions that hold nothing when they raise.
    let result = unsafe { protected_call1(calls_inner as *const () as usize, 1) };
    assert_eq!(result, (ErrorWord::NONE, 2));
    assert_eq!(*INNER_ERROR.lock().unwrap(), Some(ERROR));
    // SAFETY: a read on this thread.
    assert!(unsafe { *std::ptr::addr_of!(prism_rt_protected_head) }.is_null());
}

/// What the glue of the hand-built frames released, in order.
static RELEASED: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Glue taking the address of a value: logs the value, or 0 when a record of the hand-built
/// frames still held it while it ran (the walk clears a record before releasing it).
unsafe extern "C" fn log_at(address: *mut u8) {
    let value = *(address as *const u64);
    let mut still_set = false;
    if !FRAMES.is_null() {
        for frame in [(*FRAMES).older, (*FRAMES).newer] {
            if !frame.is_null() {
                let records = (*frame).records;
                still_set |= records[0] == address as usize || records[1] == value as usize;
            }
        }
    }
    RELEASED
        .lock()
        .unwrap()
        .push(if still_set { 0 } else { value });
}

/// A shadow table of three records, as generated code lays it out: an address record, an
/// inline record and an access record.
#[repr(C)]
struct Table3 {
    count: usize,
    entries: [usize; 6],
}

#[repr(C)]
struct Frame3 {
    previous: *mut ShadowFrame,
    table: *const ShadowTable,
    records: [usize; 3],
}

/// What [`links_frames_and_raises`] links: two frames of its own stack, each with a value in
/// memory, a value held inline and an access record.
struct Frames {
    table: Table3,
    older: *mut Frame3,
    newer: *mut Frame3,
    values: [u64; 2],
    positions: [i64; 2],
}

static mut FRAMES: *mut Frames = std::ptr::null_mut();

/// A frame of the raising function's own stack, as generated code keeps it: the walk releases
/// only frames between the raise and the protected record (D23).
fn blank_frame() -> Frame3 {
    Frame3 {
        previous: std::ptr::null_mut(),
        table: std::ptr::null(),
        records: [0; 3],
    }
}

extern "C" fn links_frames_and_raises(_: u64) -> u64 {
    let mut older = blank_frame();
    let mut newer = blank_frame();
    // SAFETY: the frames live in this function's frame, which the raise leaves; the head is
    // this thread's.
    unsafe {
        let frames = &mut *FRAMES;
        frames.older = std::ptr::addr_of_mut!(older);
        frames.newer = std::ptr::addr_of_mut!(newer);
        let older = &mut *frames.older;
        let newer = &mut *frames.newer;
        let head = std::ptr::addr_of_mut!(prism_rt_shadow_head);
        older.previous = *head;
        older.table = std::ptr::addr_of!(frames.table).cast();
        older.records = [
            std::ptr::addr_of_mut!(frames.values[0]) as usize,
            11,
            std::ptr::addr_of_mut!(frames.positions[0]) as usize,
        ];
        *head = std::ptr::addr_of_mut!(*older).cast();
        newer.previous = *head;
        newer.table = std::ptr::addr_of!(frames.table).cast();
        // The inline record is not set: the frame does not hold that value.
        newer.records = [
            std::ptr::addr_of_mut!(frames.values[1]) as usize,
            0,
            std::ptr::addr_of_mut!(frames.positions[1]) as usize,
        ];
        *head = std::ptr::addr_of_mut!(*newer).cast();
        raise(ERROR)
    }
}

#[test]
fn a_walk_releases_set_records_in_table_order_newest_frame_first() {
    let _lock = crate::test_lock();
    let _role = take_role();
    reset();
    RELEASED.lock().unwrap().clear();
    let table = Table3 {
        count: 3,
        entries: [
            log_at as *const () as usize,
            ADDRESS_RECORD,
            log_at as *const () as usize,
            INLINE_RECORD,
            0,
            ACCESS_RECORD,
        ],
    };
    let mut frames = Box::new(Frames {
        table,
        older: std::ptr::null_mut(),
        newer: std::ptr::null_mut(),
        values: [10, 20],
        positions: [-1, -1],
    });
    // A frame outside the protected call, which the walk leaves alone.
    let mut outer = Frame3 {
        previous: std::ptr::null_mut(),
        table: std::ptr::addr_of!(frames.table).cast(),
        records: [0; 3],
    };
    // SAFETY: the frames live until the end of the test; the head is this thread's.
    unsafe {
        FRAMES = &mut *frames;
        *std::ptr::addr_of_mut!(prism_rt_shadow_head) = std::ptr::addr_of_mut!(outer).cast();
        let (error, _) = protected_call1(links_frames_and_raises as *const () as usize, 0);
        assert_eq!(error, ERROR);
        assert_eq!(
            shadow_head(),
            std::ptr::addr_of_mut!(outer).cast::<ShadowFrame>()
        );
        *std::ptr::addr_of_mut!(prism_rt_shadow_head) = std::ptr::null_mut();
        FRAMES = std::ptr::null_mut();
    }
    // Each value logged rather than 0: its record was cleared before its glue ran.
    assert_eq!(*RELEASED.lock().unwrap(), vec![20, 10, 11]);
}

extern "C" fn begins_accesses_and_raises(_: u64) -> u64 {
    let mut newer = blank_frame();
    // SAFETY: the frame lives in this function's frame, which the raise leaves; the head is
    // this thread's.
    unsafe {
        let frames = &mut *FRAMES;
        let memory = [0u8; 4];
        // The frame holds two accesses, the second ended; the walk truncates at the first.
        let first = crate::access::prism_rt_access_begin(memory.as_ptr(), 1, 1, std::ptr::null());
        let second =
            crate::access::prism_rt_access_begin(memory.as_ptr().add(1), 1, 1, std::ptr::null());
        crate::access::prism_rt_access_end(second, second + 1);
        frames.positions = [first, -1];
        let head = std::ptr::addr_of_mut!(prism_rt_shadow_head);
        newer.previous = *head;
        newer.table = std::ptr::addr_of!(frames.table).cast();
        newer.records = [0, 0, std::ptr::addr_of_mut!(frames.positions[0]) as usize];
        *head = std::ptr::addr_of_mut!(newer).cast();
        raise(ERROR)
    }
}

#[test]
fn a_walk_ends_the_accesses_its_frames_began() {
    let _lock = crate::test_lock();
    let _role = take_role();
    reset();
    let mut frames = Box::new(Frames {
        table: Table3 {
            count: 3,
            entries: [
                log_at as *const () as usize,
                ADDRESS_RECORD,
                log_at as *const () as usize,
                INLINE_RECORD,
                0,
                ACCESS_RECORD,
            ],
        },
        older: std::ptr::null_mut(),
        newer: std::ptr::null_mut(),
        values: [0; 2],
        positions: [-1, -1],
    });
    // An access the caller holds, below the frames the raise leaves.
    let held = [0u8; 2];
    let outer = crate::access::prism_rt_access_begin(held.as_ptr(), 1, 1, std::ptr::null());
    // SAFETY: as above.
    unsafe {
        FRAMES = &mut *frames;
        let (error, _) = protected_call1(begins_accesses_and_raises as *const () as usize, 0);
        assert_eq!(error, ERROR);
        FRAMES = std::ptr::null_mut();
    }
    assert_eq!(
        crate::access::held_accesses(),
        1,
        "the caller's access stays"
    );
    assert_eq!(crate::access::prism_rt_access_depth(), outer + 1);
    crate::access::prism_rt_access_end(outer, outer + 1);
    assert_eq!(crate::access::prism_rt_access_depth(), 0);
}

// "Registers survive a raise": a helper that loads known values into x19 to x28 and d8 to d15,
// makes a protected call, and stores the registers after it returns.
macro_rules! register_helper {
    ($elf:literal) => {
        std::arch::global_asm!(
            ".p2align 2",
            ".globl {helper}",
            concat!($elf, ".type {helper}, %function"),
            "{helper}:",
            concat!($elf, "hint #34"),
            // x0 = code, x1 = the 18 values to load, x2 = where to store the 18 registers.
            "sub sp, sp, #256",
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
            "str x2, [sp, #160]",
            "ldp x19, x20, [x1, #0]",
            "ldp x21, x22, [x1, #16]",
            "ldp x23, x24, [x1, #32]",
            "ldp x25, x26, [x1, #48]",
            "ldp x27, x28, [x1, #64]",
            "ldp d8, d9, [x1, #80]",
            "ldp d10, d11, [x1, #96]",
            "ldp d12, d13, [x1, #112]",
            "ldp d14, d15, [x1, #128]",
            "add x1, sp, #176",
            "bl {call}",
            "ldr x9, [sp, #160]",
            "stp x19, x20, [x9, #0]",
            "stp x21, x22, [x9, #16]",
            "stp x23, x24, [x9, #32]",
            "stp x25, x26, [x9, #48]",
            "stp x27, x28, [x9, #64]",
            "stp d8, d9, [x9, #80]",
            "stp d10, d11, [x9, #96]",
            "stp d12, d13, [x9, #112]",
            "stp d14, d15, [x9, #128]",
            "ldp x19, x20, [sp, #16]",
            "ldp x21, x22, [sp, #32]",
            "ldp x23, x24, [sp, #48]",
            "ldp x25, x26, [sp, #64]",
            "ldp x27, x28, [sp, #80]",
            "ldp d8, d9, [sp, #96]",
            "ldp d10, d11, [sp, #112]",
            "ldp d12, d13, [sp, #128]",
            "ldp d14, d15, [sp, #144]",
            "ldp x29, x30, [sp, #0]",
            "add sp, sp, #256",
            "ret",
            concat!($elf, ".size {helper}, . - {helper}"),
            helper = sym prism_test_call_with_registers,
            call = sym prism_rt_protected_call,
        );
    };
}

#[cfg(target_vendor = "apple")]
register_helper!("//");
#[cfg(not(target_vendor = "apple"))]
register_helper!("");

extern "C" {
    fn prism_test_call_with_registers(code: usize, values: *const u64, out: *mut u64) -> u64;
}

/// Clobbers every callee-saved register the compiler lets code name, then raises: the
/// prologues of these frames saved them, and the raise skips their epilogues.
#[inline(never)]
fn clobbers_and_raises() -> ! {
    // SAFETY: the clobbered registers are declared; the raise holds nothing.
    unsafe {
        std::arch::asm!(
            "mov x20, #7", "mov x21, #7", "mov x22, #7", "mov x23, #7", "mov x24, #7",
            "mov x25, #7", "mov x26, #7", "mov x27, #7", "mov x28, #7",
            "fmov d8, xzr", "fmov d9, xzr", "fmov d10, xzr", "fmov d11, xzr",
            "fmov d12, xzr", "fmov d13, xzr", "fmov d14, xzr", "fmov d15, xzr",
            out("x20") _, out("x21") _, out("x22") _, out("x23") _, out("x24") _,
            out("x25") _, out("x26") _, out("x27") _, out("x28") _,
            out("d8") _, out("d9") _, out("d10") _, out("d11") _,
            out("d12") _, out("d13") _, out("d14") _, out("d15") _,
        );
        raise(ERROR)
    }
}

#[inline(never)]
fn second_frame(depth: u64) -> u64 {
    if depth == 0 {
        clobbers_and_raises()
    }
    std::hint::black_box(second_frame(depth - 1)) + 1
}

extern "C" fn three_frames(_: u64) -> u64 {
    second_frame(std::hint::black_box(1))
}

#[test]
fn registers_survive_a_raise() {
    let _lock = crate::test_lock();
    let _role = take_role();
    reset();
    let values: [u64; 18] = std::array::from_fn(|index| 0x1000 + index as u64);
    let mut out = [0u64; 18];
    // SAFETY: the helper restores the registers it loaded; the raising frames hold nothing.
    let error = unsafe {
        prism_test_call_with_registers(
            three_frames as *const () as usize,
            values.as_ptr(),
            out.as_mut_ptr(),
        )
    };
    assert_eq!(ErrorWord(error), ERROR);
    assert_eq!(out, values);
}

/// The child process a test runs itself as, to see a check end the program.
const CHILD: &str = "PRISM_UNWIND_TEST_CHILD";

#[inline(never)]
extern "C" fn rust_inner(_: u64) -> u64 {
    // SAFETY: holds nothing.
    unsafe { raise(ERROR) }
}

extern "C" fn rust_chain(a: u64) -> u64 {
    std::hint::black_box(rust_inner(std::hint::black_box(a))) + 1
}

#[test]
fn a_chain_of_rust_frames_that_raises_passes_the_frame_check() {
    let _lock = crate::test_lock();
    let _role = take_role();
    reset();
    arm_checks();
    // SAFETY: both frames are the raising entry's, holding nothing.
    let (error, _) = unsafe { protected_call1(rust_chain as *const () as usize, 0) };
    disarm_checks();
    assert_eq!(error, ERROR);
}

#[test]
fn a_protected_call_from_another_thread_waits_for_the_role() {
    // A run's thread holds the role; another thread's protected call runs once it is given back
    // (D23).
    let _lock = crate::test_lock();
    let role = take_role();
    reset();
    let started = std::sync::Arc::new(AtomicBool::new(false));
    let thread = std::thread::spawn({
        let started = started.clone();
        move || {
            started.store(true, Ordering::SeqCst);
            // SAFETY: a Rust function of one word.
            let result = unsafe { protected_call1(double as *const () as usize, 21) };
            (result, holds_role())
        }
    });
    while !started.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!(
        !thread.is_finished(),
        "the call waits while the role is held"
    );
    drop(role);
    assert_eq!(thread.join().unwrap(), ((ErrorWord::NONE, 42), false));
    assert!(!holds_role());
}

/// What the threads of [`two_threads_in_generated_code_at_once_end_the_program`] wait on.
static STEP: AtomicUsize = AtomicUsize::new(0);

extern "C" fn waits_then_raises(_: u64) -> u64 {
    STEP.store(1, Ordering::SeqCst);
    while STEP.load(Ordering::SeqCst) != 2 {
        std::thread::yield_now();
    }
    // SAFETY: holds nothing; the head is the other thread's record, which the raise finds.
    unsafe { raise(ERROR) }
}

extern "C" fn waits_forever(_: u64) -> u64 {
    STEP.store(2, Ordering::SeqCst);
    loop {
        std::thread::park();
    }
}

#[test]
fn two_threads_in_generated_code_at_once_end_the_program() {
    // A thread that calls generated code without the role (here through the trampoline
    // itself) while the role's holder is in it: the holder's raise finds the other thread's
    // record and ends the program instead of resuming on the other thread's stack (D23).
    if std::env::var_os(CHILD).is_some() {
        let _role = take_role();
        reset();
        let intruder = std::thread::spawn(|| {
            while STEP.load(Ordering::SeqCst) != 1 {
                std::thread::yield_now();
            }
            // SAFETY: a Rust function of one word, which never returns.
            unsafe { prism_rt_protected_call1(waits_forever as *const () as usize, 0) }
        });
        // SAFETY: a Rust function of one word; the check ends the program.
        let _ = unsafe { protected_call1(waits_then_raises as *const () as usize, 0) };
        let _ = intruder;
        unreachable!("the check ends the program");
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "unwind::tests::two_threads_in_generated_code_at_once_end_the_program",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(crate::PANIC_EXIT_STATUS));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(THREAD_MESSAGE), "{}", stderr);
}

#[test]
fn a_run_without_the_role_is_an_internal_error() {
    if std::env::var_os(CHILD).is_some() {
        reset();
        unreachable!("the check ends the program");
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "unwind::tests::a_run_without_the_role_is_an_internal_error",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(crate::PANIC_EXIT_STATUS));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("without the program role"), "{}", stderr);
}

#[test]
fn the_classification_of_frames_finds_an_image_below_generated_code() {
    // Frame records laid out as a stack: three frames above a protected record, the middle
    // one returning into code in no image (an address of the heap, standing for generated
    // code), the outer one into this test binary.
    let code = Box::new([0u8; 16]);
    let generated = code.as_ptr() as usize;
    let image = a_chain_of_rust_frames_that_raises_passes_the_frame_check as *const () as usize;
    let mut memory = [0usize; 10];
    let stack = memory.as_mut_ptr();
    let at = |index: usize| stack as usize + 8 * index;
    // SAFETY: every index is within `memory`.
    let set = |index: usize, value: usize| unsafe { *stack.add(index) = value };
    // Frame 0 returns into the raising entry (an image), frame 1 into generated code,
    // frame 2 into an image again: a violation.
    set(0, at(2));
    set(1, image);
    set(2, at(4));
    set(3, generated);
    set(4, at(6));
    set(5, image);
    set(6, at(8));
    set(7, image);
    // SAFETY: the records are in `memory`.
    let result = unsafe { classify_frames(at(0), at(0), at(8)) };
    assert!(result.is_err(), "{:?}", result);
    // Without the last image frame, the frames are the entry's and then generated code's.
    set(4, at(8));
    // SAFETY: as above.
    assert_eq!(unsafe { classify_frames(at(0), at(0), at(8)) }, Ok(()));
    // A frame pointer outside the stack between the raise and the record, as `x29` may be in
    // Rust code built without frame pointers, is not read: the check fails open.
    set(4, at(6));
    // SAFETY: nothing outside `memory` is read.
    assert_eq!(
        unsafe { classify_frames(usize::MAX - 7, at(0), at(8)) },
        Ok(())
    );
    assert_eq!(unsafe { classify_frames(at(0) + 3, at(0), at(8)) }, Ok(()));
    assert!(unsafe { classify_frames(at(0), at(0), at(8)) }.is_err());
}
