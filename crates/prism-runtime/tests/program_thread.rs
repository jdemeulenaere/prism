//! The program thread (`uniform-words`, review R2; the `code-generation` requirement "The
//! Program Thread Reaches Its Cache Without a Thread-Local Access"): the one thread whose
//! allocations and frees through the runtime's entry points make no call on their fast paths.
//!
//! Which thread is the program thread is a fact of the process, so this file holds one test:
//! its steps run in order, in a process of their own.

use prism_runtime::pool::{
    adopt_program_thread, is_program_thread, leave_program_thread, release_thread_cache,
    SMALL_LIMIT,
};
use prism_runtime::{
    allocation_statistics, prism_rt_allocate, prism_rt_box_double, prism_rt_free,
    prism_rt_word_release,
};
use std::sync::mpsc::{channel, Receiver, Sender};

/// A block of `size` bytes another thread may check and free.
struct Sent(*mut u8, usize);
// SAFETY: a block of the pool is plain memory; the test hands each to one thread at a time.
unsafe impl Send for Sent {}

/// The sizes the steps allocate: one of each kind of size class, and one the pool does not
/// serve.
const SIZES: [usize; 6] = [1, 24, 32, 300, SMALL_LIMIT, SMALL_LIMIT + 1];

/// Allocates `rounds` blocks of each size through the runtime's entry point, each filled with
/// a byte of its index.
fn allocate_filled(rounds: usize) -> Vec<Sent> {
    let mut blocks = Vec::new();
    for round in 0..rounds {
        for size in SIZES {
            let block = prism_rt_allocate(size, 8);
            assert!(!block.is_null());
            assert_eq!(block as usize % 8, 0);
            // SAFETY: the block is `size` bytes long.
            unsafe { block.write_bytes((round + size) as u8, size) };
            blocks.push(Sent(block, size));
        }
    }
    blocks
}

/// Checks that each block still holds its fill, and frees it through the entry point.
fn check_and_free(blocks: Vec<Sent>) {
    for (index, Sent(block, size)) in blocks.into_iter().enumerate() {
        let fill = (index / SIZES.len() + size) as u8;
        // SAFETY: the block is live and `size` bytes long, and freed once.
        unsafe {
            let bytes = std::slice::from_raw_parts(block, size);
            assert!(
                bytes.iter().all(|byte| *byte == fill),
                "a block lost its bytes"
            );
            prism_rt_free(block, size, 8);
        }
    }
}

/// Boxes and releases `count` numbers, checking each box while it lives.
fn box_and_release(count: usize) {
    let mut words = Vec::new();
    for index in 0..count {
        // SAFETY: a null site is accepted.
        let word = unsafe { prism_rt_box_double(index as f64, std::ptr::null()) };
        assert!(word != 0 && word % 16 == 0);
        words.push(word);
    }
    for (index, word) in words.into_iter().enumerate() {
        // SAFETY: the box is live, and released once on the thread that made it.
        unsafe {
            assert_eq!(*(word as *const f64), index as f64);
            prism_rt_word_release(word);
        }
    }
}

/// What the test asks of its second thread, in order.
enum Step {
    /// Ask to be the program thread, and say whether it is.
    Adopt(Sender<bool>),
    /// Allocate blocks and give them.
    Allocate(Sender<Vec<Sent>>),
    /// Check and free blocks another thread allocated.
    Free(Vec<Sent>, Sender<()>),
    /// End the thread.
    End,
}

/// A thread that does the steps it is sent.
fn worker() -> (Sender<Step>, std::thread::JoinHandle<()>) {
    let (steps, inbox): (Sender<Step>, Receiver<Step>) = channel();
    let thread = std::thread::spawn(move || {
        for step in inbox {
            match step {
                Step::Adopt(answer) => {
                    adopt_program_thread();
                    answer.send(is_program_thread()).unwrap();
                }
                Step::Allocate(answer) => {
                    box_and_release(100);
                    answer.send(allocate_filled(40)).unwrap();
                }
                Step::Free(blocks, done) => {
                    check_and_free(blocks);
                    done.send(()).unwrap();
                }
                Step::End => break,
            }
        }
    });
    (steps, thread)
}

fn adopt(worker: &Sender<Step>) -> bool {
    let (answer, adopted) = channel();
    worker.send(Step::Adopt(answer)).unwrap();
    adopted.recv().unwrap()
}

fn allocate_on(worker: &Sender<Step>) -> Vec<Sent> {
    let (answer, blocks) = channel();
    worker.send(Step::Allocate(answer)).unwrap();
    blocks.recv().unwrap()
}

fn free_on(worker: &Sender<Step>, blocks: Vec<Sent>) {
    let (done, finished) = channel();
    worker.send(Step::Free(blocks, done)).unwrap();
    finished.recv().unwrap()
}

/// code-generation: "One thread at a time is the program thread", "Blocks cross between the
/// program thread and the others" and "The allocation check sees the program thread's
/// allocations".
#[test]
fn one_thread_at_a_time_is_the_program_thread() {
    // No thread is the program thread until one asks: the entry points work all the same.
    assert!(!is_program_thread());
    check_and_free(allocate_filled(40));
    box_and_release(100);

    // This thread asks first, and is.
    adopt_program_thread();
    assert!(is_program_thread());
    // Asking again changes nothing.
    adopt_program_thread();
    assert!(is_program_thread());
    // Its allocations and frees take the path that makes no call: lists refilled and emptied
    // past their limits, every size class and a size the pool does not serve.
    // (Fewer under Miri, which runs the same paths.)
    let (rounds, boxes) = if cfg!(miri) { (12, 300) } else { (700, 10_000) };
    for _ in 0..3 {
        check_and_free(allocate_filled(rounds));
        box_and_release(boxes);
    }

    // A second thread that asks meanwhile is not adopted, and allocates and frees through
    // its own cache.
    let (second, second_thread) = worker();
    assert!(!adopt(&second));
    assert!(is_program_thread());
    // Blocks cross both ways: allocated on one thread, checked and freed on the other.
    let from_second = allocate_on(&second);
    let from_here = allocate_filled(40);
    check_and_free(from_second);
    free_on(&second, from_here);

    // The program thread leaves: it is a thread like any other again, and the second, asking
    // again, takes the place.
    leave_program_thread();
    assert!(!is_program_thread());
    check_and_free(allocate_filled(40));
    assert!(adopt(&second));
    adopt_program_thread();
    assert!(!is_program_thread(), "the place is taken");
    let from_second = allocate_on(&second);
    let from_here = allocate_filled(40);
    check_and_free(from_second);
    free_on(&second, from_here);

    // A program thread that ends gives the place up with its cache: a third thread takes it.
    second.send(Step::End).unwrap();
    second_thread.join().unwrap();
    let (third, third_thread) = worker();
    assert!(adopt(&third));
    free_on(&third, allocate_filled(40));
    third.send(Step::End).unwrap();
    third_thread.join().unwrap();

    // A thread that gives its cache away leaves too (a program thread parked for good after
    // a runtime error under a watch session), and may ask again.
    adopt_program_thread();
    assert!(is_program_thread());
    let kept = allocate_filled(40);
    release_thread_cache();
    assert!(!is_program_thread());
    check_and_free(kept);
    adopt_program_thread();
    assert!(is_program_thread());

    // Under the allocation check nothing takes the fast path: every allocation of the
    // program thread is tracked, and a free that matches none would be reported.
    prism_runtime::start(Vec::new(), true);
    assert!(is_program_thread());
    let blocks = allocate_filled(4);
    assert_eq!(allocation_statistics().live_allocations, blocks.len());
    check_and_free(blocks);
    // SAFETY: a null site is accepted.
    let word = unsafe { prism_rt_box_double(1.5, std::ptr::null()) };
    assert_eq!(allocation_statistics().live_allocations, 1);
    // SAFETY: the box is live, and released once.
    unsafe { prism_rt_word_release(word) };
    assert_eq!(allocation_statistics().live_allocations, 0);
    assert_eq!(prism_runtime::finish(), 0);
    prism_runtime::start(Vec::new(), false);
    check_and_free(allocate_filled(40));
    assert_eq!(prism_runtime::finish(), 0);
}
