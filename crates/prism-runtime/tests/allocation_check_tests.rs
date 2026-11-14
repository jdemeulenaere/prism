//! End-to-end tests of the allocation check's failures, which end the process: each test runs
//! itself again as a child process that makes the failing call, and checks the child's output
//! and exit status (D13 of `runtime-strings-and-drops`).

use prism_runtime::{
    prism_rt_allocate, prism_rt_free, prism_rt_print_int, prism_rt_print_newline,
    ALLOCATION_CHECK_EXIT_STATUS, FREED_MEMORY_WRITTEN_MESSAGE, INVALID_FREE_MESSAGE,
};
use std::process::Command;

/// The variable telling a child process which failure to make.
const CHILD: &str = "PRISM_ALLOCATION_CHECK_CHILD";

/// Runs the test `name` of this binary as a child with `CHILD` set to `name`, returning its
/// stdout, stderr and exit status.
fn run_child(name: &str) -> (String, String, Option<i32>) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--test-threads", "1"])
        .env(CHILD, name)
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.code(),
    )
}

/// Whether this process is the child of the test `name`.
fn is_child(name: &str) -> bool {
    std::env::var(CHILD).as_deref() == Ok(name)
}

#[test]
fn a_double_free_is_reported() {
    // The scenario "A double free is reported" of the `execution` spec: the output printed
    // before is flushed, the message is written and the status is 102.
    if is_child("a_double_free_is_reported") {
        prism_runtime::start(Vec::new(), true);
        prism_rt_print_int(7);
        prism_rt_print_newline();
        let pointer = prism_rt_allocate(5, 1);
        // SAFETY: the first free is valid; the second is caught by the check before it reaches
        // the allocator.
        unsafe {
            prism_rt_free(pointer, 5, 1);
            prism_rt_free(pointer, 5, 1);
        }
        unreachable!("the second free ends the process");
    }
    let (stdout, stderr, status) = run_child("a_double_free_is_reported");
    assert!(stdout.contains("7\n"), "stdout: {}", stdout);
    assert!(
        stderr.contains(&format!("{}\n", INVALID_FREE_MESSAGE)),
        "stderr: {}",
        stderr
    );
    assert_eq!(status, Some(ALLOCATION_CHECK_EXIT_STATUS));
}

#[test]
fn a_free_of_another_size_is_reported() {
    if is_child("a_free_of_another_size_is_reported") {
        prism_runtime::start(Vec::new(), true);
        let pointer = prism_rt_allocate(16, 8);
        // SAFETY: the check catches the wrong size before the allocator sees it.
        unsafe { prism_rt_free(pointer, 8, 8) };
        unreachable!("the free ends the process");
    }
    let (_, stderr, status) = run_child("a_free_of_another_size_is_reported");
    assert!(stderr.contains(INVALID_FREE_MESSAGE), "stderr: {}", stderr);
    assert_eq!(status, Some(ALLOCATION_CHECK_EXIT_STATUS));
}

#[test]
fn a_double_free_long_after_the_first_is_reported() {
    // The quarantine let the allocation go, and its block waits in the pool for the next
    // allocation of its class: the map still knows it is not allocated.
    let name = "a_double_free_long_after_the_first_is_reported";
    if is_child(name) {
        prism_runtime::start(Vec::new(), true);
        let pointer = prism_rt_allocate(32, 8);
        // SAFETY: the frees are valid but the last, which the check catches before it
        // reaches the allocator.
        unsafe {
            prism_rt_free(pointer, 32, 8);
            // More frees than the quarantine holds, of another size class.
            for _ in 0..2 * prism_runtime::QUARANTINE_ALLOCATIONS {
                let other = prism_rt_allocate(200, 8);
                prism_rt_free(other, 200, 8);
            }
            prism_rt_free(pointer, 32, 8);
        }
        unreachable!("the second free ends the process");
    }
    let (_, stderr, status) = run_child(name);
    assert!(
        stderr.contains(&format!("{}\n", INVALID_FREE_MESSAGE)),
        "stderr: {}",
        stderr
    );
    assert_eq!(status, Some(ALLOCATION_CHECK_EXIT_STATUS));
}

#[test]
fn a_reallocation_of_another_size_is_reported() {
    // A reallocation frees its old allocation: one the map does not hold with that size is
    // an invalid free, whether the sizes have one class (16 and 12 bytes) or not.
    for (case, claimed) in [("same_class", 12usize), ("other_class", 64)] {
        let name = "a_reallocation_of_another_size_is_reported";
        if std::env::var(CHILD).as_deref() == Ok(case) {
            prism_runtime::start(Vec::new(), true);
            let pointer = prism_rt_allocate(16, 8);
            // SAFETY: the check catches the wrong size before the allocator sees it.
            unsafe { prism_runtime::prism_rt_reallocate(pointer, claimed, 128, 8) };
            unreachable!("the reallocation ends the process");
        }
        if std::env::var(CHILD).is_ok() {
            continue;
        }
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture", "--test-threads", "1"])
            .env(CHILD, case)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(INVALID_FREE_MESSAGE),
            "{}: {}",
            case,
            stderr
        );
        assert_eq!(
            output.status.code(),
            Some(ALLOCATION_CHECK_EXIT_STATUS),
            "{}",
            case
        );
    }
}

#[test]
fn a_write_to_freed_memory_is_reported_when_main_returns() {
    // The scenario of the `execution` spec: the freed allocation is still in the quarantine
    // when the run ends, and its fill was changed.
    let name = "a_write_to_freed_memory_is_reported_when_main_returns";
    if is_child(name) {
        prism_runtime::start(Vec::new(), true);
        let pointer = prism_rt_allocate(32, 8);
        // SAFETY: the free is valid, and the quarantine keeps the freed memory mapped.
        unsafe {
            prism_rt_free(pointer, 32, 8);
            pointer.add(8).write(1);
        }
        std::process::exit(prism_runtime::finish());
    }
    let (_, stderr, status) = run_child(name);
    assert!(
        stderr.contains(&format!("{}\n", FREED_MEMORY_WRITTEN_MESSAGE)),
        "stderr: {}",
        stderr
    );
    assert!(!stderr.contains("still live"), "stderr: {}", stderr);
    assert_eq!(status, Some(ALLOCATION_CHECK_EXIT_STATUS));
}

#[test]
fn a_write_to_freed_memory_is_reported_when_it_leaves_the_quarantine() {
    // The scenario of the `execution` spec: later frees push the written allocation out of
    // the quarantine, which ends the program there, after its output is flushed.
    let name = "a_write_to_freed_memory_is_reported_when_it_leaves_the_quarantine";
    if is_child(name) {
        prism_runtime::start(Vec::new(), true);
        prism_rt_print_int(7);
        prism_rt_print_newline();
        let pointer = prism_rt_allocate(32, 8);
        // SAFETY: the frees are valid, and the quarantine keeps the freed memory mapped.
        unsafe {
            prism_rt_free(pointer, 32, 8);
            pointer.write(0);
            for _ in 0..2000 {
                let other = prism_rt_allocate(64, 8);
                prism_rt_free(other, 64, 8);
            }
        }
        unreachable!("the write is found when the allocation leaves the quarantine");
    }
    let (stdout, stderr, status) = run_child(name);
    assert!(stdout.contains("7\n"), "stdout: {}", stdout);
    assert!(
        stderr.contains(&format!("{}\n", FREED_MEMORY_WRITTEN_MESSAGE)),
        "stderr: {}",
        stderr
    );
    assert_eq!(status, Some(ALLOCATION_CHECK_EXIT_STATUS));
}

#[test]
fn a_leak_ends_the_run_with_status_102() {
    // The scenario "A leak is reported", through `finish` as `prism run` calls it.
    if is_child("a_leak_ends_the_run_with_status_102") {
        prism_runtime::start(Vec::new(), true);
        let _leaked = prism_rt_allocate(5, 1);
        std::process::exit(prism_runtime::finish());
    }
    let (_, stderr, status) = run_child("a_leak_ends_the_run_with_status_102");
    assert!(
        stderr.contains("allocation check: allocations still live at exit: 1 (5 bytes)\n"),
        "stderr: {}",
        stderr
    );
    assert_eq!(status, Some(ALLOCATION_CHECK_EXIT_STATUS));
}

#[test]
fn a_runtime_error_without_a_location_writes_no_location_line() {
    // "stack overflow" raised inside glue, which has no location (D14 of `heap-boxes`): the
    // output printed before is flushed, then exactly the message, with status 101.
    if is_child("a_runtime_error_without_a_location_writes_no_location_line") {
        prism_runtime::start(Vec::new(), false);
        prism_rt_print_int(3);
        prism_rt_print_newline();
        prism_runtime::prism_rt_panic_without_location(
            prism_runtime::PanicKind::StackOverflow as u32,
        );
    }
    let (stdout, stderr, status) =
        run_child("a_runtime_error_without_a_location_writes_no_location_line");
    assert!(stdout.contains("3\n"), "stdout: {}", stdout);
    assert!(
        stderr.ends_with("panic: stack overflow\n"),
        "stderr: {}",
        stderr
    );
    assert!(!stderr.contains("  at "), "stderr: {}", stderr);
    assert_eq!(status, Some(prism_runtime::PANIC_EXIT_STATUS));
}
