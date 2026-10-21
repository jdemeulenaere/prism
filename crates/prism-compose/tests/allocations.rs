//! compose: "A steady-state pass allocates nothing" (D16 of `compose-runtime`), "Steady-state
//! reads allocate nothing" (D9 of `state-handles`) and "Rebuilding equal handlers allocates
//! nothing" (D5 of `shareable-handlers`). A counting
//! global allocator counts the allocations and frees of this thread while a composition of
//! 1,000 restart groups, each holding a word slot, runs passes that recompose the root, with
//! every child skipping, and one invalid leaf scope. Its content and restart functions have
//! static descriptors and inline environments, as escaping closures over one `Int` have, so
//! only the runtime's own allocations are counted.

use prism_compose::test_support::{
    descriptor, framed_pair, inline_function, inline_word, kept_lambda_descriptor, pair_descriptor,
    slot_type,
};
use prism_compose::{invalidate, Composer, Composition, GroupKind, Handle, NodeTree, States};
use prism_runtime::Descriptor;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static EVENTS: Cell<u64> = const { Cell::new(0) };
    static CHILD: Cell<Option<&'static Descriptor>> = const { Cell::new(None) };
    static LEAF: Cell<u64> = const { Cell::new(0) };
    static READER: Cell<Option<&'static Descriptor>> = const { Cell::new(None) };
    static STATE: Cell<(u64, usize)> = const { Cell::new((0, 0)) };
    static HOLDER: Cell<Option<&'static Descriptor>> = const { Cell::new(None) };
    static PAIR: Cell<Option<&'static Descriptor>> = const { Cell::new(None) };
    static KEEPER: Cell<Option<&'static Descriptor>> = const { Cell::new(None) };
    static LAMBDA: Cell<Option<&'static Descriptor>> = const { Cell::new(None) };
    static LAMBDA_TYPE: Cell<usize> = const { Cell::new(0) };
    static CAPTURED: Cell<i64> = const { Cell::new(0) };
}

fn count() {
    let _ = COUNTING.try_with(|counting| {
        if counting.get() {
            let _ = EVENTS.try_with(|events| events.set(events.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        count();
        System.dealloc(pointer, layout)
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        System.realloc(pointer, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const CHILDREN: u64 = 1000;

/// One child: a restart group holding a word slot, skipping when it may.
fn child(k: Composer, index: u64) {
    k.start_group(GroupKind::Restart, 1, 0).unwrap();
    if index == CHILDREN - 1 {
        LEAF.with(|leaf| leaf.set(k.current_scope().unwrap().word()));
    }
    if k.skipping().unwrap() {
        k.skip_to_group_end().unwrap();
    } else if !k.has_word(0).unwrap() {
        k.set_word(0, index as i64).unwrap();
    } else {
        k.word().unwrap();
    }
    let restart = inline_function(CHILD.with(Cell::get).unwrap(), index);
    k.end_restart_group(restart).unwrap();
}

unsafe extern "C" fn child_code(environment: *mut u8, composer: u64) {
    child(Composer(composer), inline_word(environment));
}

unsafe extern "C" fn root_code(_: *mut u8, composer: u64) {
    for index in 0..CHILDREN {
        child(Composer(composer), index);
    }
}

#[test]
fn a_steady_state_pass_allocates_nothing() {
    CHILD.with(|child| child.set(Some(descriptor(child_code))));
    let root = descriptor(root_code);
    let composition =
        Composition::start(Box::new(NodeTree::new()), inline_function(root, 0)).unwrap();
    let root_scope = Composition::root_scope(composition).unwrap();
    let leaf = Handle(LEAF.with(Cell::get));
    let mut counts = Vec::with_capacity(100);
    for _ in 0..100 {
        EVENTS.with(|events| events.set(0));
        COUNTING.with(|counting| counting.set(true));
        invalidate(root_scope);
        invalidate(leaf);
        let ran = Composition::recompose(composition).unwrap();
        COUNTING.with(|counting| counting.set(false));
        assert!(ran);
        counts.push(EVENTS.with(Cell::get));
    }
    assert!(
        counts[2..].iter().all(|count| *count == 0),
        "allocations and frees per pass: {:?}",
        counts
    );
    // The allocator does count this thread's allocations.
    EVENTS.with(|events| events.set(0));
    COUNTING.with(|counting| counting.set(true));
    drop(std::hint::black_box(Box::new(1)));
    COUNTING.with(|counting| counting.set(false));
    assert_eq!(EVENTS.with(Cell::get), 2);
    Composition::dispose(composition).unwrap();
}

/// One reader: a restart group that reads the state each time it is composed.
fn reader(k: Composer, index: u64) {
    k.start_group(GroupKind::Restart, 2, 0).unwrap();
    let (handle, record) = STATE.with(Cell::get);
    let record = record as *const prism_compose::SlotType;
    let value = States::read(Handle(handle), record).unwrap();
    std::hint::black_box(unsafe { *(value as *const i64) });
    let restart = inline_function(READER.with(Cell::get).unwrap(), index);
    k.end_restart_group(restart).unwrap();
}

unsafe extern "C" fn reader_code(environment: *mut u8, composer: u64) {
    reader(Composer(composer), inline_word(environment));
}

unsafe extern "C" fn readers_code(_: *mut u8, composer: u64) {
    for index in 0..CHILDREN {
        reader(Composer(composer), index);
    }
}

/// compose: "Steady-state reads allocate nothing": 1,000 restart scopes that each read one
/// state are recomposed 100 times without a write; once each scope is registered, a read
/// allocates nothing.
#[test]
fn steady_state_reads_allocate_nothing() {
    READER.with(|reader| reader.set(Some(descriptor(reader_code))));
    let record = slot_type::<i64>("Int");
    let mut value = 7i64;
    let handle = unsafe { States::create(record, (&mut value as *mut i64).cast()) }.unwrap();
    STATE.with(|state| state.set((handle.word(), record as *const _ as usize)));
    let root = descriptor(readers_code);
    let composition =
        Composition::start(Box::new(NodeTree::new()), inline_function(root, 0)).unwrap();
    let root_scope = Composition::root_scope(composition).unwrap();
    let mut counts = Vec::with_capacity(100);
    for _ in 0..100 {
        EVENTS.with(|events| events.set(0));
        COUNTING.with(|counting| counting.set(true));
        invalidate(root_scope);
        let ran = Composition::recompose(composition).unwrap();
        COUNTING.with(|counting| counting.set(false));
        assert!(ran);
        counts.push(EVENTS.with(Cell::get));
    }
    assert!(
        counts[2..].iter().all(|count| *count == 0),
        "allocations and frees per pass: {:?}",
        counts
    );
    Composition::dispose(composition).unwrap();
    States::retire(handle);
}

/// One handler holder: a restart group that registers a handler whose environment, two `Copy`
/// words, is built in the frame, as generated code registers a keepable closure (D12 of
/// `shareable-handlers`).
fn holder(k: Composer, index: u64) {
    k.start_group(GroupKind::Restart, 3, 0).unwrap();
    let environment = [index, index + 1];
    let function = framed_pair(PAIR.with(Cell::get).unwrap(), &environment);
    let handle = unsafe { prism_compose::handlers::register(function, true) };
    std::hint::black_box(handle);
    let restart = inline_function(HOLDER.with(Cell::get).unwrap(), index);
    k.end_restart_group(restart).unwrap();
}

unsafe extern "C" fn holder_code(environment: *mut u8, composer: u64) {
    holder(Composer(composer), inline_word(environment));
}

unsafe extern "C" fn holders_code(_: *mut u8, composer: u64) {
    for index in 0..CHILDREN {
        holder(Composer(composer), index);
    }
}

unsafe extern "C" fn pair_code(_: *mut u8, _: u64) {}

/// compose: "Rebuilding equal handlers allocates nothing" (D5 and D12 of `shareable-handlers`):
/// 1,000 restart groups each register a handler capturing two `Copy` words, then 100 passes
/// recompose the root, every handler rebuilt equal to its position's: each keeps its handle,
/// and nothing is allocated or freed.
#[test]
fn rebuilding_equal_handlers_allocates_nothing() {
    HOLDER.with(|holder| holder.set(Some(descriptor(holder_code))));
    PAIR.with(|pair| pair.set(Some(pair_descriptor(pair_code))));
    let root = descriptor(holders_code);
    let composition =
        Composition::start(Box::new(NodeTree::new()), inline_function(root, 0)).unwrap();
    let root_scope = Composition::root_scope(composition).unwrap();
    let live = prism_compose::handlers::live_count();
    assert_eq!(live, CHILDREN as usize);
    let mut counts = Vec::with_capacity(100);
    for _ in 0..100 {
        EVENTS.with(|events| events.set(0));
        COUNTING.with(|counting| counting.set(true));
        invalidate(root_scope);
        let ran = Composition::recompose(composition).unwrap();
        COUNTING.with(|counting| counting.set(false));
        assert!(ran);
        counts.push(EVENTS.with(Cell::get));
    }
    assert_eq!(prism_compose::handlers::live_count(), live);
    assert!(
        counts[2..].iter().all(|count| *count == 0),
        "allocations and frees per pass: {:?}",
        counts
    );
    Composition::dispose(composition).unwrap();
    assert_eq!(prism_compose::handlers::live_count(), 0);
}

/// One lambda keeper: a restart group that keeps a lambda whose environment, two pointers at a
/// value and a version, is built in the frame, as a composable keeps a borrowing lambda given
/// to a plain function parameter (D4 of `comparable-borrowing-lambdas`).
fn keeper(k: Composer, index: u64) {
    k.start_group(GroupKind::Restart, 4, 0).unwrap();
    let (value, version) = (CAPTURED.with(Cell::get) + index as i64, 2i64);
    let environment = [&value as *const i64, &version as *const i64];
    let function = prism_runtime::FunctionValue {
        descriptor: LAMBDA.with(Cell::get).unwrap(),
        environment: environment.as_ptr() as *mut u8,
    };
    let function_type = LAMBDA_TYPE.with(Cell::get) as *const prism_compose::SlotType;
    let bits = unsafe { k.keep_lambda(function_type, &function, 0) }.unwrap();
    std::hint::black_box(bits);
    let restart = inline_function(KEEPER.with(Cell::get).unwrap(), index);
    k.end_restart_group(restart).unwrap();
}

unsafe extern "C" fn keeper_code(environment: *mut u8, composer: u64) {
    keeper(Composer(composer), inline_word(environment));
}

unsafe extern "C" fn keepers_code(_: *mut u8, composer: u64) {
    for index in 0..CHILDREN {
        keeper(Composer(composer), index);
    }
}

unsafe extern "C" fn lambda_code(_: *mut u8, _: u64) {}

/// compose: "Kept lambdas in steady state" (D4 of `comparable-borrowing-lambdas`): 1,000
/// restart groups each keep a lambda; 100 passes give each the same lambda, then 100 give each
/// a lambda of the same closure with another capture, which is kept in place: neither series
/// allocates or frees after its first passes.
#[test]
fn kept_lambdas_allocate_nothing_in_steady_state() {
    KEEPER.with(|keeper| keeper.set(Some(descriptor(keeper_code))));
    LAMBDA.with(|lambda| lambda.set(Some(kept_lambda_descriptor(lambda_code))));
    let function_type = slot_type::<[u64; 2]>("() -> Int");
    LAMBDA_TYPE.with(|ty| ty.set(function_type as *const _ as usize));
    let root = descriptor(keepers_code);
    let composition =
        Composition::start(Box::new(NodeTree::new()), inline_function(root, 0)).unwrap();
    let root_scope = Composition::root_scope(composition).unwrap();
    for changing in [false, true] {
        let mut counts = Vec::with_capacity(100);
        for pass in 0..100 {
            if changing {
                CAPTURED.with(|captured| captured.set(pass + 1));
            }
            EVENTS.with(|events| events.set(0));
            COUNTING.with(|counting| counting.set(true));
            invalidate(root_scope);
            let ran = Composition::recompose(composition).unwrap();
            COUNTING.with(|counting| counting.set(false));
            assert!(ran);
            counts.push(EVENTS.with(Cell::get));
        }
        assert!(
            counts[2..].iter().all(|count| *count == 0),
            "allocations and frees per pass, captures changing: {}: {:?}",
            changing,
            counts
        );
    }
    Composition::dispose(composition).unwrap();
}
