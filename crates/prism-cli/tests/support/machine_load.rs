//! How busy other processes kept the machine during a benchmark's runs, for the benchmarks that
//! judge wall time (`app_frame_timing.rs`, `compile_timing.rs`): a wall-clock figure over its
//! bound on a busy machine is undecided, not missed, since its runs waited for cores.
//!
//! Each benchmark includes this file as a module of its own (`#[path]`), and uses what it needs.
#![allow(dead_code)]

use std::process::Command;

/// The machine's load, as `uptime` prints it, for the reader of the figures.
pub fn print_load(when: &str) {
    if let Ok(output) = Command::new("uptime").output() {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(load) = text.split("load average").nth(1) {
            println!("machine load average{} {}", load.trim_end(), when);
        }
    }
}

/// The share of the cores' time that other processes may use during the runs before the
/// machine counts as busy: a third. Above it a wall-clock figure over its bound is no miss.
///
/// A wall-clock time holds the waits for a core, and the spread of the runs shows them only
/// when the load comes and goes. Beside builds that kept 88 % of the cores busy when the
/// benchmark started and 99 % when it ended, the cold first frame read 58 ms (52 to 67 in
/// all but ten of twenty runs) where it takes 40 ms (39.9 to 40.5) on a quiet machine: a miss
/// of its 50 ms by the machine alone (the review of `frame-measurement`). A third is under
/// where the machine began to show in that figure's bracketing runs: with others on 27 and
/// 35 % of the cores they stayed under 45.2 ms, and with others on 41 and 54 % they reached
/// 51.5 ms.
pub const BUSY: f64 = 1.0 / 3.0;

/// Whether a share of the cores' time used by other processes, where the system tells it,
/// makes the machine busy ([`BUSY`]). A machine that does not tell is taken as quiet.
pub fn busy(others: Option<f64>) -> bool {
    others.is_some_and(|share| share > BUSY)
}

/// The time the machine's cores have spent busy and idle since it started, and the processor
/// time of this process's finished children, the runs: what two readings differ by says how
/// much of the cores' time other processes used between them.
#[derive(Debug, Clone, Copy)]
pub struct ProcessorTime {
    /// Ticks of a hundredth of a second, over all cores; the kernel's counts wrap.
    pub busy: u32,
    pub idle: u32,
    /// Seconds.
    pub children: f64,
}

impl ProcessorTime {
    /// The reading now, where the system gives one (macOS).
    #[cfg(target_os = "macos")]
    pub fn now() -> Option<ProcessorTime> {
        use std::ffi::{c_int, c_long};
        /// `struct timeval` and the start of `struct rusage`.
        #[repr(C)]
        #[derive(Default)]
        struct Timeval {
            seconds: c_long,
            microseconds: i32,
        }
        #[repr(C)]
        #[derive(Default)]
        struct Usage {
            user: Timeval,
            system: Timeval,
            rest: [c_long; 14],
        }
        extern "C" {
            fn mach_host_self() -> u32;
            fn host_statistics(host: u32, flavor: c_int, info: *mut u32, count: *mut u32) -> c_int;
            fn getrusage(who: c_int, usage: *mut Usage) -> c_int;
        }
        const HOST_CPU_LOAD_INFO: c_int = 3;
        const RUSAGE_CHILDREN: c_int = -1;
        // User, system, idle and nice ticks.
        let mut ticks = [0u32; 4];
        let mut count = ticks.len() as u32;
        let mut usage = Usage::default();
        // SAFETY: the buffers are locals of the calls' types, with their sizes.
        let read = unsafe {
            host_statistics(
                mach_host_self(),
                HOST_CPU_LOAD_INFO,
                ticks.as_mut_ptr(),
                &mut count,
            ) == 0
                && getrusage(RUSAGE_CHILDREN, &mut usage) == 0
        };
        let seconds = |time: &Timeval| time.seconds as f64 + time.microseconds as f64 / 1e6;
        read.then(|| ProcessorTime {
            busy: ticks[0].wrapping_add(ticks[1]).wrapping_add(ticks[3]),
            idle: ticks[2],
            children: seconds(&usage.user) + seconds(&usage.system),
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub fn now() -> Option<ProcessorTime> {
        None
    }

    /// The share of all cores' time between `earlier` and this reading that processes other
    /// than the runs, this process's children that finished between them, used.
    pub fn others_since(&self, earlier: &ProcessorTime) -> Option<f64> {
        self.others_besides(earlier, self.children - earlier.children)
    }

    /// The share of all cores' time between `earlier` and this reading that work other than
    /// `own` seconds of processor time, the runs', used: for runs on a thread of this process,
    /// whose time the thread's own clock gives.
    pub fn others_besides(&self, earlier: &ProcessorTime, own: f64) -> Option<f64> {
        let busy = self.busy.wrapping_sub(earlier.busy) as f64 / 100.0;
        let idle = self.idle.wrapping_sub(earlier.idle) as f64 / 100.0;
        (busy + idle > 0.0).then(|| ((busy - own).max(0.0) / (busy + idle)).min(1.0))
    }
}
