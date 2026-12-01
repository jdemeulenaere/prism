//! A running program's code across reloads (D3, D5, D10 and D11 of `hot-reload`).
//!
//! A [`LiveProgram`] owns a program's function table, its value table and every JIT module whose
//! code the program may still run. A watch session prepares each reload on its own thread over
//! the same tables ([`LiveProgram::linker`], [`crate::Linker::prepare`]): a new module, finalized,
//! whose slot writes and table updates ([`ReloadWrites`]) are applied on the program thread
//! through the runtime's reload hand-off ([`prism_runtime::reload`]). Modules are never freed
//! while the program runs, since running frames, function values, drop entries, slots and
//! strings may refer to their code and data; they are freed with the program.

use crate::error::BackendError;
use crate::link::{FunctionTable, Linker, StoredValue, ValueTable};
use cranelift_jit::JITModule;
use prism_abi::ContentHash;
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// What a symbol whose slot a reload split is the code of, for the reload's note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    /// A function, extension, default generator, initializer or accessor: its signature changed.
    Function,
    /// A closure: its captures changed.
    Closure,
}

/// The writes that make a load current, applied together on the program thread: each slot's
/// new code address, the symbol-to-slot and symbol-to-storage mappings later loads resolve
/// through, and the descriptors the load publishes for the type ids it was given (D14 of
/// `uniform-words`).
pub struct ReloadWrites {
    table: Arc<FunctionTable>,
    values: Arc<ValueTable>,
    slots: Vec<SlotWrite>,
    stored: Vec<(String, StoredValue)>,
    descriptors: Vec<PublishedDescriptor>,
    /// The layouts of the classes the load's units declare (D18 of `classes`).
    layouts: Vec<crate::artifact::ClassLayout>,
    /// The type id of each enum class the load uses (D16 of `data-enum-sealed`).
    enum_ids: Vec<(String, u32)>,
    /// The finalized `TraceFieldTable` address of each class the load defines when cycle
    /// reporting is enabled (D4 of `cycle-reports`).
    trace_tables: Vec<(String, usize)>,
}

/// A type id and the address of the descriptor a load publishes for it.
pub type PublishedDescriptor = (u32, usize);

struct SlotWrite {
    symbol: String,
    slot: usize,
    address: usize,
    contract: Option<ContentHash>,
}

// SAFETY: the slot addresses point into the table's chunks, which the writes keep alive through
// their `Arc`, and the code addresses are of finalized modules the session keeps mapped.
unsafe impl Send for ReloadWrites {}

impl ReloadWrites {
    pub(crate) fn new(table: Arc<FunctionTable>, values: Arc<ValueTable>) -> Self {
        Self {
            table,
            values,
            slots: Vec::new(),
            stored: Vec::new(),
            descriptors: Vec::new(),
            layouts: Vec::new(),
            enum_ids: Vec::new(),
            trace_tables: Vec::new(),
        }
    }

    pub(crate) fn trace_table(&mut self, class: String, address: usize) {
        self.trace_tables.push((class, address));
    }

    pub(crate) fn enum_id(&mut self, name: String, id: u32) {
        self.enum_ids.push((name, id));
    }

    pub(crate) fn layout(&mut self, layout: crate::artifact::ClassLayout) {
        self.layouts.push(layout);
    }

    pub(crate) fn slot(
        &mut self,
        symbol: String,
        slot: *const AtomicUsize,
        address: *const u8,
        contract: Option<ContentHash>,
    ) {
        self.slots.push(SlotWrite {
            symbol,
            slot: slot as usize,
            address: address as usize,
            contract,
        });
    }

    pub(crate) fn value(&mut self, symbol: String, stored: StoredValue) {
        self.stored.push((symbol, stored));
    }

    pub(crate) fn descriptor(
        &mut self,
        type_id: u32,
        descriptor: *const prism_runtime::TypeDescriptor,
    ) {
        self.descriptors.push((type_id, descriptor as usize));
    }

    /// The descriptors the writes publish, each with its type id, in the order the load
    /// defined them.
    pub fn descriptors(&self) -> Vec<PublishedDescriptor> {
        self.descriptors.clone()
    }

    /// The number of slots the writes fill.
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// Writes every slot with a release store, then maps every symbol to its slot and every
    /// value to its storage for later loads, and publishes the load's descriptors in the
    /// runtime's type-id registry: only now, so that a load that is prepared and never applied
    /// repoints no row.
    pub fn apply(self) {
        for write in &self.slots {
            let slot = write.slot as *const AtomicUsize;
            // SAFETY: the slot lives as long as the table, which `self` keeps alive.
            unsafe { (*slot).store(write.address, Ordering::Release) };
        }
        for write in &self.slots {
            self.table.commit(
                &write.symbol,
                write.slot as *const AtomicUsize,
                write.contract,
            );
        }
        for (symbol, stored) in &self.stored {
            self.values.commit(symbol, *stored);
        }
        for layout in &self.layouts {
            self.table.commit_layout(layout.clone());
        }
        for (name, id) in &self.enum_ids {
            self.table.commit_enum_id(name, *id);
        }
        for (class, address) in &self.trace_tables {
            self.table.commit_trace_table(class, *address);
        }
        for (type_id, descriptor) in &self.descriptors {
            prism_runtime::type_registry::publish(
                *type_id,
                *descriptor as *const prism_runtime::TypeDescriptor,
            );
        }
    }
}

/// A reload compiled and finalized into its own module, not applied yet.
pub struct PreparedReload {
    writes: ReloadWrites,
    /// The symbols whose slot the reload splits and that get a note, in the order they were
    /// defined: restart functions split only with their composable,
    /// whose note covers them (D8 of `compose-hot-reload`).
    pub splits: Vec<(String, SlotKind)>,
    /// The functions the reload names anew because their name became overloaded or stopped
    /// being, as the old and the new symbol (D14 of `overloads`).
    pub renames: Vec<(String, String)>,
    /// The slot each split symbol, restart functions included, was mapped to before the reload.
    retired: Vec<usize>,
    module: JITModule,
    /// The units of the reload, by name, with the symbols whose slots each refers to.
    units: Vec<(String, BTreeSet<String>)>,
    /// The classes, `<module>::<Class>` in name order, whose objects the reload lays out
    /// otherwise than the running program does (D20 of `classes`): such a reload is not
    /// applied, since the program holds objects of the old layout that the new code would
    /// read at the new offsets; the session runs `main` again in a fresh program.
    pub changed_layouts: Vec<String>,
    /// The classes, in name order, whose tables the reload changes (D20 of
    /// `interfaces-and-inheritance`): such a reload is not applied either, since the program
    /// holds objects whose tables hold other positions or conventions than the new code calls.
    pub changed_tables: Vec<String>,
    /// The enum classes, `<module>::<Enum>` in name order, whose entries the reload changes
    /// (D16 of `data-enum-sealed`): such a reload is not applied either, since the program
    /// holds ordinals that the new code would read as other entries.
    pub changed_enums: Vec<String>,
}

impl PreparedReload {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        writes: ReloadWrites,
        splits: Vec<(String, SlotKind)>,
        renames: Vec<(String, String)>,
        retired: Vec<usize>,
        module: JITModule,
        units: Vec<(String, BTreeSet<String>)>,
        changed_layouts: Vec<String>,
        changed_tables: Vec<String>,
        changed_enums: Vec<String>,
    ) -> Self {
        Self {
            writes,
            splits,
            renames,
            retired,
            changed_layouts,
            changed_tables,
            changed_enums,
            module,
            units,
        }
    }

    /// The names of the units the reload defines, in order.
    pub fn unit_names(&self) -> Vec<String> {
        self.units.iter().map(|(name, _)| name.clone()).collect()
    }

    /// The addresses of the slots the reload's splits retire: the slot each split symbol was
    /// mapped to before it, in the order they were defined (D8 of `compose-hot-reload`).
    pub fn retired_slots(&self) -> Vec<usize> {
        self.retired.clone()
    }

    /// The descriptors the reload publishes once it is applied, each with its type id.
    pub fn descriptors(&self) -> Vec<PublishedDescriptor> {
        self.writes.descriptors()
    }
}

/// The units of a load, by name, with the symbols whose slots each refers to.
type LoadUnits = Vec<(String, BTreeSet<String>)>;

/// The code and tables of a program that a watch session keeps running across reloads.
pub struct LiveProgram {
    table: Arc<FunctionTable>,
    values: Arc<ValueTable>,
    /// Every module whose code the program may run, the first load's first.
    modules: Vec<JITModule>,
    /// The module of the reload requested last, until the session knows whether the program
    /// applied it, with the descriptors it publishes when it is.
    pending: Option<(JITModule, LoadUnits, Vec<PublishedDescriptor>)>,
    /// The descriptors the program's loads published in the runtime's type-id registry, which
    /// it retracts when its modules are freed (D14 of `uniform-words`).
    published: Vec<PublishedDescriptor>,
    /// The symbols whose slots each unit of the running code refers to, by unit, for the
    /// split-safety check.
    references: HashMap<String, BTreeSet<String>>,
}

impl LiveProgram {
    pub(crate) fn new(
        table: Arc<FunctionTable>,
        values: Arc<ValueTable>,
        module: JITModule,
        units: Vec<(String, BTreeSet<String>)>,
        published: Vec<PublishedDescriptor>,
    ) -> Self {
        Self {
            table,
            values,
            modules: vec![module],
            pending: None,
            published,
            references: units.into_iter().collect(),
        }
    }

    /// The descriptors the program's loads published for the type ids they were given, in
    /// order: the first load's first.
    pub fn published_descriptors(&self) -> &[PublishedDescriptor] {
        &self.published
    }

    /// The program's function table.
    pub fn table(&self) -> &Arc<FunctionTable> {
        &self.table
    }

    /// The program's value table.
    pub fn values(&self) -> &Arc<ValueTable> {
        &self.values
    }

    /// A linker for the next reload, over the program's tables.
    pub fn linker(&self) -> Result<Linker, BackendError> {
        Linker::with_table(Arc::clone(&self.table), Arc::clone(&self.values))
    }

    /// The number of modules the program keeps mapped, a requested reload's included.
    pub fn module_count(&self) -> usize {
        self.modules.len() + usize::from(self.pending.is_some())
    }

    /// Hands `reload` over for the program thread: keeps its module mapped until
    /// [`LiveProgram::settle`] knows whether it was applied, and gives the writes to apply.
    ///
    /// In debug builds, checks that the split is safe (D5 of `hot-reload`): no unit of the
    /// running code outside the reload refers to a symbol whose slot the reload splits, since
    /// such a unit would keep calling the old slot from code compiled for the new contract's
    /// callers.
    pub fn hold(&mut self, reload: PreparedReload) -> ReloadWrites {
        let PreparedReload {
            writes,
            splits,
            module,
            units,
            ..
        } = reload;
        if cfg!(debug_assertions) {
            let reloaded: BTreeSet<&str> = units.iter().map(|(name, _)| name.as_str()).collect();
            for (symbol, _) in &splits {
                for (unit, references) in &self.references {
                    assert!(
                        reloaded.contains(unit.as_str()) || !references.contains(symbol),
                        "the unit {} refers to {}, whose slot the reload splits, and is not \
                         in the reload",
                        unit,
                        symbol
                    );
                }
            }
        }
        debug_assert!(self.pending.is_none(), "a held reload was not settled");
        self.pending = Some((module, units, writes.descriptors()));
        writes
    }

    /// Settles the reload held last: keeps its module when the program applied it, and frees it
    /// when it was withdrawn before the program ran any of its code.
    pub fn settle(&mut self, applied: bool) {
        let Some((module, units, descriptors)) = self.pending.take() else {
            return;
        };
        if applied {
            self.modules.push(module);
            self.references.extend(units);
            self.published.extend(descriptors);
        } else {
            // Nothing was published if the writes were never applied; a program that is being
            // dropped may have applied them after the session last looked, and then its rows
            // are cleared here, before the memory they point into is freed.
            retract(&descriptors);
            // SAFETY: no slot was ever pointed at the module's code, so nothing runs it.
            unsafe { module.free_memory() };
        }
    }
}

/// Clears the registry rows that still hold one of `descriptors`: a row a later load repointed
/// is left alone.
fn retract(descriptors: &[PublishedDescriptor]) {
    for (type_id, descriptor) in descriptors {
        prism_runtime::type_registry::retract(
            *type_id,
            *descriptor as *const prism_runtime::TypeDescriptor,
        );
    }
}

impl Drop for LiveProgram {
    fn drop(&mut self) {
        // The program's thread has returned from `main` or is parked forever after a runtime
        // error, so none of its code runs again (D10 and D13 of `hot-reload`).
        self.settle(false);
        // No registry row may point into the modules freed below.
        retract(&self.published);
        for module in self.modules.drain(..) {
            // SAFETY: as above, no code of the program runs any more.
            unsafe { module.free_memory() };
        }
    }
}
