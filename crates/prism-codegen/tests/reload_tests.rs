//! Tests of reloading a running program (`hot-reload`): slots repointed or split by contract,
//! and reloads applied through the stack-limit interrupt or at a frame loop's reload points, on
//! real source compiled through the front end. They run programs and request reloads, which
//! change the runtime's process-wide stack limit, so they run in a process of their own, one at a
//! time.

#[path = "../src/test_support.rs"]
#[allow(dead_code)]
mod test_support;

use prism_codegen::{check_file, Program, SlotChange};
use prism_mir::MirFile;
use prism_runtime::reload::{self, AppliedReload, PendingReload};
use prism_typed_tree::DeclarationPath;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;
use test_support::lower_source;

fn lowered(source: &str) -> MirFile {
    let file = lower_source(source);
    check_file(&file).unwrap_or_else(|errors| panic!("not supported: {:?}", errors));
    file
}

fn compile(source: &str) -> Program {
    Program::compile(&[lowered(source)]).unwrap_or_else(|error| panic!("{}", error))
}

/// The address of the slot `symbol` is mapped to in `program`.
fn slot_address(program: &Program, symbol: &str) -> usize {
    program.table().slot(symbol) as usize
}

/// Requests the reload of `file` into `program`, whose writes `then` follows on the program
/// thread, and returns the symbols whose slots it splits.
fn request_reload(
    program: &mut Program,
    file: &MirFile,
    then: impl FnOnce() + Send + 'static,
) -> Vec<String> {
    let mut linker = program.live().linker().expect("a linker");
    linker.add_file(file).expect("the reload compiles");
    let prepared = linker.prepare().expect("the reload is prepared");
    let splits = prepared
        .splits
        .iter()
        .map(|(symbol, _)| symbol.clone())
        .collect();
    let writes = program.live_mut().hold(prepared);
    let units = vec![file.module.clone()];
    reload::request(PendingReload::new(move || {
        writes.apply();
        then();
        AppliedReload {
            units,
            ..AppliedReload::default()
        }
    }));
    splits
}

/// code-generation: "A repointed slot keeps its address".
#[test]
fn a_repointed_slot_keeps_its_address() {
    let _lock = prism_runtime::test_lock();
    // Generated code is called directly on this thread (D23 of `error-unwinding`).
    let _role = prism_runtime::unwind::take_role();
    let mut program = compile("fun value(): Int = 1\nfun main() { println(value()) }\n");
    let slot = slot_address(&program, "main::value");
    let before = program.function_address("main::value").unwrap();
    let file = lowered("fun value(): Int = 2\nfun main() { println(value()) }\n");
    let splits = request_reload(&mut program, &file, || {});
    assert!(splits.is_empty());
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    assert_eq!(slot_address(&program, "main::value"), slot);
    let after = program.function_address("main::value").unwrap();
    assert_ne!(after, before, "the slot holds the reload's code");
    // SAFETY: `main::value` takes nothing and returns an `Int`.
    let value: extern "C" fn() -> i64 = unsafe { std::mem::transmute(after) };
    assert_eq!(value(), 2);
    assert_eq!(program.live().module_count(), 2);
    prism_runtime::clear_stack_limit();
}

/// A different contract gets a new slot, which later loads resolve to, while the old slot keeps
/// the old code for the code finalized before (D5 of `hot-reload`).
#[test]
fn a_different_contract_gets_a_new_slot() {
    let _lock = prism_runtime::test_lock();
    // Generated code is called directly on this thread (D23 of `error-unwinding`).
    let _role = prism_runtime::unwind::take_role();
    let mut program = compile("fun step(i: Int): Int = i\nfun main() { println(step(1)) }\n");
    let old_slot = slot_address(&program, "main::step");
    let old_code = program.function_address("main::step").unwrap();
    let (_, change) = program.table().slot_for("main::step", None);
    assert_eq!(
        change,
        SlotChange::Repointed,
        "code without a contract fits any"
    );
    let file =
        lowered("fun step(i: Int, k: Int): Int = i * k\nfun main() { println(step(1, 10)) }\n");
    let splits = request_reload(&mut program, &file, || {});
    assert_eq!(splits, ["main::step"]);
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    let new_slot = slot_address(&program, "main::step");
    assert_ne!(new_slot, old_slot);
    // SAFETY: the old slot lives as long as the table.
    let kept = unsafe { (*(old_slot as *const AtomicUsize)).load(Ordering::Acquire) };
    assert_eq!(kept, old_code as usize, "the old slot keeps its code");
    // SAFETY: the new `main::step` takes two `Int`s and returns one.
    let step: extern "C" fn(i64, i64) -> i64 =
        unsafe { std::mem::transmute(program.function_address("main::step").unwrap()) };
    assert_eq!(step(3, 10), 30);
    prism_runtime::clear_stack_limit();
}

/// code-generation: "An interrupt does not end the program".
#[test]
fn an_interrupt_does_not_end_the_program() {
    let _lock = prism_runtime::test_lock();
    let source =
        "fun value(): Int = 1\nfun main() { var n = 0; while (value() == 1) { n += 1 } }\n";
    let mut program = compile(source);
    let (sender, receiver) = mpsc::channel();
    let main = DeclarationPath::new("main", "main");
    let running = program
        .start(&main, Vec::new(), false, move |status, _| {
            let _ = sender.send(status);
        })
        .expect("the program starts");
    std::thread::sleep(Duration::from_millis(20));
    let file = lowered(&source.replace("Int = 1", "Int = 2"));
    request_reload(&mut program, &file, || {});
    let status = receiver
        .recv_timeout(Duration::from_secs(20))
        .expect("main returns once the reload is applied");
    assert_eq!(status, 0);
    assert_eq!(running.join().unwrap(), 0);
    assert!(reload::withdraw().is_none(), "the reload was applied");
    program.live_mut().settle(true);
}

static TICKS: Mutex<Vec<i64>> = Mutex::new(Vec::new());
static APPLIED: Mutex<Vec<Vec<String>>> = Mutex::new(Vec::new());
type Handshake = (mpsc::Sender<()>, mpsc::Receiver<()>);
static FIRST_TICK: Mutex<Option<Handshake>> = Mutex::new(None);

/// The test's frame loop's reload point, which the program calls between iterations.
/// Returns the error word, zero, as every function in a slot does (D2 of `error-returns`).
extern "C" fn test_frame() -> u64 {
    if let Some(applied) = reload::reload_point() {
        APPLIED.lock().unwrap().push(applied.units);
    }
    0
}

/// Records what an iteration computed; on the first, lets the test request a reload while the
/// iteration runs.
extern "C" fn test_tick(value: i64) -> u64 {
    let first = {
        let mut ticks = TICKS.lock().unwrap();
        ticks.push(value);
        ticks.len() == 1
    };
    if first {
        if let Some((started, requested)) = FIRST_TICK.lock().unwrap().as_ref() {
            started.send(()).unwrap();
            requested.recv().unwrap();
        }
    }
    0
}

fn wake() {}

/// Points the slots of `main::frame` and `main::tick` of `table` at the test's functions.
fn install_hooks(table: &prism_codegen::FunctionTable) {
    table.set(
        "main::frame",
        test_frame as extern "C" fn() -> u64 as *const u8,
    );
    table.set(
        "main::tick",
        test_tick as extern "C" fn(i64) -> u64 as *const u8,
    );
}

/// hot-reload: "A deferred reload is applied at the reload point".
#[test]
fn a_deferred_reload_is_applied_at_the_reload_point() {
    let _lock = prism_runtime::test_lock();
    let source = "fun frame() {}\nfun tick(v: Int) {}\nfun value(): Int = 1\n\
                  fun main() { var i = 0; while (i < 3) { frame(); tick(value()); i += 1 } }\n";
    let mut program = compile(source);
    install_hooks(program.table());
    TICKS.lock().unwrap().clear();
    APPLIED.lock().unwrap().clear();
    let (started_sender, started) = mpsc::channel();
    let (requested, requested_receiver) = mpsc::channel();
    *FIRST_TICK.lock().unwrap() = Some((started_sender, requested_receiver));
    reload::defer_to_reload_points(wake);
    let (sender, receiver) = mpsc::channel();
    let main = DeclarationPath::new("main", "main");
    let running = program
        .start(&main, Vec::new(), false, move |status, _| {
            let _ = sender.send(status);
        })
        .expect("the program starts");
    started
        .recv_timeout(Duration::from_secs(20))
        .expect("the first iteration runs");
    let file = lowered(&source.replace("Int = 1", "Int = 2"));
    let table = std::sync::Arc::clone(program.live().table());
    // The reload defines the Prism `frame` and `tick` again; the test's own stay in their slots.
    request_reload(&mut program, &file, move || install_hooks(&table));
    requested.send(()).unwrap();
    let status = receiver
        .recv_timeout(Duration::from_secs(20))
        .expect("main returns");
    assert_eq!(status, 0);
    running.join().unwrap();
    reload::apply_at_next_call();
    *FIRST_TICK.lock().unwrap() = None;
    program.live_mut().settle(true);
    // The first iteration finished on the old code; the reload point before the second applied
    // the reload and reported its module.
    assert_eq!(*TICKS.lock().unwrap(), [1, 2, 2]);
    assert_eq!(*APPLIED.lock().unwrap(), [vec!["main".to_string()]]);
}

/// The test's `leave`: the frame loop stops deferring reloads, as `runApp` does when it
/// returns.
extern "C" fn test_leave() -> u64 {
    reload::apply_at_next_call();
    0
}

/// Points the slots of `main::leave` and `main::tick` of `table` at the test's functions.
fn install_leave_hooks(table: &prism_codegen::FunctionTable) {
    table.set(
        "main::leave",
        test_leave as extern "C" fn() -> u64 as *const u8,
    );
    table.set(
        "main::tick",
        test_tick as extern "C" fn(i64) -> u64 as *const u8,
    );
}

/// compose-hot-reload, hot-reload: "A reload pending when runApp returns". A reload requested
/// while reloads are deferred to reload points, and never reaching one, is applied at the first
/// call after the program stops deferring them.
#[test]
fn a_reload_pending_when_reload_points_end_is_applied_at_the_next_call() {
    let _lock = prism_runtime::test_lock();
    let source = "fun leave() {}\nfun tick(v: Int) {}\nfun value(): Int = 1\n\
                  fun get(): Int = value()\n\
                  fun main() { tick(get()); leave(); tick(get()) }\n";
    let mut program = compile(source);
    install_leave_hooks(program.table());
    TICKS.lock().unwrap().clear();
    let (started_sender, started) = mpsc::channel();
    let (requested, requested_receiver) = mpsc::channel();
    *FIRST_TICK.lock().unwrap() = Some((started_sender, requested_receiver));
    reload::defer_to_reload_points(wake);
    let (sender, receiver) = mpsc::channel();
    let main = DeclarationPath::new("main", "main");
    let running = program
        .start(&main, Vec::new(), false, move |status, _| {
            let _ = sender.send(status);
        })
        .expect("the program starts");
    started
        .recv_timeout(Duration::from_secs(20))
        .expect("the first tick runs");
    let file = lowered(&source.replace("Int = 1", "Int = 2"));
    let table = std::sync::Arc::clone(program.live().table());
    request_reload(&mut program, &file, move || install_leave_hooks(&table));
    requested.send(()).unwrap();
    let status = receiver
        .recv_timeout(Duration::from_secs(20))
        .expect("main returns");
    assert_eq!(status, 0);
    running.join().unwrap();
    *FIRST_TICK.lock().unwrap() = None;
    assert_eq!(reload::reload_policy(), reload::ReloadPolicy::AtNextCall);
    assert!(reload::withdraw().is_none(), "the reload was applied");
    program.live_mut().settle(true);
    // The first tick ran before the request, the second after `leave` applied it.
    assert_eq!(*TICKS.lock().unwrap(), [1, 2]);
}

/// compose-hot-reload, D8: a reload that changes a skippable composable's parameter type splits
/// its slot and its restart function's, notes only the composable, and retires both old slots.
#[test]
fn a_changed_composable_signature_retires_its_restart_function_too() {
    let _lock = prism_runtime::test_lock();
    let program = compile("compose fun Label(n: Int) { println(n) }\nfun main() {}\n");
    let old: std::collections::BTreeSet<usize> = ["main::Label", "main::Label#restart"]
        .iter()
        .map(|symbol| slot_address(&program, symbol))
        .collect();
    let file = lowered("compose fun Label(n: Double) { println(n) }\nfun main() {}\n");
    let mut linker = program.live().linker().expect("a linker");
    linker.add_file(&file).expect("the reload compiles");
    let prepared = linker.prepare().expect("the reload is prepared");
    let notes: Vec<&str> = prepared
        .splits
        .iter()
        .map(|(symbol, _)| symbol.as_str())
        .collect();
    assert_eq!(notes, ["main::Label"]);
    let retired: std::collections::BTreeSet<usize> = prepared.retired_slots().into_iter().collect();
    assert_eq!(retired, old);
}

/// hot-reload: "A release by code that does not know the type" (D10 of `object-headers`): an
/// object made before a reload that changes its type is destroyed, by the runtime's release
/// entry, with the drop entry and the size of the descriptor it was made with.
#[test]
fn a_release_by_code_that_does_not_know_the_type() {
    use prism_runtime::{allocation_statistics, prism_rt_object_release, ObjectHeader};
    let _lock = prism_runtime::test_lock();
    // Generated code is called directly on this thread (D23 of `error-unwinding`).
    let _role = prism_runtime::unwind::take_role();
    let mut program =
        compile("struct T { val name: String }\nfun make(): Rc<T> = Rc(T(\"a\" + \"b\"))\n");
    prism_runtime::start(Vec::new(), true);
    let make = |program: &Program| -> *mut u8 {
        let address = program.function_address("main::make").unwrap();
        // SAFETY: `main::make` takes nothing and returns a share.
        let make: extern "C" fn() -> *mut u8 = unsafe { std::mem::transmute(address) };
        make()
    };
    let old = make(&program);
    // The object, a header and a string reference, and the string object.
    let made = allocation_statistics();
    assert_eq!(made.live_allocations, 2);
    let buffer = made.live_bytes - 24;

    let file = lowered(
        "struct T { val id: Int, val name: String }\n\
         fun make(): Rc<T> = Rc(T(1, \"a\" + \"b\"))\n",
    );
    request_reload(&mut program, &file, || {});
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    let new = make(&program);
    assert_eq!(allocation_statistics().live_bytes, 24 + 32 + 2 * buffer);
    // SAFETY: both references are live, and each object's descriptor lives with its module,
    // which stays mapped.
    unsafe {
        let old_type = &*(*ObjectHeader::of(old)).descriptor;
        let new_type = &*(*ObjectHeader::of(new)).descriptor;
        assert_eq!((old_type.name(), old_type.size), ("main::T", 8));
        assert_eq!((new_type.name(), new_type.size), ("main::T", 16));
        assert!(!old_type.matches(new_type), "another definition");
        // The release knows neither layout: the old object's own descriptor releases one
        // string at offset 0 and frees 24 bytes; the glue of the new layout would release the
        // word at offset 8 as a string and free 32.
        prism_rt_object_release(old);
        let left = allocation_statistics();
        assert_eq!((left.live_allocations, left.live_bytes), (2, 32 + buffer));
        prism_rt_object_release(new);
    }
    // No allocation is live, and an invalid free would have ended the process.
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
    prism_runtime::clear_stack_limit();
}

/// hot-reload: a body edit of an override repoints its slot, and an override added is a change
/// of the class's tables that `prepare` reports, so that the session runs `main` again (D20 of
/// `interfaces-and-inheritance`).
#[test]
fn an_override_edited_and_an_override_added() {
    let _lock = prism_runtime::test_lock();
    const SHAPES: &str = "open class Shape {\n    open fun area(): Int = 1\n}\nclass Square : Shape() {\n    override fun area(): Int = 4\n}\nclass Circle : Shape()\nfun main() {\n    val s: Shape = Square()\n    println(s.area())\n}\n";
    let mut program = compile(SHAPES);
    let slot = slot_address(&program, "main::main.Square.area");
    let edited = lowered(&SHAPES.replace("= 4", "= 9"));
    let mut linker = program.live().linker().expect("a linker");
    linker.add_file(&edited).expect("the reload compiles");
    let prepared = linker.prepare().expect("the reload is prepared");
    assert!(
        prepared.changed_tables.is_empty(),
        "{:?}",
        prepared.changed_tables
    );
    assert!(prepared.changed_layouts.is_empty());
    assert!(prepared.splits.is_empty(), "{:?}", prepared.splits);
    let writes = program.live_mut().hold(prepared);
    reload::request(PendingReload::new(move || {
        writes.apply();
        AppliedReload {
            units: vec!["main".to_string()],
            ..AppliedReload::default()
        }
    }));
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    assert_eq!(slot_address(&program, "main::main.Square.area"), slot);
    let added = lowered(&SHAPES.replace(
        "class Circle : Shape()\n",
        "class Circle : Shape() {\n    override fun area(): Int = 3\n}\n",
    ));
    let mut linker = program.live().linker().expect("a linker");
    linker.add_file(&added).expect("the reload compiles");
    let prepared = linker.prepare().expect("the reload is prepared");
    assert_eq!(prepared.changed_tables, ["main::Circle"]);
    prism_runtime::clear_stack_limit();
}

/// `exceptions-surface` (Task 3.2, Reviewer Attack #5): editing a function whose body contains
/// `try`/`finally` reloads cleanly both when the outlined `try` body's contract stays the same
/// and when its captures/out-slots change.
#[test]
fn a_function_with_try_reloads_cleanly() {
    let _lock = prism_runtime::test_lock();
    let _role = prism_runtime::unwind::take_role();
    const INITIAL: &str = concat!(
        "fun compute(x: Int): Int {\n",
        "    var acc = x\n",
        "    try {\n",
        "        acc = acc + 10\n",
        "    } finally {\n",
        "        acc = acc + 1\n",
        "    }\n",
        "    return acc\n",
        "}\n",
        "fun main() {}\n",
    );
    let mut program = compile(INITIAL);
    let call = |prog: &Program| -> i32 {
        let addr = prog
            .function_address("main::compute")
            .expect("main::compute");
        let f: extern "C" fn(i32) -> i32 = unsafe { std::mem::transmute(addr) };
        f(5)
    };
    assert_eq!(call(&program), 16);

    // 1. Body-only edit inside the outlined `try` body: contract unchanged, slot repointed.
    let edited = lowered(&INITIAL.replace("acc + 10", "acc + 20"));
    let mut linker = program.live().linker().expect("a linker");
    linker.add_file(&edited).expect("body edit compiles");
    let prepared = linker.prepare().expect("body edit prepares");
    assert!(prepared.changed_layouts.is_empty());
    assert!(prepared.changed_tables.is_empty());
    assert!(prepared.splits.is_empty(), "{:?}", prepared.splits);
    let writes = program.live_mut().hold(prepared);
    reload::request(PendingReload::new(move || {
        writes.apply();
        AppliedReload {
            units: vec!["main".to_string()],
            ..AppliedReload::default()
        }
    }));
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    assert_eq!(call(&program), 26);

    // 2. Contract-changing edit: `try` body now also captures a second outer local `extra` and
    // takes a `return` exit out of `try` (adding a return out-slot).
    const CHANGED_CONTRACT: &str = concat!(
        "fun compute(x: Int): Int {\n",
        "    var acc = x\n",
        "    val extra = 100\n",
        "    try {\n",
        "        return acc + extra\n",
        "    } finally {\n",
        "        acc = acc + 1\n",
        "    }\n",
        "}\n",
        "fun main() {}\n",
    );
    let changed = lowered(CHANGED_CONTRACT);
    let mut linker = program.live().linker().expect("a linker");
    linker.add_file(&changed).expect("contract edit compiles");
    let prepared = linker.prepare().expect("contract edit prepares");
    assert!(prepared.changed_layouts.is_empty());
    assert!(prepared.changed_tables.is_empty());
    let writes = program.live_mut().hold(prepared);
    reload::request(PendingReload::new(move || {
        writes.apply();
        AppliedReload {
            units: vec!["main".to_string()],
            ..AppliedReload::default()
        }
    }));
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    assert_eq!(call(&program), 105);

    prism_runtime::clear_stack_limit();
}

/// Changing a `try` body's exit-tag protocol (swapping `break`/`continue` tag order, or toggling
/// `has_normal`) splits its slot even when captures and out-slot types stay identical.
#[test]
fn try_exit_protocol_change_splits_slot() {
    let _lock = prism_runtime::test_lock();
    let _role = prism_runtime::unwind::take_role();
    const INITIAL: &str = concat!(
        "fun run(n: Int): Int {\n",
        "    var sum = 0\n",
        "    var i = 0\n",
        "    while (i < n) {\n",
        "        i = i + 1\n",
        "        try {\n",
        "            if (i == 2) { continue }\n",
        "            if (i == 4) { break }\n",
        "            sum = sum + i\n",
        "        } finally {\n",
        "            sum = sum + 100\n",
        "        }\n",
        "    }\n",
        "    return sum\n",
        "}\n",
        "fun main() {}\n",
    );
    let mut program = compile(INITIAL);
    let call = |prog: &Program| -> i32 {
        let addr = prog.function_address("main::run").expect("main::run");
        let f: extern "C" fn(i32) -> i32 = unsafe { std::mem::transmute(addr) };
        f(5)
    };
    // i=1: +1+100=101; i=2: continue +100=201; i=3: +3+100=304; i=4: break +100=404.
    assert_eq!(call(&program), 404);

    // 1. Swap `break`/`continue` order: identical captures (`i`, `sum`), identical out-slots
    // (none), identical `has_normal = true`, ONLY exit-tag order flips `[Continue(0), Break(0)]`
    // -> `[Break(0), Continue(0)]`. Slot must split so old callers do not misinterpret tags.
    const SWAPPED_EXITS: &str = concat!(
        "fun run(n: Int): Int {\n",
        "    var sum = 0\n",
        "    var i = 0\n",
        "    while (i < n) {\n",
        "        i = i + 1\n",
        "        try {\n",
        "            if (i == 2) { break }\n",
        "            if (i == 4) { continue }\n",
        "            sum = sum + i\n",
        "        } finally {\n",
        "            sum = sum + 100\n",
        "        }\n",
        "    }\n",
        "    return sum\n",
        "}\n",
        "fun main() {}\n",
    );
    let swapped = lowered(SWAPPED_EXITS);
    let mut linker = program.live().linker().expect("a linker");
    linker.add_file(&swapped).expect("swapped exits compile");
    let prepared = linker.prepare().expect("swapped exits prepare");
    assert!(
        prepared
            .splits
            .iter()
            .any(|(sym, _)| sym == "main::run#try0"),
        "expected main::run#try0 slot split on exit-tag order change, got {:?}",
        prepared.splits
    );
    let writes = program.live_mut().hold(prepared);
    reload::request(PendingReload::new(move || {
        writes.apply();
        AppliedReload {
            units: vec!["main".to_string()],
            ..AppliedReload::default()
        }
    }));
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    // i=1: +1+100=101; i=2: break +100=201.
    assert_eq!(call(&program), 201);

    // 2. Toggle `has_normal` from `true` to `false` with identical captures (`i`, `sum`),
    // identical out-slots (none), and identical exit list `[Break(0), Continue(0)]`.
    const NO_NORMAL: &str = concat!(
        "fun run(n: Int): Int {\n",
        "    var sum = 0\n",
        "    var i = 0\n",
        "    while (i < n) {\n",
        "        i = i + 1\n",
        "        try {\n",
        "            if (i == 2) { break }\n",
        "            sum = sum + i\n",
        "            continue\n",
        "        } finally {\n",
        "            sum = sum + 100\n",
        "        }\n",
        "    }\n",
        "    return sum\n",
        "}\n",
        "fun main() {}\n",
    );
    let no_normal = lowered(NO_NORMAL);
    let mut linker = program.live().linker().expect("a linker");
    linker
        .add_file(&no_normal)
        .expect("no-normal edit compiles");
    let prepared = linker.prepare().expect("no-normal edit prepares");
    assert!(
        prepared
            .splits
            .iter()
            .any(|(sym, _)| sym == "main::run#try0"),
        "expected main::run#try0 slot split on has_normal toggle, got {:?}",
        prepared.splits
    );
    let writes = program.live_mut().hold(prepared);
    reload::request(PendingReload::new(move || {
        writes.apply();
        AppliedReload {
            units: vec!["main".to_string()],
            ..AppliedReload::default()
        }
    }));
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    // i=1: +1 + continue +100=101; i=2: break +100=201.
    assert_eq!(call(&program), 201);

    prism_runtime::clear_stack_limit();
}

/// D11 of `shared-function-values`: editing a part closure's body repoints its slot in place
/// so existing instances run the updated body, while flipping a part closure to a static
/// closure (and back) splits the closure's slot (`body.is_part` in `slot_contract`) so live
/// instances created before the reload keep their old code safely.
#[test]
fn part_closure_reloads_in_place_and_splits_on_part_static_flip() {
    let _lock = prism_runtime::test_lock();
    let _role = prism_runtime::unwind::take_role();
    prism_runtime::start(Vec::new(), true);

    const V1: &str = concat!(
        "class Model {\n",
        "    var n: Int = 0\n",
        "    val bump: () -> Unit = { n += 1 }\n",
        "}\n",
        "fun make(): Model = Model()\n",
        "fun step(m: Model): Int { m.bump(); return m.n }\n",
        "fun main() {}\n",
    );
    let mut program = compile(V1);
    let closure_symbol = "main::Model#closure0";
    let slot_v1 = slot_address(&program, closure_symbol);

    // SAFETY: `make` returns an owned `Model` pointer; `step` takes a lent `Model` pointer and returns `Int`.
    let make = |p: &Program| -> *mut u8 {
        let f: extern "C" fn() -> *mut u8 =
            unsafe { std::mem::transmute(p.function_address("main::make").unwrap()) };
        f()
    };
    let step = |p: &Program, m: *mut u8| -> i32 {
        let f: extern "C" fn(*mut u8) -> i32 =
            unsafe { std::mem::transmute(p.function_address("main::step").unwrap()) };
        f(m)
    };

    let m1 = make(&program);
    assert_eq!(step(&program, m1), 1);

    // 1. In-place body edit of the part closure: no split, existing `m1` runs the new body.
    const V2: &str = concat!(
        "class Model {\n",
        "    var n: Int = 0\n",
        "    val bump: () -> Unit = { n += 10 }\n",
        "}\n",
        "fun make(): Model = Model()\n",
        "fun step(m: Model): Int { m.bump(); return m.n }\n",
        "fun main() {}\n",
    );
    let v2 = lowered(V2);
    let splits_v2 = request_reload(&mut program, &v2, || {});
    assert!(
        splits_v2.is_empty(),
        "in-place part-closure body edit must not split any slot, got {:?}",
        splits_v2
    );
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    assert_eq!(slot_address(&program, closure_symbol), slot_v1);
    assert_eq!(step(&program, m1), 11);

    // 2. Part -> static flip: closure slot splits, existing `m1` still runs V2 (+10) safely,
    // and newly created `m2` runs the static no-op closure (+0).
    const V3_STATIC: &str = concat!(
        "class Model {\n",
        "    var n: Int = 0\n",
        "    val bump: () -> Unit = {}\n",
        "}\n",
        "fun make(): Model = Model()\n",
        "fun step(m: Model): Int { m.bump(); return m.n }\n",
        "fun main() {}\n",
    );
    let v3 = lowered(V3_STATIC);
    let splits_v3 = request_reload(&mut program, &v3, || {});
    assert!(
        splits_v3.iter().any(|sym| sym == closure_symbol),
        "part -> static flip must split {closure_symbol}, got {:?}",
        splits_v3
    );
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    let slot_v3 = slot_address(&program, closure_symbol);
    assert_ne!(slot_v3, slot_v1);
    assert_eq!(step(&program, m1), 21);
    let m2 = make(&program);
    assert_eq!(step(&program, m2), 0);

    // 3. Static -> part flip: splits again, `m1` keeps +10, `m2` keeps +0, new `m3` runs +100.
    const V4_PART: &str = concat!(
        "class Model {\n",
        "    var n: Int = 0\n",
        "    val bump: () -> Unit = { n += 100 }\n",
        "}\n",
        "fun make(): Model = Model()\n",
        "fun step(m: Model): Int { m.bump(); return m.n }\n",
        "fun main() {}\n",
    );
    let v4 = lowered(V4_PART);
    let splits_v4 = request_reload(&mut program, &v4, || {});
    assert!(
        splits_v4.iter().any(|sym| sym == closure_symbol),
        "static -> part flip must split {closure_symbol}, got {:?}",
        splits_v4
    );
    assert!(reload::apply_now().is_some());
    program.live_mut().settle(true);
    assert_eq!(step(&program, m1), 31);
    assert_eq!(step(&program, m2), 0);
    let m3 = make(&program);
    assert_eq!(step(&program, m3), 100);

    // Release all three instances cleanly and assert zero leaks.
    unsafe {
        prism_runtime::prism_rt_object_release(m1);
        prism_runtime::prism_rt_object_release(m2);
        prism_runtime::prism_rt_object_release(m3);
    }
    assert_eq!(
        prism_runtime::finish(),
        0,
        "all instances across part/static reloads must free cleanly"
    );
    prism_runtime::clear_stack_limit();
}
