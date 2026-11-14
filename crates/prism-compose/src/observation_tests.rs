//! Rust tests of observation records and kept values (`library-state`): what a Prism program
//! cannot observe directly (deduplicated readers, forgotten readers, released records, the
//! moment a kept value is dropped, stale words, another thread).

use crate::applier::NodeTree;
use crate::composer::Composer;
use crate::composition::Composition;
use crate::group::GroupKind;
use crate::handle::Handle;
use crate::observation::{Observations, STALE_RECORD};
use crate::slot::SlotType;
use crate::test_support::{content, slot_type};
use crate::thread::with_state;
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn events() -> Vec<String> {
    EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

fn event(what: impl Into<String>) {
    EVENTS.with(|events| events.borrow_mut().push(what.into()));
}

/// A value whose drop is recorded.
#[derive(Debug, PartialEq)]
struct Tracked(&'static str);

impl Drop for Tracked {
    fn drop(&mut self) {
        event(format!("drop {}", self.0));
    }
}

/// The readers `record` registered.
fn readers(record: u64) -> Option<usize> {
    with_state(|state| {
        state
            .observations
            .get(Handle(record))
            .map(|observation| observation.readers.scopes().len())
    })
}

/// Hands `value` to the runtime for the readers of `record`.
fn keep<T>(record: u64, slot_type: &'static SlotType, value: T) {
    let mut value = std::mem::ManuallyDrop::new(value);
    unsafe {
        Observations::keep_for_readers(record, slot_type, (&mut *value as *mut T).cast()).unwrap()
    }
}

/// A composition whose content reads `record` three times in a restart group of key 7,
/// counting its runs in `runs`.
fn reader(record: u64, runs: Rc<RefCell<u32>>) -> Handle {
    let content = content(move |k: Composer| {
        k.start_group(GroupKind::Restart, 7, 0).unwrap();
        for _ in 0..3 {
            Observations::read(record).unwrap();
        }
        *runs.borrow_mut() += 1;
        k.end_restart_group(restart(record, runs.clone())).unwrap();
    });
    Composition::start(Box::new(NodeTree::new()), content).unwrap()
}

/// The restart function of [`reader`]'s group: reads the record again, which may have been
/// released meanwhile.
fn restart(record: u64, runs: Rc<RefCell<u32>>) -> prism_runtime::FunctionValue {
    content(move |k: Composer| {
        k.start_group(GroupKind::Restart, 7, 0).unwrap();
        let _ = Observations::read(record);
        *runs.borrow_mut() += 1;
        k.end_restart_group(restart(record, runs.clone())).unwrap();
    })
}

#[test]
fn reads_register_once_and_writes_invalidate_and_forget() {
    let record = Observations::create();
    let runs = Rc::new(RefCell::new(0));
    let c = reader(record, runs.clone());
    assert_eq!(
        readers(record),
        Some(1),
        "three reads register the scope once"
    );
    // A read outside a pass registers nothing.
    Observations::read(record).unwrap();
    assert_eq!(readers(record), Some(1));
    // A write invalidates the reader and forgets it; the reader registers again.
    Observations::write(record).unwrap();
    assert_eq!(readers(record), Some(0));
    assert!(Composition::recompose(c).unwrap(), "the reader recomposes");
    assert_eq!(*runs.borrow(), 2);
    assert_eq!(readers(record), Some(1));
    assert!(!Composition::recompose(c).unwrap());
    Composition::dispose(c).unwrap();
    // The reader left its composition: a write ignores it.
    Observations::write(record).unwrap();
    Observations::release(record).unwrap();
}

#[test]
fn releasing_a_record_invalidates_its_readers_and_makes_its_word_stale() {
    let record = Observations::create();
    let runs = Rc::new(RefCell::new(0));
    let c = reader(record, runs.clone());
    let other = Observations::create();
    Observations::release(record).unwrap();
    assert_eq!(readers(record), None);
    assert!(Composition::recompose(c).unwrap(), "the reader recomposes");
    assert_eq!(*runs.borrow(), 2);
    // The released word is a misuse, not another record.
    assert_eq!(Observations::write(record), Err(STALE_RECORD));
    assert_eq!(Observations::release(record), Err(STALE_RECORD));
    assert_eq!(Observations::read(Handle(0).word()), Err(STALE_RECORD));
    Observations::release(other).unwrap();
    Composition::dispose(c).unwrap();
}

#[test]
fn a_record_used_on_another_thread_is_stale() {
    let record = Observations::create();
    let error = std::thread::spawn(move || Observations::write(record).err())
        .join()
        .unwrap();
    assert_eq!(error, Some(STALE_RECORD));
    Observations::release(record).unwrap();
}

/// standard-library: "A kept value outlives the write until its readers recompose": a value
/// kept for a record read during a pass of a composition is dropped once, at the end of the
/// composition's next pass, and one kept for a record without readers at once.
#[test]
fn a_kept_value_outlives_the_write_until_its_readers_recompose() {
    let tracked = slot_type::<Tracked>("Tracked");
    let record = Observations::create();
    let runs = Rc::new(RefCell::new(0));
    let c = reader(record, runs.clone());
    keep(record, tracked, Tracked("read"));
    Observations::write(record).unwrap();
    event("mark 1");
    assert!(Composition::recompose(c).unwrap());
    event("mark 2");
    let unread = Observations::create();
    keep(unread, tracked, Tracked("unread"));
    event("mark 3");
    assert_eq!(
        events(),
        ["mark 1", "drop read", "mark 2", "drop unread", "mark 3"]
    );
    Observations::release(unread).unwrap();
    Observations::release(record).unwrap();
    Composition::dispose(c).unwrap();
}

/// A value kept for two compositions waits for both, and disposing a composition releases
/// what waits for it alone; a value of more than two words is kept in a block.
#[test]
fn a_kept_value_waits_for_every_reading_composition() {
    let wide = slot_type::<(Tracked, [u64; 3])>("Wide");
    let record = Observations::create();
    let first = reader(record, Rc::new(RefCell::new(0)));
    let second = reader(record, Rc::new(RefCell::new(0)));
    // The array's elements are written as `u64`: the value given must be one of the record's
    // type, 40 bytes, and plain literals would make it an array of `i32`, 32 bytes.
    keep::<(Tracked, [u64; 3])>(record, wide, (Tracked("wide"), [1, 2, 3]));
    Observations::write(record).unwrap();
    assert!(Composition::recompose(first).unwrap());
    assert!(events().is_empty(), "the second composition still waits");
    assert_eq!(Observations::kept_values(), 1);
    Composition::dispose(second).unwrap();
    assert_eq!(events(), ["drop wide"]);
    assert_eq!(Observations::kept_values(), 0);
    Composition::dispose(first).unwrap();
    Observations::release(record).unwrap();
}

/// A value kept while the releases of a pass run waits for the composition's next pass, which
/// recomposes the readers the release invalidated.
#[test]
fn a_value_kept_during_releases_waits_for_the_next_pass() {
    let tracked = slot_type::<Tracked>("Tracked");
    let record = Observations::create();
    let c = reader(record, Rc::new(RefCell::new(0)));
    let identifier = with_state(|state| {
        state.releasing_pass = state.pass_counter;
        state.pass_counter
    });
    keep(record, tracked, Tracked("released"));
    with_state(|state| state.releasing_pass = 0);
    Observations::composition_passed(c, identifier);
    assert!(
        events().is_empty(),
        "the pass that kept it releases nothing"
    );
    Observations::write(record).unwrap();
    assert!(Composition::recompose(c).unwrap());
    assert_eq!(events(), ["drop released"]);
    Observations::release(record).unwrap();
    Composition::dispose(c).unwrap();
}

#[test]
fn writes_and_creations_during_a_pass_are_refused() {
    assert!(Observations::check_write());
    assert!(Observations::check_create());
    let results = Rc::new(RefCell::new(Vec::new()));
    let seen = results.clone();
    let c = Composition::start(
        Box::new(NodeTree::new()),
        content(move |k: Composer| {
            seen.borrow_mut()
                .push((Observations::check_write(), Observations::check_create()));
            k.begin_remember().unwrap();
            seen.borrow_mut()
                .push((Observations::check_write(), Observations::check_create()));
            let mut word = std::mem::ManuallyDrop::new(0i64);
            unsafe {
                k.set_slot(slot_type::<i64>("Int"), (&mut *word as *mut i64).cast())
                    .unwrap()
            };
            k.end_remember().unwrap();
        }),
    )
    .unwrap();
    assert_eq!(*results.borrow(), [(false, false), (false, true)]);
    Composition::dispose(c).unwrap();
}
