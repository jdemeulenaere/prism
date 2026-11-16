//! Raises through compiled code, from Rust (D7, D11 and D12 of `error-unwinding`): the scenarios
//! "A runtime frame between two Prism frames", "A handler's error comes back as a value" and "A
//! call from another thread". Each runs in a child process of this test binary with errors
//! raised, since the switch is read once per process and two of them end the program.

use crate::test_support::lower_source;
use crate::{check_file, Program};
use prism_runtime::errors::ErrorWord;
use prism_runtime::FunctionValue;

/// The variable that makes this test binary a child running one scenario.
const CHILD: &str = "PRISM_UNWIND_TESTS_CHILD";

/// Runs the test `name` in a child process with errors raised: its status and stderr.
fn run_child(name: &str) -> (Option<i32>, String) {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("unwind_tests::{}", name),
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, name)
        .env("PRISM_ERROR_RETURNS", "1")
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Whether this process is the child running `name`.
fn is_child(name: &str) -> bool {
    std::env::var(CHILD).is_ok_and(|child| child == name)
}

/// The program of `source`, compiled with the member modules.
fn compile(source: &str) -> Program {
    let mut files = crate::test_support::lower_files(&crate::test_support::bundled(&[]));
    files.push(lower_source(source));
    for file in &files {
        check_file(file).unwrap_or_else(|errors| panic!("{:?}", errors));
    }
    Program::compile(&files).unwrap_or_else(|error| panic!("{}", error))
}

const DIVIDES: &str = "fun zero(): Int = 0\n\
    fun divide(): Int = 1 / zero()\n\
    fun handler(): () -> Unit = { val n = 1 / zero() }\n";

/// Calls the generated code at `code`, a function of no parameters, directly: a Rust frame
/// between the protected call and a frame of generated code.
#[no_mangle]
#[inline(never)]
extern "C" fn prism_test_rust_frame_between(code: u64) -> u64 {
    // SAFETY: `code` is `divide`, of no parameters and an `Int` result.
    let code: extern "C" fn() -> i32 = unsafe { std::mem::transmute(code as usize) };
    std::hint::black_box(code()) as u64
}

/// execution: "A runtime frame between two Prism frames".
#[test]
fn a_runtime_frame_between_two_prism_frames() {
    let name = "a_runtime_frame_between_two_prism_frames";
    if is_child(name) {
        let program = compile(DIVIDES);
        let divide = program.function_address("main::divide").unwrap() as u64;
        let _role = prism_runtime::unwind::take_role();
        prism_runtime::unwind::reset();
        prism_runtime::unwind::arm_checks();
        // SAFETY: the Rust function takes one word.
        let _ = unsafe {
            prism_runtime::unwind::protected_call1(
                prism_test_rust_frame_between as *const () as usize,
                divide,
            )
        };
        unreachable!("the frame check ends the program");
    }
    let (status, stderr) = run_child(name);
    assert_eq!(status, Some(101), "{}", stderr);
    assert!(
        stderr.contains(prism_runtime::unwind::FRAME_MESSAGE),
        "{}",
        stderr
    );
    assert!(
        stderr.contains("prism_test_rust_frame_between"),
        "{}",
        stderr
    );
}

/// code-generation: "A handler's error comes back as a value": a function value whose code
/// divides by zero, called from Rust, gives the error, and the shadow frames are those of before
/// the call.
#[test]
fn a_handlers_error_comes_back_as_a_value() {
    let name = "a_handlers_error_comes_back_as_a_value";
    if is_child(name) {
        let program = compile(DIVIDES);
        let _role = prism_runtime::unwind::take_role();
        prism_runtime::unwind::reset();
        prism_runtime::unwind::arm_checks();
        let make = program.function_address("main::handler").unwrap();
        // SAFETY: `handler` writes a `() -> Unit` value through its result address.
        let make: extern "C" fn(*mut FunctionValue) = unsafe { std::mem::transmute(make) };
        let mut value = std::mem::MaybeUninit::<FunctionValue>::uninit();
        make(value.as_mut_ptr());
        // SAFETY: `make` wrote the value.
        let value = unsafe { value.assume_init() };
        let before = prism_runtime::unwind::shadow_head();
        // SAFETY: a live `() -> Unit` value.
        let error: ErrorWord = unsafe { value.call() };
        assert!(error.is_error());
        // SAFETY: the call gave the word of a live error object.
        unsafe {
            assert_eq!(
                prism_runtime::errors::kind_of(error),
                prism_runtime::PanicKind::DivisionByZero
            );
            prism_runtime::prism_rt_object_release(error.0 as *mut u8);
        }
        assert_eq!(prism_runtime::unwind::shadow_head(), before);
        // A second call raises again, and this frame goes on.
        // SAFETY: as above.
        let again = unsafe { value.call() };
        assert!(again.is_error());
        // SAFETY: as above.
        unsafe { prism_runtime::prism_rt_object_release(again.0 as *mut u8) };
        println!("returned");
        std::process::exit(0);
    }
    let (status, stderr) = run_child(name);
    assert_eq!(status, Some(0), "{}", stderr);
}

/// code-generation: "A call from another thread": while the program role is held, a protected
/// call of compiled code from a second thread waits for it, and gives its error once the role
/// is given back (D23).
#[test]
fn a_call_from_another_thread() {
    let name = "a_call_from_another_thread";
    if is_child(name) {
        let program = compile(DIVIDES);
        let divide = program.function_address("main::divide").unwrap() as usize;
        let role = prism_runtime::unwind::take_role();
        prism_runtime::unwind::reset();
        prism_runtime::unwind::arm_checks();
        let thread = std::thread::spawn(move || {
            // SAFETY: `divide` takes nothing.
            unsafe { prism_runtime::unwind::protected_call1(divide, 0) }.0
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!thread.is_finished(), "the call waits for the role");
        drop(role);
        let error = thread.join().unwrap();
        // SAFETY: the call gave the word of a live error object.
        unsafe {
            assert_eq!(
                prism_runtime::errors::kind_of(error),
                prism_runtime::PanicKind::DivisionByZero
            );
            prism_runtime::prism_rt_object_release(error.0 as *mut u8);
        }
        println!("returned");
        std::process::exit(0);
    }
    let (status, stderr) = run_child(name);
    assert_eq!(status, Some(0), "{}", stderr);
}
