//! The library's side of loading (D16 of `rust-packages`): the runtime table it keeps, its
//! initialization entry, and the panic hook that keeps Rust's report of a caught panic quiet.

use prism_object::foreign::{LibraryInfo, RECORD_VERSION};
use prism_object::{RuntimeTable, OBJECT_LAYOUT_VERSION, RUNTIME_TABLE_VERSION};
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::Once;

/// The table the runtime gave at load; null before.
static TABLE: AtomicPtr<RuntimeTable> = AtomicPtr::new(std::ptr::null_mut());

/// How many shims run: a panic inside one is caught and reported by Prism, so Rust's hook
/// writes nothing for it. A process-wide count rather than a thread-local one, which costs a
/// call of the platform's thread-local lookup twice per foreign call on macOS: generated code
/// runs on one thread at a time (the program role), so the count is that thread's, and only a
/// panic on another thread of the library during a call loses Rust's report.
static IN_SHIM: AtomicU32 = AtomicU32::new(0);

/// The runtime table, which every shim reaches the runtime through.
///
/// A shim runs only after the runtime called [`prism_library_init`], which is what loading a
/// library means; called earlier, this panics, and the shim reports the panic as any other.
pub(crate) fn table() -> &'static RuntimeTable {
    let table = TABLE.load(Ordering::Acquire);
    assert!(
        !table.is_null(),
        "the Prism runtime has not initialized this library"
    );
    // SAFETY: the pointer is the runtime's table, a static of the process that loaded this
    // library, written once by `prism_library_init` and never freed.
    unsafe { &*table }
}

/// Counts a shim as running while `body` runs, which catches every panic of the call, so the
/// count is always given back.
#[inline(always)]
pub(crate) fn in_shim<R>(body: impl FnOnce() -> R) -> R {
    IN_SHIM.fetch_add(1, Ordering::Relaxed);
    let value = body();
    IN_SHIM.fetch_sub(1, Ordering::Relaxed);
    value
}

/// The library's initialization entry, which the runtime calls once after loading it: writes
/// what the library was built against through `info`, and keeps `table` when it is compatible.
///
/// # Safety
///
/// `table` must be null or point at a runtime table valid for the rest of the process, and
/// `info` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prism_library_init(
    table: *const RuntimeTable,
    info: *mut LibraryInfo,
) -> bool {
    let built = LibraryInfo {
        table_version: RUNTIME_TABLE_VERSION,
        object_layout: OBJECT_LAYOUT_VERSION,
        record_version: u32::from(RECORD_VERSION),
        unwinds: u32::from(cfg!(panic = "unwind")),
    };
    if !info.is_null() {
        // SAFETY: the caller gives a writable `LibraryInfo` or null.
        unsafe { info.write(built) };
    }
    if table.is_null() {
        return false;
    }
    // SAFETY: the caller gives a valid table or null.
    let compatible = unsafe { &*table }.is_compatible(RUNTIME_TABLE_VERSION, OBJECT_LAYOUT_VERSION);
    if compatible {
        TABLE.store(table.cast_mut(), Ordering::Release);
        install_quiet_hook();
    }
    compatible
}

/// Keeps Rust's panic report quiet for the panics shims catch, which Prism reports itself, and
/// leaves every other panic of the library to the hook it had.
fn install_quiet_hook() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            if IN_SHIM.load(Ordering::Relaxed) == 0 {
                previous(panic);
            }
        }));
    });
}
