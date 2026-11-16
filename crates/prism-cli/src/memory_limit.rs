//! A ceiling on the memory one `prism` process may use, so that a runaway program or a runaway
//! compilation ends itself instead of the machine. On 2026-11-17 fourteen `prism` children of
//! one test run each grew past 1.4 GB and the user's machine ran out of memory.
//!
//! A thread reads the process's peak resident size every 50 ms and ends the process with a
//! message when it passes the limit: 1,024 MB by default, `PRISM_MEMORY_LIMIT_MB` megabytes when
//! set, and no limit for `0`. The peak resident size undercounts once the system compresses or
//! swaps the process's pages, which a process reaches the limit long before.

use std::time::Duration;

/// The limit when the variable is not set, in megabytes.
const DEFAULT_LIMIT_MEGABYTES: u64 = 1024;

/// The variable that changes the limit: megabytes, `0` for none.
const VARIABLE: &str = "PRISM_MEMORY_LIMIT_MB";

/// The status of a process ended by the limit (128 + 9, a killed process's).
pub const EXIT_STATUS: i32 = 137;

/// Starts the thread that ends this process once it has used more memory than the limit.
pub fn start() {
    let megabytes = match std::env::var(VARIABLE) {
        Ok(text) => text.trim().parse::<u64>().unwrap_or_else(|_| {
            eprintln!(
                "warning: {}={:?} is not a number of megabytes; the limit stays {} MB",
                VARIABLE, text, DEFAULT_LIMIT_MEGABYTES
            );
            DEFAULT_LIMIT_MEGABYTES
        }),
        Err(_) => DEFAULT_LIMIT_MEGABYTES,
    };
    if megabytes == 0 {
        return;
    }
    let limit = megabytes.saturating_mul(1024 * 1024);
    let watch = move || loop {
        if peak_resident_bytes().is_some_and(|used| used > limit) {
            eprintln!(
                "error: this prism process used more than {} MB of memory and was stopped\n   \
                 = help: a program or a compilation that needs more sets {} (megabytes; 0 for no \
                 limit)",
                megabytes, VARIABLE
            );
            end_now();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // A process that cannot start the thread runs without the limit, as on a target without it.
    let _ = std::thread::Builder::new()
        .name("memory-limit".to_string())
        .stack_size(64 * 1024)
        .spawn(watch);
}

/// The most memory this process has had resident, in bytes; `None` where the system does not
/// say.
#[cfg(unix)]
fn peak_resident_bytes() -> Option<u64> {
    // `struct rusage`: two `timeval`s of sixteen bytes each, then fourteen `long`s, of which
    // the first is `ru_maxrss`.
    #[repr(C)]
    struct ResourceUsage {
        user_time: [i64; 2],
        system_time: [i64; 2],
        peak_resident: i64,
        rest: [i64; 13],
    }
    extern "C" {
        fn getrusage(who: i32, usage: *mut ResourceUsage) -> i32;
    }
    let mut usage = std::mem::MaybeUninit::<ResourceUsage>::zeroed();
    // SAFETY: `usage` is a writable `struct rusage`, which `getrusage(RUSAGE_SELF, ..)` fills.
    if unsafe { getrusage(0, usage.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: zeroed, then filled by `getrusage`; every field is an integer.
    let peak = unsafe { usage.assume_init() }.peak_resident.max(0) as u64;
    // Bytes on Apple's systems, kilobytes elsewhere.
    Some(if cfg!(target_vendor = "apple") {
        peak
    } else {
        peak.saturating_mul(1024)
    })
}

#[cfg(not(unix))]
fn peak_resident_bytes() -> Option<u64> {
    None
}

/// Ends the process at once, without running exit handlers, which may wait for the thread that
/// ran away.
#[cfg(unix)]
fn end_now() -> ! {
    extern "C" {
        fn _exit(status: i32) -> !;
    }
    // SAFETY: `_exit` takes a status and does not return.
    unsafe { _exit(EXIT_STATUS) }
}

#[cfg(not(unix))]
fn end_now() -> ! {
    std::process::exit(EXIT_STATUS)
}
