//! The library's side of loading (D16 of `rust-packages`): the runtime table it keeps, its
//! initialization entry, and the panic hook that keeps Rust's report of a caught panic quiet.

use prism_object::foreign::{LibraryInfo, RECORD_VERSION};
use prism_object::{RuntimeTable, OBJECT_LAYOUT_VERSION, RUNTIME_TABLE_VERSION};
use std::cell::Cell;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Once;

/// The table the runtime gave at load; null before.
static TABLE: AtomicPtr<RuntimeTable> = AtomicPtr::new(std::ptr::null_mut());

thread_local! {
    /// How many shims run on this thread: a panic inside one is caught and reported by Prism,
    /// so Rust's hook writes nothing for it.
    static IN_SHIM: Cell<u32> = const { Cell::new(0) };
}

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

/// Marks the calling thread as running a shim while `body` runs.
pub(crate) fn in_shim<R>(body: impl FnOnce() -> R) -> R {
    struct Leave;
    impl Drop for Leave {
        fn drop(&mut self) {
            IN_SHIM.with(|depth| depth.set(depth.get() - 1));
        }
    }
    IN_SHIM.with(|depth| depth.set(depth.get() + 1));
    let _leave = Leave;
    body()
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
            if IN_SHIM.with(Cell::get) == 0 {
                previous(panic);
            }
        }));
    });
}
