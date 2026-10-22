//! Observation records and kept values (D9 and D13 of `library-state`): what the state library
//! of `/prism/compose/runtime`, ordinary Prism, observes through.
//!
//! - **Records** (D9). An observation record is a generational [`Handle`] of an [`Observation`]
//!   in the thread's arena, holding the restart scopes that read it, each once, and nothing
//!   else: no value, no flag, no version. A read during a pass registers the pass's current
//!   scope; a write invalidates the readers and forgets them; releasing a record (a state's
//!   drop) invalidates the readers that did not run in the pass releasing it, and removes it. A
//!   stale word is the misuse `stale observation record`, never another record.
//! - **Kept values** (D13). Before a write replaces a value that composables may point at, the
//!   library hands the old one to [`Observations::keep_for_readers`]: with readers, the runtime
//!   keeps it until each composition they belong to has ended a pass that started after it was
//!   kept, or is disposed, and then drops it; without readers it drops it at once. Readers are
//!   registered only during passes and forgotten on each write, so "the record has readers" is
//!   exactly "a composition may hold a reference into this value". A value of at most two words
//!   is kept inline, with no allocation.
//! - **The rules of the state library** (D6). [`Observations::check_write`] and
//!   [`Observations::check_create`] tell the library's located externals whether a pass forbids
//!   a write, or the creation of a state outside `remember` and top-level initializers.
//!
//! Each operation is a constant number of arena and vector operations, plus the readers a write
//! invalidates and, at the end of a pass, the values kept since the composition's last one.

use crate::composer::{invalidate_in, Misuse};
use crate::handle::Handle;
use crate::slot::{allocate_block, free_block, SlotType};
use crate::thread::{with_state, State};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Whether a composition was started, on any thread of the process. Until then no thread runs
/// a pass, so a top-level initializer may create states without opening a creation window: a
/// program that does not use compose pays one load per top-level value initialized (D11 of
/// `state-handles`). The thread that sets it reads it back in program order, which is all a
/// thread's own windows need.
static IN_USE: AtomicBool = AtomicBool::new(false);

/// Records that compose is in use: called when a composition starts.
pub(crate) fn mark_in_use() {
    if !IN_USE.load(Ordering::Relaxed) {
        IN_USE.store(true, Ordering::Relaxed);
    }
}

/// How many passes are running, on all threads of the process. While it is 0, no thread runs a
/// pass, so a read registers no reader and a write or a creation breaks no rule: the state
/// library's reads, write checks and creation checks return after one load, without the
/// thread's state (the read path of `library-state`'s review). A pass on another thread only
/// sends this thread's calls the slow way, which looks at its own state.
static RUNNING_PASSES: AtomicUsize = AtomicUsize::new(0);

/// Counts a pass that starts on this thread.
pub(crate) fn pass_started() {
    RUNNING_PASSES.fetch_add(1, Ordering::Relaxed);
}

/// Counts the end of a pass [`pass_started`] counted.
pub(crate) fn pass_ended() {
    RUNNING_PASSES.fetch_sub(1, Ordering::Relaxed);
}

/// Whether a pass may be running on this thread: false only when none runs anywhere. The
/// thread that starts and ends a pass reads its own counts back in program order.
#[inline]
pub fn passes_may_run() -> bool {
    RUNNING_PASSES.load(Ordering::Relaxed) != 0
}

/// The report of compositions still live when `main` returns, which the allocation check
/// writes first: the finish report `prism-codegen` installs.
pub fn finish_report() -> Option<String> {
    crate::thread::live_compositions_report()
}

/// The misuse of a word that names no live observation record.
pub const STALE_RECORD: Misuse = Misuse("stale observation record");

/// How many readers a record tests linearly before it keeps a hash set of them too.
const LINEAR_READERS: usize = 8;

/// The scopes that read a record during passes, each once.
#[derive(Debug, Default)]
pub struct Readers {
    list: Vec<Handle>,
    set: Option<HashSet<Handle>>,
}

impl Readers {
    /// Whether `scope` is registered.
    fn contains(&self, scope: Handle) -> bool {
        match &self.set {
            Some(set) => set.contains(&scope),
            None => self.list.contains(&scope),
        }
    }

    /// Registers `scope` once; before the vector grows, the scopes that left their
    /// composition (`live` says which remain) are removed, so it holds at most twice the live
    /// readers.
    pub fn register(&mut self, scope: Handle, live: impl Fn(Handle) -> bool) {
        if self.contains(scope) {
            return;
        }
        if self.list.len() == self.list.capacity() && !self.list.is_empty() {
            self.list.retain(|reader| live(*reader));
            if let Some(set) = &mut self.set {
                set.retain(|reader| live(*reader));
            }
        }
        self.list.push(scope);
        match &mut self.set {
            Some(set) => {
                set.insert(scope);
            }
            None if self.list.len() > LINEAR_READERS => {
                self.set = Some(self.list.iter().copied().collect());
            }
            None => {}
        }
    }

    /// The registered scopes, in registration order.
    pub fn scopes(&self) -> &[Handle] {
        &self.list
    }

    /// Forgets every scope, keeping the storage.
    pub fn clear(&mut self) {
        self.list.clear();
        if let Some(set) = &mut self.set {
            set.clear();
        }
    }
}

/// One observation record: the scopes that read its state since its last write.
#[derive(Debug, Default)]
pub struct Observation {
    pub readers: Readers,
}

/// Where a kept value lives: inline when it fits two words, else in a block of its record's
/// size and alignment.
#[derive(Debug)]
enum Storage {
    Inline([u64; 2]),
    Block(*mut u8),
}

/// The compositions a kept value waits for, each with the identifier of the last pass started
/// on the thread when it was kept: the composition's first pass with a greater identifier
/// releases it. The first is held inline, so a value read by one composition costs no
/// allocation besides its storage.
#[derive(Debug, Default)]
struct Waiting {
    first: Option<(Handle, u64)>,
    rest: Vec<(Handle, u64)>,
}

impl Waiting {
    fn contains(&self, composition: Handle) -> bool {
        self.first.is_some_and(|(waited, _)| waited == composition)
            || self.rest.iter().any(|(waited, _)| *waited == composition)
    }

    fn push(&mut self, entry: (Handle, u64)) {
        match self.first {
            None => self.first = Some(entry),
            Some(_) => self.rest.push(entry),
        }
    }

    /// Forgets `composition` when its pass `identifier` started after the value was kept.
    fn passed(&mut self, composition: Handle, identifier: u64) {
        let waits = |(waited, at): &(Handle, u64)| *waited != composition || *at >= identifier;
        if self.first.is_some_and(|entry| !waits(&entry)) {
            self.first = None;
        }
        self.rest.retain(waits);
        if self.first.is_none() {
            self.first = self.rest.pop();
        }
    }

    fn is_empty(&self) -> bool {
        self.first.is_none()
    }
}

/// A value kept for the compositions that read it (D13).
#[derive(Debug)]
pub struct Kept {
    record: *const SlotType,
    storage: Storage,
    waiting: Waiting,
}

impl Kept {
    /// Drops the value through its record's drop entry and frees its block. Program code runs.
    ///
    /// # Safety
    ///
    /// The value must be initialized and not dropped yet.
    unsafe fn destroy(mut self) {
        let record = &*self.record;
        let address = match &mut self.storage {
            Storage::Inline(words) => words.as_mut_ptr().cast::<u8>(),
            Storage::Block(block) => *block,
        };
        if let Some(drop) = record.drop {
            drop(address);
        }
        if let Storage::Block(block) = self.storage {
            free_block(record, block);
        }
    }
}

/// Whether a value of `record` is kept inline.
fn fits_inline(record: &SlotType) -> bool {
    record.size <= 16 && record.alignment <= 8
}

/// The observation operations, named by the words the state library passes.
pub struct Observations;

impl Observations {
    /// Creates a record without readers, giving its word.
    pub fn create() -> u64 {
        with_state(|state| state.observations.insert(Observation::default()).word())
    }

    /// Registers the current scope of the pass running on the thread as a reader of `record`,
    /// once; outside a pass it does nothing.
    pub fn read(record: u64) -> Result<(), Misuse> {
        with_state(|state| {
            let handle = Handle(record);
            if state.active.is_none() {
                return match state.observations.get(handle) {
                    Some(_) => Ok(()),
                    None => Err(STALE_RECORD),
                };
            }
            let Some(scope) = state.frames.last().map(|frame| frame.scope) else {
                return Ok(());
            };
            let State {
                observations,
                groups,
                ..
            } = state;
            let observation = observations.get_mut(handle).ok_or(STALE_RECORD)?;
            observation
                .readers
                .register(scope, |reader| groups.contains(reader));
            Ok(())
        })
    }

    /// Invalidates the readers of `record` and forgets them: a write of its state.
    pub fn write(record: u64) -> Result<(), Misuse> {
        with_state(|state| {
            let handle = Handle(record);
            let observation = state.observations.get_mut(handle).ok_or(STALE_RECORD)?;
            let mut readers = std::mem::take(&mut observation.readers);
            for reader in readers.scopes() {
                invalidate_in(state, *reader);
            }
            readers.clear();
            if let Some(observation) = state.observations.get_mut(handle) {
                observation.readers = readers;
            }
            Ok(())
        })
    }

    /// Removes `record`, its state dropped: the readers that did not run in the pass whose
    /// releases drop it showed the state, so they are invalidated, and recompose with what
    /// their callers give them now.
    pub fn release(record: u64) -> Result<(), Misuse> {
        with_state(|state| {
            let handle = Handle(record);
            let observation = state.observations.remove(handle).ok_or(STALE_RECORD)?;
            let releasing = state.releasing_pass;
            for reader in observation.readers.scopes() {
                let current = releasing != 0
                    && state
                        .groups
                        .get(*reader)
                        .is_some_and(|group| group.visited == releasing);
                if !current {
                    invalidate_in(state, *reader);
                }
            }
            Ok(())
        })
    }

    /// Keeps the value at `value`, of `slot_type`, moved in, for the compositions whose scopes
    /// read `record` since its last write, or drops it at once when there are none (D13).
    /// Program code may run (the value's drop).
    ///
    /// # Safety
    ///
    /// `slot_type` must be a valid record and `value` a value of it that the caller gives up.
    pub unsafe fn keep_for_readers(
        record: u64,
        slot_type: *const SlotType,
        value: *mut u8,
    ) -> Result<(), Misuse> {
        let kept = with_state(|state| -> Result<bool, Misuse> {
            let observation = state.observations.get(Handle(record)).ok_or(STALE_RECORD)?;
            let mut waiting = Waiting::default();
            for reader in observation.readers.scopes() {
                let Some(group) = state.groups.get(*reader) else {
                    continue;
                };
                let composition = group.composition;
                let live = state
                    .compositions
                    .get(composition)
                    .is_some_and(|record| !record.disposed);
                if live && !waiting.contains(composition) {
                    waiting.push((composition, state.pass_counter));
                }
            }
            if waiting.is_empty() {
                return Ok(false);
            }
            let record = &*slot_type;
            let storage = if fits_inline(record) {
                let mut words = [0u64; 2];
                std::ptr::copy_nonoverlapping(value, words.as_mut_ptr().cast::<u8>(), record.size);
                Storage::Inline(words)
            } else {
                let block = allocate_block(record);
                std::ptr::copy_nonoverlapping(value, block, record.size);
                Storage::Block(block)
            };
            state.kept.push(Kept {
                record: slot_type,
                storage,
                waiting,
            });
            Ok(true)
        })?;
        if !kept {
            if let Some(drop) = (*slot_type).drop {
                drop(value);
            }
        }
        Ok(())
    }

    /// Drops the values kept for `composition` that its pass `identifier` releases: those kept
    /// before the pass started, once no other composition waits for them. Called after the
    /// pass's releases, and with `u64::MAX` when the composition is disposed.
    pub fn composition_passed(composition: Handle, identifier: u64) {
        let mut due = with_state(|state| {
            if state.kept.is_empty() {
                return Vec::new();
            }
            for kept in &mut state.kept {
                kept.waiting.passed(composition, identifier);
            }
            let mut due = std::mem::take(&mut state.kept_due);
            let mut index = 0;
            while index < state.kept.len() {
                if state.kept[index].waiting.is_empty() {
                    due.push(state.kept.swap_remove(index));
                } else {
                    index += 1;
                }
            }
            due
        });
        for kept in due.drain(..) {
            // SAFETY: a kept value is initialized and dropped only here.
            unsafe { kept.destroy() }
        }
        if due.capacity() > 0 {
            with_state(|state| {
                if state.kept_due.capacity() == 0 {
                    state.kept_due = due;
                }
            });
        }
    }

    /// Ends the program with `state written during composition` at `location` while a pass
    /// runs on the thread.
    pub fn check_write() -> bool {
        !passes_may_run() || with_state(|state| state.active.is_none())
    }

    /// Whether a state may be created now: outside passes, or in a creation window (a
    /// `remember` calculation or a top-level initializer).
    pub fn check_create() -> bool {
        !passes_may_run()
            || with_state(|state| state.active.is_none() || state.creation_windows > 0)
    }

    /// Opens the program scope of a top-level initializer (D11 of `state-handles`), a creation
    /// window, giving whether it opened one: it does not while compose is unused, since no pass
    /// runs.
    pub fn begin_program() -> bool {
        if !IN_USE.load(Ordering::Relaxed) {
            return false;
        }
        with_state(|state| state.creation_windows += 1);
        true
    }

    /// Closes the program scope [`Observations::begin_program`] opened, when it opened one.
    pub fn end_program(opened: bool) {
        if opened {
            with_state(|state| state.creation_windows -= 1);
        }
    }

    /// The live records of this thread.
    pub fn live_records() -> usize {
        with_state(|state| state.observations.len())
    }

    /// The values kept for readers on this thread.
    pub fn kept_values() -> usize {
        with_state(|state| state.kept.len())
    }
}
