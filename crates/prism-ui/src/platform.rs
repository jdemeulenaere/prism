//! What the frame loop asks of the operating system, declared here because the crate depends
//! on the runtimes only ([`crate`]): the scheduling class of the thread that runs an app.
//!
//! While `runApp` runs, its thread is the app's UI thread, and asks for the class the platform
//! gives the threads a person waits on ([`user_interactive`]). On macOS that is the
//! user-interactive quality-of-service class, which the main thread of a window already has.
//!
//! What it buys was measured on an M4 Pro (2026-11-15) with the 1,000-item todo app in a
//! window, toggles 100 ms apart, while other processes kept the machine busy (load average 8
//! to 14): with the default class 43 of 201 frames ran partly or wholly on an efficiency
//! core, and none of 200 with this class; the frames' 99th percentile went from 2.4 to 4.2 ms
//! down to 0.9 to 1.1 ms. It changes nothing on an idle machine, where macOS runs four frames
//! in five on an efficiency core whatever the class, nor in a headless run. Other platforms
//! have no such class a process may ask for without a privilege, and the request does nothing
//! there.

/// The scheduling class of the current thread, as the platform numbers it: macOS's
/// quality-of-service class (`0x21` user-interactive, `0x15` default), 0 elsewhere.
pub fn scheduling_class() -> u32 {
    imp::class().0
}

/// The class [`user_interactive`] asks for, as [`scheduling_class`] reads it: 0 where the
/// platform has none.
pub const USER_INTERACTIVE: u32 = imp::USER_INTERACTIVE;

/// Gives the current thread its previous scheduling class back when dropped.
#[derive(Debug)]
pub struct UserInteractive {
    previous: Option<(u32, i32)>,
}

/// Asks the platform to schedule the current thread as one a person waits on, until the guard
/// is dropped. It costs two system calls, and nothing where the platform has no such class.
pub fn user_interactive() -> UserInteractive {
    let previous = imp::class();
    UserInteractive {
        previous: imp::set(imp::USER_INTERACTIVE, 0).then_some(previous),
    }
}

impl Drop for UserInteractive {
    fn drop(&mut self) {
        if let Some((class, relative)) = self.previous {
            imp::set(class, relative);
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_int, c_void};

    pub const USER_INTERACTIVE: u32 = 0x21;
    const DEFAULT: u32 = 0x15;
    const UNSPECIFIED: u32 = 0;

    extern "C" {
        fn pthread_self() -> *mut c_void;
        fn pthread_get_qos_class_np(
            thread: *mut c_void,
            class: *mut u32,
            relative_priority: *mut c_int,
        ) -> c_int;
        fn pthread_set_qos_class_self_np(class: u32, relative_priority: c_int) -> c_int;
    }

    /// The current thread's class and its priority within the class.
    pub fn class() -> (u32, i32) {
        let mut class = UNSPECIFIED;
        let mut relative = 0;
        // SAFETY: both pointers are to locals, and the thread is the calling one.
        unsafe { pthread_get_qos_class_np(pthread_self(), &mut class, &mut relative) };
        (class, relative)
    }

    /// Sets the current thread's class, and gives whether the platform took it. A thread that
    /// had no class cannot be given none again: it gets the default one, which schedules the
    /// same.
    pub fn set(class: u32, relative: i32) -> bool {
        let class = if class == UNSPECIFIED { DEFAULT } else { class };
        // SAFETY: the call changes the calling thread's scheduling only.
        unsafe { pthread_set_qos_class_self_np(class, relative) == 0 }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub const USER_INTERACTIVE: u32 = 0;

    pub fn class() -> (u32, i32) {
        (0, 0)
    }

    pub fn set(_class: u32, _relative: i32) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The guard asks for the class and gives the previous one back, on a thread of its own so
    /// that the test thread keeps its class whatever happens.
    #[test]
    fn the_guard_sets_the_class_and_gives_the_previous_one_back() {
        std::thread::spawn(|| {
            let before = scheduling_class();
            {
                let _class = user_interactive();
                assert_eq!(scheduling_class(), USER_INTERACTIVE);
                // Nested, as an app started from a handler of another would be refused before
                // it asks: the inner guard gives the outer's class back.
                {
                    let _inner = user_interactive();
                    assert_eq!(scheduling_class(), USER_INTERACTIVE);
                }
                assert_eq!(scheduling_class(), USER_INTERACTIVE);
            }
            if cfg!(target_os = "macos") {
                assert_ne!(
                    before, USER_INTERACTIVE,
                    "a new thread has the default class"
                );
            }
            let after = scheduling_class();
            assert!(
                after == before || (before == 0 && after == 0x15),
                "{:#x} after, {:#x} before",
                after,
                before
            );
        })
        .join()
        .unwrap();
    }

    /// ui: "Only the app's thread gets the class". A thread started by one that has the class
    /// has a new thread's class, not its starter's: what an app's thread starts while it runs
    /// is not scheduled as the thread a person waits on.
    #[test]
    fn a_thread_started_by_a_user_interactive_one_has_a_new_threads_class() {
        std::thread::spawn(|| {
            let new_thread = scheduling_class();
            let _class = user_interactive();
            assert_eq!(scheduling_class(), USER_INTERACTIVE);
            let started = std::thread::spawn(scheduling_class).join().unwrap();
            assert_eq!(started, new_thread);
            if cfg!(target_os = "macos") {
                assert_ne!(started, USER_INTERACTIVE);
            }
        })
        .join()
        .unwrap();
    }
}
