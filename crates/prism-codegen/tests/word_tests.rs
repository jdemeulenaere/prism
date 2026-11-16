//! Words in generated code (`uniform-words`): the words a compiled function builds for the
//! values it converts to `Any`, the boxes it makes, and what its tests and casts answer for
//! every kind of word, on real source compiled through the front end. The tests run compiled
//! code under the allocation check, which is process-wide, so they run in a process of their
//! own, one at a time.

#[path = "../src/test_support.rs"]
#[allow(dead_code)]
mod test_support;

use prism_codegen::{check_file, Program};
use prism_runtime::word_layout::{is_reference, narrow, BOOLEAN, CHAR};
use prism_runtime::{
    allocation_statistics, box_counts, prism_rt_word_release, reset_box_counts, ObjectHeader,
    LONG_DESCRIPTOR, NEW_COUNT_WORD, ONE_REFERENCE,
};
use test_support::lower_source;

fn compile(source: &str) -> Program {
    let file = lower_source(source);
    check_file(&file).unwrap_or_else(|errors| panic!("not supported: {:?}", errors));
    Program::compile(&[file]).unwrap_or_else(|error| panic!("{}", error))
}

/// The address of `main::<name>` in `program`.
fn address(program: &Program, name: &str) -> *const u8 {
    // Generated code called directly runs while this thread holds the program role (D23 of
    // `error-unwinding`).
    prism_runtime::unwind::hold_role_on_this_thread();
    program
        .function_address(&format!("main::{}", name))
        .unwrap_or_else(|| panic!("no function {}", name))
}

/// Starts a run on this thread with the allocation check on or off, nothing counted.
fn start(checked: bool) {
    prism_runtime::start(Vec::new(), checked);
    reset_box_counts();
}

/// code-generation: "Words of a Boolean and a Char" (D1 and D2 of `uniform-words`): the same
/// words on every machine and in every run.
#[test]
fn words_of_a_boolean_and_a_char() {
    let _lock = prism_runtime::test_lock();
    start(true);
    let program = compile(
        "fun yes(): Any = true\nfun no(): Any = false\nfun letter(): Any = 'a'\n\
         fun last(): Any = '\\uFFFF'\n",
    );
    // SAFETY: each function takes nothing and returns a word.
    let call = |name: &str| unsafe {
        std::mem::transmute::<*const u8, extern "C" fn() -> u64>(address(&program, name))()
    };
    assert_eq!(call("yes"), 0x0000_0001_0000_0005);
    assert_eq!(call("no"), 0x0000_0000_0000_0005);
    assert_eq!(call("letter"), 0x0000_0061_0000_0011);
    assert_eq!(call("yes"), narrow(BOOLEAN, 1));
    assert_eq!(call("letter"), narrow(CHAR, 97));
    // The largest character: its 21 bits in the high half.
    assert_eq!(call("last"), 0x0000_FFFF_0000_0011);
    // An immediate allocates nothing.
    assert_eq!(allocation_statistics().allocations_made, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// code-generation: "A 64-bit integer is a box" (D3 of `uniform-words`): an object of the
/// runtime's descriptor of 64-bit integers, counted once, holding the number.
#[test]
fn a_64_bit_integer_is_a_box() {
    let _lock = prism_runtime::test_lock();
    start(true);
    let program = compile("fun box(n: Long): Any = n\n");
    // SAFETY: `main::box` takes a `Long` and returns a word.
    let boxed: extern "C" fn(i64) -> u64 = unsafe { std::mem::transmute(address(&program, "box")) };
    let word = boxed(7);
    assert!(is_reference(word));
    assert_ne!(word, 0);
    assert_eq!(word % 16, 0);
    // SAFETY: the word refers to a live box, on this thread.
    unsafe {
        let header = &*ObjectHeader::of(word as *mut u8);
        assert_eq!(header.count, 65536);
        assert_eq!(header.count, NEW_COUNT_WORD);
        assert!(std::ptr::eq(header.descriptor, &LONG_DESCRIPTOR));
        assert_eq!((*header.descriptor).name(), "Long");
        assert_eq!(*(word as *const i64), 7);
        // The box is the one allocation, of 24 bytes.
        let statistics = allocation_statistics();
        assert_eq!(
            (statistics.live_allocations, statistics.live_bytes),
            (1, 24)
        );
        prism_rt_word_release(word);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// code-generation: "An Int is an immediate" (item 5 of `uniform-words`' landing orders with
/// `numeric-tower`): a 32-bit `Int` is the narrow immediate of id 5, built in place.
#[test]
fn an_int_is_an_immediate() {
    let _lock = prism_runtime::test_lock();
    start(true);
    let program = compile("fun word(n: Int): Any = n\n");
    // SAFETY: `main::word` takes an `Int` and returns a word.
    let word: extern "C" fn(i32) -> u64 = unsafe { std::mem::transmute(address(&program, "word")) };
    assert_eq!(word(7), 0x0000_0007_0000_0015);
    assert_eq!(word(-1), 0xFFFF_FFFF_0000_0015);
    assert_eq!(allocation_statistics().allocations_made, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

const COUNTED: &str = "fun box(d: Double): Any = d\n\
                       fun tag(b: Boolean, c: Char): Any = if (b) c else b\n";

/// Calls `box` three times and `tag` twice, releasing each result.
fn box_three_and_tag_two(program: &Program) {
    // SAFETY: `main::box` takes a `Double` and `main::tag` a `Boolean` and a `Char`; each
    // returns a word, which is released once.
    unsafe {
        let boxed: extern "C" fn(f64) -> u64 = std::mem::transmute(address(program, "box"));
        let tag: extern "C" fn(u8, u32) -> u64 = std::mem::transmute(address(program, "tag"));
        for value in [1.5, 2.5, 3.5] {
            let word = boxed(value);
            assert!(is_reference(word));
            assert_eq!(*(word as *const f64), value);
            prism_rt_word_release(word);
        }
        assert_eq!(tag(1, 'x' as u32), narrow(CHAR, 'x' as u32));
        assert_eq!(tag(0, 'x' as u32), narrow(BOOLEAN, 0));
        prism_rt_word_release(tag(1, 'x' as u32));
        prism_rt_word_release(tag(0, 'x' as u32));
    }
}

/// execution: "Counting the boxes of a function" (D16 of `uniform-words`).
#[test]
fn counting_the_boxes_of_a_function() {
    let _lock = prism_runtime::test_lock();
    let program = compile(COUNTED);
    start(true);
    box_three_and_tag_two(&program);
    assert_eq!(box_counts(), vec![("Double".to_string(), 3)]);
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(allocation_statistics().allocations_made, 3);
    assert_eq!(prism_runtime::finish(), 0);
    reset_box_counts();
}

/// execution: "Nothing is counted without the options" (D16 of `uniform-words`).
#[test]
fn nothing_is_counted_without_the_options() {
    let _lock = prism_runtime::test_lock();
    let program = compile(COUNTED);
    start(false);
    box_three_and_tag_two(&program);
    assert_eq!(box_counts(), Vec::new());
    assert_eq!(prism_runtime::finish(), 0);
}

/// The count word of the object `word` refers to.
unsafe fn count_word(word: u64) -> u64 {
    (*ObjectHeader::of(word as *mut u8)).count
}

/// code-generation: "Every kind of word against every kind of type" (D7 and D8 of
/// `uniform-words`): each test passes for the words of its type and for no other, whatever
/// the word is, and reads nothing through a word that is no reference. The words that are no
/// addresses (0, the immediates) would fault a test that loaded through them.
#[test]
fn every_kind_of_word_against_every_kind_of_type() {
    let _lock = prism_runtime::test_lock();
    start(true);
    let program = compile(
        "struct Todo { val id: Int }\n\
         fun isBoolean(x: &Any?): Boolean = x is Boolean\n\
         fun isChar(x: &Any?): Boolean = x is Char\n\
         fun isDouble(x: &Any?): Boolean = x is Double\n\
         fun isInt(x: &Any?): Boolean = x is Int\n\
         fun isLong(x: &Any?): Boolean = x is Long\n\
         fun isShare(x: &Any?): Boolean = x is Rc<Int>\n\
         fun isTodo(x: &Any?): Boolean = x is Rc<Todo>\n\
         fun isAny(x: &Any?): Boolean = x is Any\n\
         fun isNullableDouble(x: &Any?): Boolean = x is Double?\n\
         fun isNullableShare(x: &Any?): Boolean = x is Rc<Int>?\n\
         fun isNullableAny(x: &Any?): Boolean = x is Any?\n\
         fun isNotChar(x: &Any?): Boolean = x !is Char\n\
         fun isNotShare(x: &Any?): Boolean = x !is Rc<Int>\n\
         fun asDouble(x: &Any?): Double = (x as? Double) ?: -1.0\n\
         fun asInt(x: &Any?): Int = (x as? Int) ?: -1\n\
         fun asChar(x: &Any?): Char = (x as? Char) ?: '?'\n\
         fun asBoolean(x: &Any?): Int = if ((x as? Boolean) ?: false) 1 else 0\n\
         fun asShare(x: Any?): Rc<Int>? = x as? Rc<Int>\n\
         fun asTodo(x: Any?): Rc<Todo>? = x as? Rc<Todo>\n\
         fun asAny(x: Any?): Any? = x as? Any\n\
         fun share(n: Int): Any = Rc(n)\n\
         fun todo(n: Int): Any = Rc(Todo(n))\n\
         fun boxInt(n: Int): Any = n\n\
         fun boxLong(n: Long): Any = n\n\
         fun boxDouble(d: Double): Any = d\n",
    );
    // SAFETY: the signatures are those of the functions above; every word that is a
    // reference refers to a live object until its release at the end.
    unsafe {
        let make_int: extern "C" fn(i32) -> u64 = std::mem::transmute(address(&program, "share"));
        let make_todo: extern "C" fn(i32) -> u64 = std::mem::transmute(address(&program, "todo"));
        let box_int: extern "C" fn(i32) -> u64 = std::mem::transmute(address(&program, "boxInt"));
        let box_long: extern "C" fn(i64) -> u64 = std::mem::transmute(address(&program, "boxLong"));
        let box_double: extern "C" fn(f64) -> u64 =
            std::mem::transmute(address(&program, "boxDouble"));
        let test = |name: &str, word: u64| -> bool {
            let function: extern "C" fn(*const u64) -> u8 =
                std::mem::transmute(address(&program, name));
            function(&word) != 0
        };

        let (yes, letter) = (narrow(BOOLEAN, 1), narrow(CHAR, 'a' as u32));
        let half = box_double(1.5);
        let seven = box_int(7);
        let long_seven = box_long(7);
        let shared_seven = make_int(7);
        let a_todo = make_todo(7);
        let words = [
            ("null", 0u64),
            ("true", yes),
            ("false", narrow(BOOLEAN, 0)),
            ("'a'", letter),
            ("a boxed 1.5", half),
            ("the immediate 7", seven),
            ("a boxed 7L", long_seven),
            ("a share of 7", shared_seven),
            ("a share of a Todo", a_todo),
        ];
        // For each test, the words it passes for.
        let passes: [(&str, &[&str]); 13] = [
            ("isBoolean", &["true", "false"]),
            ("isChar", &["'a'"]),
            ("isDouble", &["a boxed 1.5"]),
            ("isInt", &["the immediate 7"]),
            ("isLong", &["a boxed 7L"]),
            ("isShare", &["a share of 7"]),
            ("isTodo", &["a share of a Todo"]),
            (
                "isAny",
                &[
                    "true",
                    "false",
                    "'a'",
                    "a boxed 1.5",
                    "the immediate 7",
                    "a boxed 7L",
                    "a share of 7",
                    "a share of a Todo",
                ],
            ),
            ("isNullableDouble", &["null", "a boxed 1.5"]),
            ("isNullableShare", &["null", "a share of 7"]),
            (
                "isNullableAny",
                &[
                    "null",
                    "true",
                    "false",
                    "'a'",
                    "a boxed 1.5",
                    "the immediate 7",
                    "a boxed 7L",
                    "a share of 7",
                    "a share of a Todo",
                ],
            ),
            (
                "isNotChar",
                &[
                    "null",
                    "true",
                    "false",
                    "a boxed 1.5",
                    "the immediate 7",
                    "a boxed 7L",
                    "a share of 7",
                    "a share of a Todo",
                ],
            ),
            (
                "isNotShare",
                &[
                    "null",
                    "true",
                    "false",
                    "'a'",
                    "a boxed 1.5",
                    "the immediate 7",
                    "a boxed 7L",
                    "a share of a Todo",
                ],
            ),
        ];
        for (function, passing) in passes {
            for (name, word) in words {
                assert_eq!(
                    test(function, word),
                    passing.contains(&name),
                    "{} of {}",
                    function,
                    name
                );
            }
        }
        // A wide immediate, which nothing builds, and an immediate of an id nothing is
        // registered for: no test loads through them, and only `Any` passes.
        for word in [
            0b111u64,
            0xFFFF_FFFF_FFFF_FFF7,
            narrow(9, 1),
            narrow(1 << 20, 3),
        ] {
            for (function, _) in passes {
                let expected =
                    matches!(function, "isAny" | "isNullableAny") || function.starts_with("isNot");
                assert_eq!(
                    test(function, word),
                    expected,
                    "{} of {:#x}",
                    function,
                    word
                );
            }
        }

        // Safe casts that read the word in place: the value for the word of the type, and
        // the fallback for every other word.
        let as_double: extern "C" fn(*const u64) -> f64 =
            std::mem::transmute(address(&program, "asDouble"));
        let as_int: extern "C" fn(*const u64) -> i32 =
            std::mem::transmute(address(&program, "asInt"));
        let as_char: extern "C" fn(*const u64) -> u32 =
            std::mem::transmute(address(&program, "asChar"));
        let as_boolean: extern "C" fn(*const u64) -> i32 =
            std::mem::transmute(address(&program, "asBoolean"));
        for (name, word) in words {
            let double = if name == "a boxed 1.5" { 1.5 } else { -1.0 };
            assert_eq!(as_double(&word), double, "asDouble of {}", name);
            let int = if name == "the immediate 7" { 7 } else { -1 };
            assert_eq!(as_int(&word), int, "asInt of {}", name);
            let character = if name == "'a'" { 'a' } else { '?' };
            assert_eq!(as_char(&word), character as u32, "asChar of {}", name);
            assert_eq!(as_boolean(&word), i32::from(name == "true"), "{}", name);
        }

        // No test and no cast that reads in place changed a count.
        for word in [half, long_seven, shared_seven, a_todo] {
            assert_eq!(count_word(word), ONE_REFERENCE);
        }

        // Safe casts that consume the word: the share itself for a word of the type, and
        // `null` for any other, whose reference is given up.
        let as_share: extern "C" fn(u64) -> u64 = std::mem::transmute(address(&program, "asShare"));
        let as_todo: extern "C" fn(u64) -> u64 = std::mem::transmute(address(&program, "asTodo"));
        let as_any: extern "C" fn(u64) -> u64 = std::mem::transmute(address(&program, "asAny"));
        for (name, word) in words {
            // One more reference, which the cast consumes.
            prism_runtime::prism_rt_word_retain(word);
            let share = as_share(word);
            assert_eq!(
                share,
                if name == "a share of 7" { word } else { 0 },
                "{}",
                name
            );
            prism_rt_word_release(share);
            prism_runtime::prism_rt_word_retain(word);
            let todo = as_todo(word);
            assert_eq!(
                todo,
                if name == "a share of a Todo" { word } else { 0 },
                "{}",
                name
            );
            prism_rt_word_release(todo);
            // Every word but `null` is an `Any`.
            prism_runtime::prism_rt_word_retain(word);
            assert_eq!(as_any(word), word, "asAny of {}", name);
            prism_rt_word_release(word);
        }
        for word in [half, long_seven, shared_seven, a_todo] {
            assert_eq!(count_word(word), ONE_REFERENCE);
            prism_rt_word_release(word);
        }
    }
    let statistics = allocation_statistics();
    assert_eq!(statistics.live_allocations, 0);
    // Finishing the run reports an invalid free or a write to freed memory, if any.
    assert_eq!(prism_runtime::finish(), 0);
}

/// The out-of-line share test (D7 of `uniform-words`): an object whose descriptor is another
/// record of the same type, as another unit or an earlier load defines it, is of the type; one
/// of another fingerprint is not, whatever its name and size.
#[test]
fn a_share_of_another_units_record_passes_the_test() {
    let _lock = prism_runtime::test_lock();
    start(true);
    let program = compile(
        "struct Todo { val id: Int }\n\
         fun isTodo(x: &Any?): Boolean = x is Rc<Todo>\n\
         fun todo(n: Int): Any = Rc(Todo(n))\n",
    );
    // SAFETY: the signatures are those of the functions above; the objects are live until
    // their releases.
    unsafe {
        let make_todo: extern "C" fn(i32) -> u64 = std::mem::transmute(address(&program, "todo"));
        let is_todo: extern "C" fn(*const u64) -> u8 =
            std::mem::transmute(address(&program, "isTodo"));
        let own = make_todo(1);
        let own_record = &*(*ObjectHeader::of(own as *mut u8)).descriptor;
        // The same type as another unit would describe it: a record of its own, with the
        // fingerprint, the size and the alignment.
        let elsewhere: &'static prism_runtime::TypeDescriptor =
            Box::leak(Box::new(prism_runtime::TypeDescriptor {
                fingerprint: own_record.fingerprint,
                ..prism_runtime::TypeDescriptor::new(
                    "main::Todo",
                    own_record.size,
                    own_record.alignment,
                    [0; 32],
                )
            }));
        let foreign = prism_runtime::prism_rt_object_allocate(elsewhere, std::ptr::null()) as u64;
        (foreign as *mut i32).write(2);
        assert_eq!(is_todo(&own), 1);
        assert_eq!(is_todo(&foreign), 1);
        // The type a reload changed: the same name, another fingerprint.
        let mut changed_fingerprint = own_record.fingerprint;
        changed_fingerprint[0] ^= 1;
        let changed: &'static prism_runtime::TypeDescriptor =
            Box::leak(Box::new(prism_runtime::TypeDescriptor::new(
                "main::Todo",
                own_record.size,
                8,
                changed_fingerprint,
            )));
        let stale = prism_runtime::prism_rt_object_allocate(changed, std::ptr::null()) as u64;
        assert_eq!(is_todo(&stale), 0);
        for word in [own, foreign, stale] {
            prism_rt_word_release(word);
        }
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}

/// What the recording visitor was called with: its context word and the reference.
static VISITS: std::sync::Mutex<Vec<(usize, u64)>> = std::sync::Mutex::new(Vec::new());

unsafe extern "C" fn record_visit(context: *mut u8, reference: *mut u8) {
    VISITS
        .lock()
        .unwrap()
        .push((context as usize, reference as u64));
}

/// code-generation: "Tracing visits words that are references" (D15 of `uniform-words`): the
/// trace glue of a type that holds words visits the boxes and shares they refer to, in the
/// order of the fields and of the elements, and neither an immediate nor `null`.
#[test]
fn tracing_visits_words_that_are_references() {
    let _lock = prism_runtime::test_lock();
    start(true);
    // The library's member modules and `listOf`, a generic function of the library, whose
    // instance the program compiles from the library file's MIR.
    let mut listed = test_support::bundled(&["prism/collections/list_of"]);
    listed.push((
        "main",
        "import /prism/collections/list_of\n\
         struct Slot { val a: Any, val b: Any?, val c: Any, val d: List<Any> }\n\
         fun share(): Rc<Int> = Rc(7)\n\
         fun build(t: Rc<Int>): Rc<Slot> = Rc(Slot(true, null, 1.5, listOf('x', t)))\n",
    ));
    let files = test_support::lower_files(&listed);
    for file in &files {
        check_file(file).unwrap_or_else(|errors| panic!("not supported: {:?}", errors));
    }
    let program = Program::compile(&files).unwrap_or_else(|error| panic!("{}", error));
    // The contents of a `Slot`: three words, then the list.
    #[repr(C)]
    struct Slot {
        a: u64,
        b: u64,
        c: u64,
        d: prism_runtime::PrismList,
    }
    VISITS.lock().unwrap().clear();
    // SAFETY: the signatures are those of the functions above; `build` consumes the share it
    // is given, and the slot is live until its release.
    unsafe {
        let share: extern "C" fn() -> u64 = std::mem::transmute(address(&program, "share"));
        let build: extern "C" fn(u64) -> *mut u8 = std::mem::transmute(address(&program, "build"));
        let given = share();
        let object = build(given);
        let slot = &*(object as *const Slot);
        assert_eq!(slot.a, narrow(BOOLEAN, 1));
        assert_eq!(slot.b, 0);
        assert!(is_reference(slot.c));
        let elements = std::slice::from_raw_parts(slot.d.pointer as *const u64, 2);
        assert_eq!(elements, [narrow(CHAR, u32::from('x')), given]);

        let descriptor = &*(*ObjectHeader::of(object)).descriptor;
        assert_eq!(descriptor.name(), "main::Slot");
        assert_eq!(descriptor.flags, 0, "a slot can be part of a cycle");
        let trace = descriptor.trace.expect("a trace entry");
        let context = 0x5eed as *mut u8;
        trace(object, record_visit, context);
        let visits = VISITS.lock().unwrap().clone();
        // The box of `c`, then the share that is the second element of `d`: never the
        // boolean, `null` or the character.
        assert_eq!(visits, [(0x5eed, slot.c), (0x5eed, given)], "{:x?}", visits);
        assert!(visits.iter().all(|(_, word)| is_reference(*word)));
        assert!(std::ptr::eq(
            (*ObjectHeader::of(slot.c as *mut u8)).descriptor,
            &prism_runtime::DOUBLE_DESCRIPTOR
        ));
        // Tracing took no reference, and entered no object.
        assert_eq!((*ObjectHeader::of(slot.c as *mut u8)).count, NEW_COUNT_WORD);
        assert_eq!((*ObjectHeader::of(given as *mut u8)).count, NEW_COUNT_WORD);
        prism_runtime::prism_rt_object_release(object);
    }
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
}
