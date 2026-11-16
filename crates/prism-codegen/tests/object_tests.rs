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

/// The program of `source` with the library's member modules and `/prism/collections/list_of`,
/// for a source that calls `listOf`, a generic function of the library whose instances the
/// program compiles from the library file's MIR.
fn compile_with_collections(source: &str) -> Program {
    let mut listed = test_support::bundled(&["prism/collections/list_of"]);
    listed.push(("main", source));
    let files = test_support::lower_files(&listed);
    for file in &files {
        check_file(file).unwrap_or_else(|errors| panic!("not supported: {:?}", errors));
    }
    Program::compile(&files).unwrap_or_else(|error| panic!("{}", error))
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

/// What the recording visitor was called with: its context word and the share.
static VISITS: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());

unsafe extern "C" fn record_visit(context: *mut u8, reference: *mut u8) {
    VISITS
        .lock()
        .unwrap()
        .push((context as usize, reference as usize));
}

/// code-generation: "Tracing visits each share once".
#[test]
fn tracing_visits_each_share_once() {
    let _lock = prism_runtime::test_lock();
    let program = compile_with_collections(
        "import /prism/collections/list_of\n\
         struct Leaf { val name: String }\n\
         struct Node { var next: Rc<Node>?, val items: List<Rc<Leaf>>, val name: String }\n\
         fun leaf(): Rc<Leaf> = Rc(Leaf(\"l\"))\n\
         fun node(): Rc<Node> = Rc(Node(null, listOf(), \"n\"))\n\
         fun build(): Rc<Node> = Rc(Node(node(), listOf(leaf(), leaf()), \"n\"))\n",
    );
    prism_runtime::start(Vec::new(), true);
    VISITS.lock().unwrap().clear();
    let build: extern "C" fn() -> *mut u8 = function(&program, "main::build");
    let object = build();
    // The contents: `next`, a nullable share, then the list `items`.
    #[repr(C)]
    struct Node {
        next: *mut u8,
        items: prism_runtime::PrismList,
    }
    // SAFETY: `build` returned a reference to a live `Node`.
    unsafe {
        let node = &*(object as *const Node);
        assert!(!node.next.is_null());
        let descriptor = &*header(object).descriptor;
        assert_eq!(descriptor.name(), "main::Node");
        assert_eq!(descriptor.flags, 0, "a node can be part of a cycle");
        let trace = descriptor.trace.expect("a trace entry");
        let context = 0x5eed as *mut u8;
        trace(object, record_visit, context);
        let visits = VISITS.lock().unwrap().clone();
        // The share in `next`, then the two elements of `items` in order, each once, with the
        // context the entry was given.
        assert_eq!(visits.len(), 3, "{:x?}", visits);
        assert!(visits.iter().all(|(context, _)| *context == 0x5eed));
        assert_eq!(visits[0].1, node.next as usize);
        assert_eq!(node.items.size, 2);
        let elements = std::slice::from_raw_parts(node.items.pointer as *const usize, 2);
        assert_eq!([visits[1].1, visits[2].1], [elements[0], elements[1]]);
        assert_ne!(elements[0], elements[1]);
        // The trace entered no object: the inner node's own list is empty, and a leaf holds
        // nothing; each visited reference is an object with its own descriptor.
        assert_eq!(
            (*header(visits[0].1 as *mut u8).descriptor).name(),
            "main::Node"
        );
        assert_eq!(
            (*header(visits[1].1 as *mut u8).descriptor).name(),
            "main::Leaf"
        );
        assert!((*header(visits[1].1 as *mut u8).descriptor).trace.is_none());
        // Tracing took no reference.
        assert_eq!(header(object).count, 65536);
        assert_eq!(header(node.next).count, 65536);
        prism_rt_object_release(object);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// A value with more lists of shares than one trace function loops over in place: the lists
/// beyond are traced through the list type's own trace glue, and every share is still visited
/// once, in the order of the fields and of the elements (D8 of `object-headers`).
#[test]
fn tracing_a_value_with_many_lists() {
    let _lock = prism_runtime::test_lock();
    let fields: Vec<String> = (0..11)
        .map(|i| format!("val l{i}: List<Rc<Leaf>>"))
        .collect();
    let values: Vec<String> = (0..11)
        .map(|i| format!("listOf(Rc(Leaf({i})), Rc(Leaf({})))", 100 + i))
        .collect();
    let program = compile_with_collections(&format!(
        "import /prism/collections/list_of\n\
         struct Leaf {{ val id: Int }}\n\
         struct Wide {{ {} }}\n\
         fun build(): Rc<Wide> = Rc(Wide({}))\n",
        fields.join(", "),
        values.join(", ")
    ));
    prism_runtime::start(Vec::new(), true);
    VISITS.lock().unwrap().clear();
    let build: extern "C" fn() -> *mut u8 = function(&program, "main::build");
    let object = build();
    // SAFETY: `build` returned a reference to a live `Wide`, eleven lists of two leaves.
    unsafe {
        let trace = (*header(object).descriptor).trace.expect("a trace entry");
        trace(object, record_visit, std::ptr::null_mut());
        let visits = VISITS.lock().unwrap().clone();
        let ids: Vec<i32> = visits
            .iter()
            .map(|(_, leaf)| *(*leaf as *const i32))
            .collect();
        let expected: Vec<i32> = (0..11).flat_map(|i| [i, 100 + i]).collect();
        assert_eq!(ids, expected);
        prism_rt_object_release(object);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}
