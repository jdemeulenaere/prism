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
    LONG_DESCRIPTOR, NEW_COUNT_WORD,
};
use test_support::lower_source;

fn compile(source: &str) -> Program {
    let file = lower_source(source);
    check_file(&file).unwrap_or_else(|errors| panic!("not supported: {:?}", errors));
    Program::compile(&[file]).unwrap_or_else(|error| panic!("{}", error))
}

/// The address of `main::<name>` in `program`.
fn address(program: &Program, name: &str) -> *const u8 {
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
         fun last(): Any = '\\u{10FFFF}'\n",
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
    assert_eq!(call("last"), 0x0010_FFFF_0000_0011);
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
    let program = compile("fun box(n: Int): Any = n\n");
    // SAFETY: `main::box` takes an `Int` and returns a word.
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
        assert_eq!((*header.descriptor).name(), "Int");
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
