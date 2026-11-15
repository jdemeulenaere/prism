//! The program thread's own counters (D2 of `frame-measurement`), which frame statistics read
//! beside the wall clock: the processor time the thread used, the instructions it ran, and the
//! part of that time it spent on efficiency cores.
//!
//! A frame's wall time says what a person waited for, and depends on what the machine was
//! doing: the same toggle of the 1,000-item todo app runs 3.95 million instructions whether it
//! takes 0.25 ms on a performance core at 4 GHz or 3 ms on an efficiency core at 1 GHz, where
//! macOS runs a thread that wakes on an idle machine. These counters tell the two apart: the
//! instructions are the frame's work, the same from run to run within a thousandth, and the
//! time on efficiency cores says where the scheduler ran it.
//!
//! What each platform gives ([`Capabilities`]):
//!
//! - **macOS**: the three, from the kernel's per-thread counters (`thread_selfcounts`, one
//!   system call for all of them). The entry point is not in the SDK's headers, so it is
//!   looked up by name when a clock is made, and a machine or a kernel without it, or one
//!   whose counters read zero (a virtual machine without performance counters), a sandbox
//!   that refuses the call, or a translated process (an x86-64 binary under Rosetta, which is
//!   told a timebase that is not the kernel's), falls back to the thread's processor clock
//!   alone. Efficiency cores are told apart only on a machine with two kinds of cores.
//! - **Linux**: processor time, from the thread's clock.
//! - **Elsewhere**: nothing.
//!
//! Reading the counters allocates nothing. A reading that the system refuses is no reading
//! ([`ThreadClock::now`] gives `None`), never one of zeros: a report says nothing of counters
//! it could not read.

/// What the current thread has used since it started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ThreadUsage {
    /// Processor time in nanoseconds, in user and kernel mode.
    pub cpu: u64,
    /// The part of `cpu` spent on efficiency cores.
    pub efficiency: u64,
    /// Instructions run, in user and kernel mode.
    pub instructions: u64,
}

impl ThreadUsage {
    /// What was used between `earlier` and this reading.
    pub fn since(self, earlier: ThreadUsage) -> ThreadUsage {
        ThreadUsage {
            cpu: self.cpu.saturating_sub(earlier.cpu),
            efficiency: self.efficiency.saturating_sub(earlier.efficiency),
            instructions: self.instructions.saturating_sub(earlier.instructions),
        }
    }

    /// Adds `other` to this usage.
    pub fn add(&mut self, other: ThreadUsage) {
        self.cpu += other.cpu;
        self.efficiency += other.efficiency;
        self.instructions += other.instructions;
    }
}

/// Which numbers of a [`ThreadUsage`] the platform gives: the others stay zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub cpu: bool,
    pub instructions: bool,
    /// Whether `efficiency` is told apart: the machine has performance and efficiency cores,
    /// and the platform says which the thread ran on.
    pub core_kinds: bool,
}

/// Reads the current thread's counters. Making one finds out what the platform gives.
#[derive(Debug, Clone, Copy)]
pub struct ThreadClock {
    source: imp::Source,
    /// A clock whose readings the system refuses, for tests.
    #[cfg(test)]
    refused: bool,
}

impl Default for ThreadClock {
    fn default() -> ThreadClock {
        ThreadClock::new()
    }
}

impl ThreadClock {
    /// The clock of this platform.
    pub fn new() -> ThreadClock {
        ThreadClock {
            source: imp::Source::find(),
            #[cfg(test)]
            refused: false,
        }
    }

    /// The clock of this platform, every reading of which the system refuses: what a kernel
    /// that stops answering looks like.
    #[cfg(test)]
    pub fn refused() -> ThreadClock {
        ThreadClock {
            refused: true,
            ..ThreadClock::new()
        }
    }

    /// What [`ThreadClock::now`] gives.
    pub fn capabilities(&self) -> Capabilities {
        self.source.capabilities()
    }

    /// What the current thread has used so far, or `None` when the platform counts nothing or
    /// the system refused the reading.
    pub fn now(&self) -> Option<ThreadUsage> {
        #[cfg(test)]
        if self.refused {
            return None;
        }
        self.source.now()
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Capabilities, ThreadUsage};
    use std::ffi::{c_char, c_int, c_void};

    /// One record of `thread_selfcounts`: the thread's totals, or its totals on one kind of
    /// core.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct TimeAndInstructions {
        instructions: u64,
        cycles: u64,
        user_time: u64,
        system_time: u64,
    }

    /// `thread_selfcounts(kind, buffer, size)`.
    type SelfCounts = unsafe extern "C" fn(u32, *mut c_void, usize) -> c_int;

    /// The kinds of records: the thread's totals, and one record per kind of core, the
    /// performance cores first.
    const TOTALS: u32 = 3;
    const PER_CORE_KIND: u32 = 4;

    #[repr(C)]
    struct Timebase {
        numerator: u32,
        denominator: u32,
    }

    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
    const CLOCK_THREAD_CPUTIME_ID: u32 = 16;

    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn mach_timebase_info(info: *mut Timebase) -> c_int;
        fn clock_gettime_nsec_np(clock: u32) -> u64;
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_size: *mut usize,
            new: *mut c_void,
            new_size: usize,
        ) -> c_int;
    }

    #[derive(Debug, Clone, Copy)]
    pub enum Source {
        /// The kernel's counters, whose times are in ticks of `numerator / denominator`
        /// nanoseconds, with a record per kind of core when `core_kinds` is set.
        Counters {
            call: SelfCounts,
            core_kinds: bool,
            numerator: u64,
            denominator: u64,
        },
        /// The thread's processor clock.
        Clock,
    }

    /// Reads the records of `kind` into `records`, and gives whether the kernel filled them.
    fn read(call: SelfCounts, kind: u32, records: &mut [TimeAndInstructions]) -> bool {
        // SAFETY: the buffer is `records`, whose size in bytes is given, and the kernel writes
        // at most that many.
        unsafe {
            call(
                kind,
                records.as_mut_ptr().cast(),
                std::mem::size_of_val(records),
            ) == 0
        }
    }

    /// Whether the machine has two kinds of cores, the efficiency ones second.
    fn has_efficiency_cores() -> bool {
        let mut levels: u32 = 0;
        let mut size = std::mem::size_of::<u32>();
        // SAFETY: the name is a C string, and the buffer is `levels` with its size.
        let read = unsafe {
            sysctlbyname(
                c"hw.nperflevels".as_ptr(),
                (&raw mut levels).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if read != 0 || levels != 2 {
            return false;
        }
        let mut name = [0u8; 32];
        let mut size = name.len();
        // SAFETY: as above, with `name` as the buffer.
        let read = unsafe {
            sysctlbyname(
                c"hw.perflevel1.name".as_ptr(),
                name.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        read == 0 && name.starts_with(b"Efficiency")
    }

    /// Whether the process is translated: an x86-64 binary that Rosetta runs on Apple
    /// silicon. The kernel's counters give times in its own ticks (125/3 ns), and such a
    /// process is told a timebase of one nanosecond per tick, so its times would read 41 times
    /// too short. Not verified on a machine with Rosetta.
    fn translated() -> bool {
        if !cfg!(target_arch = "x86_64") {
            return false;
        }
        let mut translated: c_int = 0;
        let mut size = std::mem::size_of::<c_int>();
        // SAFETY: the name is a C string, and the buffer is `translated` with its size.
        let read = unsafe {
            sysctlbyname(
                c"sysctl.proc_translated".as_ptr(),
                (&raw mut translated).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        read == 0 && translated == 1
    }

    impl Source {
        pub fn find() -> Source {
            if translated() {
                return Source::Clock;
            }
            // SAFETY: the symbol's name is a C string; a null result is checked.
            let symbol = unsafe { dlsym(RTLD_DEFAULT, c"thread_selfcounts".as_ptr()) };
            if symbol.is_null() {
                return Source::Clock;
            }
            // SAFETY: the symbol is the system library's entry point, of this signature.
            let call: SelfCounts = unsafe { std::mem::transmute(symbol) };
            let mut timebase = Timebase {
                numerator: 0,
                denominator: 0,
            };
            // SAFETY: the pointer is to a local of the call's type.
            if unsafe { mach_timebase_info(&mut timebase) } != 0 || timebase.denominator == 0 {
                return Source::Clock;
            }
            let core_kinds = has_efficiency_cores();
            let mut records = [TimeAndInstructions::default(); 2];
            let filled = if core_kinds {
                read(call, PER_CORE_KIND, &mut records)
            } else {
                read(call, TOTALS, &mut records[..1])
            };
            // A kernel that does not count instructions fills zeros.
            if !filled || records[0].instructions + records[1].instructions == 0 {
                return Source::Clock;
            }
            Source::Counters {
                call,
                core_kinds,
                numerator: timebase.numerator as u64,
                denominator: timebase.denominator as u64,
            }
        }

        pub fn capabilities(&self) -> Capabilities {
            match self {
                Source::Counters { core_kinds, .. } => Capabilities {
                    cpu: true,
                    instructions: true,
                    core_kinds: *core_kinds,
                },
                Source::Clock => Capabilities {
                    cpu: true,
                    instructions: false,
                    core_kinds: false,
                },
            }
        }

        pub fn now(&self) -> Option<ThreadUsage> {
            match *self {
                Source::Counters {
                    call,
                    core_kinds,
                    numerator,
                    denominator,
                } => {
                    let mut records = [TimeAndInstructions::default(); 2];
                    let filled = if core_kinds {
                        read(call, PER_CORE_KIND, &mut records)
                    } else {
                        read(call, TOTALS, &mut records[..1])
                    };
                    if !filled {
                        return None;
                    }
                    let nanoseconds = |record: &TimeAndInstructions| {
                        (record.user_time + record.system_time) * numerator / denominator
                    };
                    let efficiency = nanoseconds(&records[1]);
                    Some(ThreadUsage {
                        cpu: nanoseconds(&records[0]) + efficiency,
                        efficiency,
                        instructions: records[0].instructions + records[1].instructions,
                    })
                }
                Source::Clock => {
                    // SAFETY: the call reads the calling thread's clock.
                    let cpu = unsafe { clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) };
                    // The call gives zero when it fails, which no running thread has used.
                    (cpu > 0).then_some(ThreadUsage {
                        cpu,
                        ..ThreadUsage::default()
                    })
                }
            }
        }

        /// The thread's processor clock alone, which the counters' time must agree with.
        #[cfg(test)]
        pub fn clock() -> Source {
            Source::Clock
        }
    }
}

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
mod imp {
    use super::{Capabilities, ThreadUsage};
    use std::ffi::c_int;

    #[repr(C)]
    struct Timespec {
        seconds: i64,
        nanoseconds: i64,
    }

    const CLOCK_THREAD_CPUTIME_ID: c_int = 3;

    extern "C" {
        fn clock_gettime(clock: c_int, time: *mut Timespec) -> c_int;
    }

    #[derive(Debug, Clone, Copy)]
    pub enum Source {
        Clock,
    }

    impl Source {
        pub fn find() -> Source {
            Source::Clock
        }

        pub fn capabilities(&self) -> Capabilities {
            Capabilities {
                cpu: true,
                instructions: false,
                core_kinds: false,
            }
        }

        pub fn now(&self) -> Option<ThreadUsage> {
            let mut time = Timespec {
                seconds: 0,
                nanoseconds: 0,
            };
            // SAFETY: the pointer is to a local of the call's type.
            if unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut time) } != 0 {
                return None;
            }
            Some(ThreadUsage {
                cpu: time.seconds as u64 * 1_000_000_000 + time.nanoseconds as u64,
                ..ThreadUsage::default()
            })
        }
    }
}

#[cfg(not(any(
    target_os = "macos",
    all(target_os = "linux", target_pointer_width = "64")
)))]
mod imp {
    use super::{Capabilities, ThreadUsage};

    #[derive(Debug, Clone, Copy)]
    pub enum Source {
        None,
    }

    impl Source {
        pub fn find() -> Source {
            Source::None
        }

        pub fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }

        pub fn now(&self) -> Option<ThreadUsage> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ui: "The thread's counters follow its work". Work on the thread advances what the
    /// platform counts, by at least the work done; a sleep advances none of it by as much as
    /// the sleep.
    #[test]
    fn the_threads_counters_follow_its_work() {
        std::thread::spawn(|| {
            let clock = ThreadClock::new();
            let capabilities = clock.capabilities();
            if cfg!(any(target_os = "macos", target_os = "linux")) {
                assert!(capabilities.cpu, "{:?}", capabilities);
            }
            // A platform that counts nothing gives no reading, and one that counts gives one.
            assert_eq!(clock.now().is_some(), capabilities.cpu);
            let now = || clock.now().unwrap_or_default();
            let before = now();
            let mut sum = 0u64;
            for step in 0..2_000_000u64 {
                sum = std::hint::black_box(sum.wrapping_add(step));
            }
            std::hint::black_box(sum);
            let worked = now().since(before);
            if capabilities.cpu {
                assert!(worked.cpu > 0, "{:?}", worked);
            }
            if capabilities.instructions {
                assert!(worked.instructions >= 2_000_000, "{:?}", worked);
            }
            assert!(worked.efficiency <= worked.cpu, "{:?}", worked);
            if !capabilities.core_kinds {
                assert_eq!(worked.efficiency, 0);
            }
            let before = now();
            std::thread::sleep(std::time::Duration::from_millis(50));
            let slept = now().since(before);
            assert!(slept.cpu < 25_000_000, "{:?}", slept);
        })
        .join()
        .unwrap();
    }

    /// ui: "A reading the system refuses is no reading". A clock whose readings are refused
    /// gives none, not a usage of zeros.
    #[test]
    fn a_refused_reading_is_no_reading() {
        let clock = ThreadClock::refused();
        assert_eq!(clock.now(), None);
    }

    /// ui: "The fallback clock agrees with the kernel's counters". Where macOS gives the
    /// kernel's counters, the processor time they give for a stretch of work is the thread's
    /// processor clock's, which a machine without the counters falls back to: within a
    /// hundredth of the stretch and 20 µs, what the two readings' own calls take.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_fallback_clock_agrees_with_the_kernels_counters() {
        std::thread::spawn(|| {
            let counters = ThreadClock::new();
            if !counters.capabilities().instructions {
                // No counters on this machine: the clock is all there is.
                return;
            }
            let clock = ThreadClock {
                source: imp::Source::clock(),
                refused: false,
            };
            assert_eq!(
                clock.capabilities(),
                Capabilities {
                    cpu: true,
                    instructions: false,
                    core_kinds: false
                }
            );
            let (counted_before, clocked_before) = (counters.now().unwrap(), clock.now().unwrap());
            let mut sum = 0u64;
            for step in 0..20_000_000u64 {
                sum = std::hint::black_box(sum.wrapping_add(step));
            }
            std::hint::black_box(sum);
            let counted = counters.now().unwrap().since(counted_before).cpu;
            let clocked = clock.now().unwrap().since(clocked_before).cpu;
            assert!(clocked > 1_000_000, "the loop used {} ns", clocked);
            assert!(
                counted.abs_diff(clocked) <= clocked / 100 + 20_000,
                "{} ns by the counters, {} ns by the clock",
                counted,
                clocked
            );
        })
        .join()
        .unwrap();
    }

    #[test]
    fn usage_differences_never_go_below_zero() {
        let earlier = ThreadUsage {
            cpu: 10,
            efficiency: 4,
            instructions: 100,
        };
        let later = ThreadUsage {
            cpu: 25,
            efficiency: 4,
            instructions: 180,
        };
        assert_eq!(
            later.since(earlier),
            ThreadUsage {
                cpu: 15,
                efficiency: 0,
                instructions: 80
            }
        );
        assert_eq!(earlier.since(later), ThreadUsage::default());
        let mut total = earlier;
        total.add(later);
        assert_eq!(total.cpu, 35);
    }
}
