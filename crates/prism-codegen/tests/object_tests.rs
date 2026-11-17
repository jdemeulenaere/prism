//! Tests of objects made by compiled code (`object-headers`): the header generated code and
//! the runtime agree on, read from Rust on real source compiled through the front end. They
//! run compiled functions and read the allocation check, which is process-wide, so they run in
//! a process of their own, one at a time.

#[path = "../src/test_support.rs"]
#[allow(dead_code)]
mod test_support;

use prism_codegen::{check_file, Program};
use prism_runtime::{allocation_statistics, prism_rt_object_release, ObjectHeader, TypeDescriptor};
use test_support::lower_source;

fn compile(source: &str) -> Program {
    let file = lower_source(source);
    check_file(&file).unwrap_or_else(|errors| panic!("not supported: {:?}", errors));
    Program::compile(&[file]).unwrap_or_else(|error| panic!("{}", error))
}

/// The compiled function `symbol` of `program`, as a function pointer of type `F`.
fn function<F: Copy>(program: &Program, symbol: &str) -> F {
    // SAFETY: the slot lives as long as the program's table.
    let address =
        unsafe { (*program.table().slot(symbol)).load(std::sync::atomic::Ordering::Acquire) };
    assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<usize>());
    // Generated code called directly runs while this thread holds the program role (D23 of
    // `error-unwinding`).
    prism_runtime::unwind::hold_role_on_this_thread();
    // SAFETY: the tests name each function with the type of its signature.
    unsafe { std::mem::transmute_copy(&address) }
}

/// The header of the object `reference` refers to.
unsafe fn header(reference: *mut u8) -> &'static ObjectHeader {
    &*ObjectHeader::of(reference)
}

/// code-generation: "The header of a new object".
#[test]
fn the_header_of_a_new_object() {
    let _lock = prism_runtime::test_lock();
    let program = compile("fun make(): Rc<Int> = Rc(7)\n");
    prism_runtime::start(Vec::new(), true);
    let make: extern "C" fn() -> *mut u8 = function(&program, "main::make");
    let object = make();
    assert_eq!(object as usize % 16, 0, "a reference is a multiple of 16");
    assert!(!object.is_null());
    // SAFETY: `make` returned a reference to a live object, whose contents are an `Int`.
    unsafe {
        assert_eq!(*(object as *const i32), 7);
        let header = header(object);
        assert_eq!(header.count, 65536);
        let descriptor: &TypeDescriptor = &*header.descriptor;
        assert_eq!(descriptor.name(), "Int");
        assert_eq!(descriptor.size, 4);
        assert_eq!(descriptor.alignment, 4);
        // An `Int` needs no drop and holds nothing to trace.
        assert!(descriptor.drop.is_none());
        assert!(descriptor.trace.is_none());
        assert_eq!(descriptor.flags, prism_runtime::NO_CYCLE_FLAG);
        // The allocation is the header and the contents.
        let statistics = allocation_statistics();
        assert_eq!(
            (statistics.live_allocations, statistics.live_bytes),
            (1, 20)
        );
        prism_rt_object_release(object);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// code-generation: "Sharing sets no flag".
#[test]
fn sharing_sets_no_flag() {
    let _lock = prism_runtime::test_lock();
    let program =
        compile("fun make(): Rc<Int> = Rc(7)\nfun both(a: &Rc<Int>): Rc<Int> = a.clone()\n");
    prism_runtime::start(Vec::new(), true);
    let make: extern "C" fn() -> *mut u8 = function(&program, "main::make");
    let both: extern "C" fn(*const *mut u8) -> *mut u8 = function(&program, "main::both");
    let object = make();
    let second = both(&object);
    assert_eq!(second, object, "a share of the same object");
    // SAFETY: both references are live until they are released.
    unsafe {
        // A count of two and no flag.
        assert_eq!(header(object).count, 131072);
        prism_rt_object_release(second);
        assert_eq!(header(object).count, 65536);
        prism_rt_object_release(object);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// A share of a zero-sized value is an object too: a header and one byte of contents, at an
/// address that is a multiple of 16, released like any other.
#[test]
fn a_share_of_a_zero_sized_value() {
    let _lock = prism_runtime::test_lock();
    let program = compile("struct Empty {}\nfun make(): Rc<Empty> = Rc(Empty())\n");
    prism_runtime::start(Vec::new(), true);
    let make: extern "C" fn() -> *mut u8 = function(&program, "main::make");
    let object = make();
    assert_eq!(object as usize % 16, 0);
    // SAFETY: `make` returned a reference to a live object.
    unsafe {
        let header = header(object);
        assert_eq!(header.count, 65536);
        assert_eq!((*header.descriptor).name(), "main::Empty");
        assert_eq!((*header.descriptor).size, 1);
        assert_eq!(allocation_statistics().live_bytes, 17);
        prism_rt_object_release(object);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}
