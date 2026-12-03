//! The function table, the value table and the linker (D3 and D4 of `codegen-core`, D5 and D8
//! of `hot-reload`).
//!
//! The function table holds one pointer-sized slot per symbol of a function, default value
//! generator or top-level value accessor, allocated in chunks that never move, so a slot keeps
//! its address for as long as the table lives. A slot nothing defines holds the address of
//! `prism_rt_unlinked_function`. Code refers to a slot only by the symbol `<symbol>#slot`, which
//! the JIT resolves when a load is finalized to the slot the table maps the symbol to; after
//! finalizing, the linker writes the address of each function the load defines into its slot.
//!
//! Each slot records the contract of the code it holds (`crate::contract`). A later load of a
//! watch session that defines a symbol again with the same contract repoints its slot; one with a
//! different contract gets a new slot for the symbol, which the code of that load and of every
//! later one calls, while code finalized before keeps calling the old slot and its old code
//! (D5 of `hot-reload`).
//!
//! The value table holds the storage and initialization state of every top-level value, keyed by
//! the value's symbol and its value key (D8 of `hot-reload`): a unit imports `<value>#storage`
//! and `<value>#state`, and the linker resolves them to the storage the table holds for that key,
//! or to new zeroed storage when the key changed.
//!
//! One table serves a whole program, and a watch session keeps it across loads. It is owned by
//! the [`Linker`] and then the [`crate::Program`] rather than being a global, so a test process
//! can link several programs.

use crate::artifact::{
    BaseCell, ClassLayout, CompiledFunction, DataContents, DataObject, Declaration, OffsetCell,
    Relocation, RelocationTarget, SizedDescriptor, TraceTableRecord, UnitArtifact, ValueRecord,
};
use crate::error::BackendError;
use crate::instances::InstanceUnit;
use crate::isa::{is_large, isa, large_function_isa};
use crate::program::Program;
use crate::reload::{LiveProgram, PreparedReload, ReloadWrites, SlotKind};
use crate::symbols::{slot_owner, slot_symbol};
use crate::unit::CodeUnit;
use cranelift_codegen::binemit::Reloc;
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir;
use cranelift_codegen::isa::{OwnedTargetIsa, TargetIsa};
use cranelift_codegen::{Context, FinalizedMachReloc};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{
    default_libcall_names, DataDescription, DataId, FuncId, FuncOrDataId, Init, Linkage, Module,
    ModuleDeclarations, ModuleReloc, ModuleRelocTarget, ModuleResult,
};
use prism_abi::{ContentHash, DeterministicHasher};
use prism_mir::MirFile;
use prism_runtime::{prism_rt_unlinked_function, STACK_LIMIT, STACK_LIMIT_SYMBOL};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// The number of slots in one chunk of the table.
const CHUNK_SIZE: usize = 256;

/// A program's table of function slots.
pub struct FunctionTable {
    inner: Mutex<TableInner>,
}

struct TableInner {
    /// The chunks of slots; a chunk is never moved or freed while the table lives.
    chunks: Vec<Box<[AtomicUsize]>>,
    /// The slots used in the last chunk.
    used: usize,
    /// The slot each symbol is mapped to, with the contract of the code it holds once a load
    /// filled it.
    slots: HashMap<String, SlotEntry>,
    /// The layout of each class of the program, by `<module>::<Class>`, once a load that
    /// gives it is current (D18 of `classes`).
    layouts: HashMap<String, ClassLayout>,
    /// The type id of each enum class of the program, by `<module>::<Enum>`, once a load that
    /// uses it is current: the id follows the entries, so another id is another list of
    /// entries (D16 of `data-enum-sealed`).
    enum_ids: HashMap<String, u32>,
    /// Finalized `TraceFieldTable` address of each class (when cycle reporting is enabled),
    /// kept across reloads so reloaded subclasses can resolve their superclass table.
    trace_tables: HashMap<String, usize>,
}

#[derive(Debug, Clone, Copy)]
struct SlotEntry {
    slot: *const AtomicUsize,
    contract: Option<ContentHash>,
}

// SAFETY: the raw pointers point into the table's own chunks, which are only freed with the
// table, and every access to a slot is atomic.
unsafe impl Send for TableInner {}

/// What defining a symbol does to its slot ([`FunctionTable::slot_for`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotChange {
    /// The symbol had no code yet: an added declaration, or the first load.
    New,
    /// The code has the contract of the slot's code: the slot is repointed.
    Repointed,
    /// The code has another contract: the symbol gets a new slot, and the old slot keeps its
    /// code for the code finalized before.
    Split,
}

/// The symbol of a function without the parameter types its name carries when it is
/// overloaded: `m::step` for `m::step(Int)` (D13 of `overloads`). `None` for the symbol of a
/// name declared once, and for what is derived from a function (a closure, a default
/// generator, a restart function).
fn overload_base(symbol: &str) -> Option<&str> {
    if symbol.contains('#') || !symbol.ends_with(')') {
        return None;
    }
    // The parameter list is the last group of parentheses, which the types in it may nest.
    let mut depth = 0;
    for (index, character) in symbol.char_indices().rev() {
        match character {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&symbol[..index]);
                }
            }
            _ => {}
        }
    }
    None
}

impl TableInner {
    fn allocate(&mut self) -> *const AtomicUsize {
        if self.used == CHUNK_SIZE {
            let unlinked = prism_rt_unlinked_function as *const u8 as usize;
            let chunk: Box<[AtomicUsize]> = (0..CHUNK_SIZE)
                .map(|_| AtomicUsize::new(unlinked))
                .collect();
            self.chunks.push(chunk);
            self.used = 0;
        }
        let index = self.used;
        self.used += 1;
        &self.chunks.last().expect("a chunk exists")[index]
    }
}

impl FunctionTable {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(TableInner {
                chunks: Vec::new(),
                used: CHUNK_SIZE,
                slots: HashMap::new(),
                layouts: HashMap::new(),
                enum_ids: HashMap::new(),
                trace_tables: HashMap::new(),
            }),
        })
    }

    /// The finalized `TraceFieldTable` address of `class`, if any load defined one.
    pub fn trace_table(&self, class: &str) -> Option<usize> {
        self.lock().trace_tables.get(class).copied()
    }

    /// Records `address` as the finalized `TraceFieldTable` of `class` for later loads.
    pub fn commit_trace_table(&self, class: &str, address: usize) {
        self.lock().trace_tables.insert(class.to_string(), address);
    }

    /// The type id of the enum class `name`, `<module>::<Enum>`, in the running program.
    pub fn enum_id(&self, name: &str) -> Option<u32> {
        self.lock().enum_ids.get(name).copied()
    }

    /// Makes `id` the type id of the enum class `name` for later loads.
    pub fn commit_enum_id(&self, name: &str, id: u32) {
        self.lock().enum_ids.insert(name.to_string(), id);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TableInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The layout of the class `class`, `<module>::<Class>`, in the running program.
    pub fn layout(&self, class: &str) -> Option<ClassLayout> {
        self.lock().layouts.get(class).cloned()
    }

    /// The layout of every class of the running program, in no order.
    pub fn layouts(&self) -> Vec<ClassLayout> {
        self.lock().layouts.values().cloned().collect()
    }

    /// Makes `layout` the layout of its class for later loads.
    pub fn commit_layout(&self, layout: ClassLayout) {
        self.lock().layouts.insert(layout.class.clone(), layout);
    }

    /// The slot `symbol` is mapped to, allocated on first use and holding the unlinked stub
    /// until a function is linked into it.
    pub fn slot(&self, symbol: &str) -> *const AtomicUsize {
        let mut inner = self.lock();
        if let Some(entry) = inner.slots.get(symbol) {
            return entry.slot;
        }
        let slot = inner.allocate();
        inner.slots.insert(
            symbol.to_string(),
            SlotEntry {
                slot,
                contract: None,
            },
        );
        slot
    }

    /// The slot code of `contract` for `symbol` goes in, and how it changes the symbol's slot:
    /// its current slot when the symbol has no code yet or the contracts are equal, otherwise a
    /// fresh slot. The mapping is not changed: [`FunctionTable::commit`] does that once the load
    /// is applied, so that a load that is never applied leaves the table as it was.
    pub fn slot_for(
        &self,
        symbol: &str,
        contract: Option<ContentHash>,
    ) -> (*const AtomicUsize, SlotChange) {
        let mut inner = self.lock();
        match inner.slots.get(symbol).copied() {
            Some(SlotEntry {
                slot,
                contract: None,
            }) => (slot, SlotChange::New),
            Some(entry) if contract.is_none() || entry.contract == contract => {
                (entry.slot, SlotChange::Repointed)
            }
            Some(_) => (inner.allocate(), SlotChange::Split),
            None => {
                let slot = inner.allocate();
                inner.slots.insert(
                    symbol.to_string(),
                    SlotEntry {
                        slot,
                        contract: None,
                    },
                );
                (slot, SlotChange::New)
            }
        }
    }

    /// Maps `symbol` to `slot`, whose code has `contract`, for every later load.
    pub fn commit(&self, symbol: &str, slot: *const AtomicUsize, contract: Option<ContentHash>) {
        self.lock()
            .slots
            .insert(symbol.to_string(), SlotEntry { slot, contract });
    }

    /// The contract of the code `symbol`'s slot holds, once a load filled it.
    pub fn contract(&self, symbol: &str) -> Option<ContentHash> {
        self.lock().slots.get(symbol)?.contract
    }

    /// The symbols of the overloads of the function `symbol` (`m::step(Int)` for `m::step`,
    /// D13 of `overloads`) whose slots hold code, each with its contract, in name order. A
    /// walk of the table, made when a reload defines a function that had no code.
    fn overloads_of(&self, symbol: &str) -> Vec<(String, ContentHash)> {
        let inner = self.lock();
        let mut overloads: Vec<(String, ContentHash)> = inner
            .slots
            .iter()
            .filter(|(name, _)| overload_base(name) == Some(symbol))
            .filter_map(|(name, entry)| Some((name.clone(), entry.contract?)))
            .collect();
        overloads.sort();
        overloads
    }

    /// The address `symbol`'s slot holds, if it has a slot.
    pub fn get(&self, symbol: &str) -> Option<*const u8> {
        let slot = self.lock().slots.get(symbol)?.slot;
        // SAFETY: the slot lives as long as the table.
        Some(unsafe { (*slot).load(Ordering::Acquire) } as *const u8)
    }

    /// Points `symbol`'s slot at `address`.
    pub fn set(&self, symbol: &str, address: *const u8) {
        let slot = self.slot(symbol);
        // SAFETY: the slot lives as long as the table.
        unsafe { (*slot).store(address as usize, Ordering::Release) };
    }
}

/// The initializer hash of each top-level value a load defines, by its symbol (D8 of
/// `hot-reload`): what a watch session supplies so that an edited initializer gives its value
/// new storage. A value without one is keyed by its symbol and type alone.
pub type ValueKeys = HashMap<String, ContentHash>;

/// The key of the storage of the top-level value `symbol` whose type has `type_fingerprint` and
/// whose declared type and initializer hash to `initializer` (D8 of `hot-reload`).
pub fn value_key(
    symbol: &str,
    type_fingerprint: &ContentHash,
    initializer: Option<&ContentHash>,
) -> ContentHash {
    let mut hasher = DeterministicHasher::new();
    hasher.write_str("value");
    hasher.write_str(symbol);
    hasher.write_hash(type_fingerprint);
    match initializer {
        Some(hash) => {
            hasher.write_u8(1);
            hasher.write_hash(hash);
        }
        None => hasher.write_u8(0),
    }
    hasher.finish()
}

/// The storage of one top-level value: its key, and the addresses of its storage and of its
/// state byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredValue {
    pub key: ContentHash,
    pub storage: usize,
    pub state: usize,
}

/// A program's top-level value storage (D8 of `hot-reload`). Storage is zeroed when allocated,
/// never moves, and is freed only with the table, so code and borrows that still refer to
/// storage a reload replaced stay valid.
pub struct ValueTable {
    inner: Mutex<ValuesInner>,
}

#[derive(Default)]
struct ValuesInner {
    /// The storage each symbol currently resolves to.
    current: HashMap<String, StoredValue>,
    /// Every block allocated, with its layout.
    blocks: Vec<(usize, std::alloc::Layout)>,
}

impl ValueTable {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(ValuesInner::default()),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ValuesInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The storage of `value` under `key`: the symbol's current storage when its key is `key`,
    /// otherwise new zeroed storage, which [`ValueTable::commit`] makes current.
    pub fn storage_for(&self, value: &ValueRecord, key: ContentHash) -> StoredValue {
        let mut inner = self.lock();
        if let Some(stored) = inner.current.get(&value.symbol) {
            if stored.key == key {
                return *stored;
            }
        }
        let align = value.align.max(1) as usize;
        let size = (value.size.max(1) as usize).next_multiple_of(align);
        let layout = std::alloc::Layout::from_size_align(size + 1, align)
            .expect("a value's storage has a valid layout");
        // SAFETY: the layout has a non-zero size.
        let block = unsafe { std::alloc::alloc_zeroed(layout) };
        if block.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        inner.blocks.push((block as usize, layout));
        StoredValue {
            key,
            storage: block as usize,
            state: block as usize + size,
        }
    }

    /// Makes `stored` the storage of `symbol` for every later load.
    pub fn commit(&self, symbol: &str, stored: StoredValue) {
        self.lock().current.insert(symbol.to_string(), stored);
    }

    /// The storage `symbol` currently resolves to.
    pub fn get(&self, symbol: &str) -> Option<StoredValue> {
        self.lock().current.get(symbol).copied()
    }
}

impl Drop for ValueTable {
    fn drop(&mut self) {
        let inner = self
            .inner
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (block, layout) in inner.blocks.drain(..) {
            // SAFETY: each block was allocated with its layout and is freed once, with the
            // program, when no code of it runs any more.
            unsafe { std::alloc::dealloc(block as *mut u8, layout) };
        }
    }
}

/// A function a load defines into a slot.
struct DefinedFunction {
    symbol: String,
    id: FuncId,
    slot: *const AtomicUsize,
    contract: Option<ContentHash>,
    change: SlotChange,
    /// For a split, the slot the symbol was mapped to before the load (D8 of
    /// `compose-hot-reload`).
    retired: Option<*const AtomicUsize>,
}

/// Builds one load of a program: the code units of its files, defined into one JIT module and
/// finalized together (D3). Every unit is defined from its relocatable artifact
/// ([`UnitArtifact`], D8 of `instance-cache`), whether it was just compiled or read from the
/// build cache. The first load of a program is linked ([`Linker::link`]); each later load of a
/// watch session is prepared over the program's tables ([`Linker::with_table`],
/// [`Linker::prepare`]) and applied by the program thread.
pub struct Linker {
    table: Arc<FunctionTable>,
    values: Arc<ValueTable>,
    module: JITModule,
    /// The ISA of large functions ([`crate::isa::is_large`]).
    large: OwnedTargetIsa,
    /// The address this load resolves a symbol to ahead of the table: the new slot of each
    /// split symbol, and the storage and state of each value the load defines.
    resolved: Arc<Mutex<HashMap<String, usize>>>,
    /// The functions the load defines into slots.
    defined: Vec<DefinedFunction>,
    /// The storage each value of the load resolves to.
    stored: Vec<(String, StoredValue)>,
    /// The descriptors of the load that asked for a type id, each with the id the registry
    /// gave its fingerprint (D14 of `uniform-words`).
    type_ids: Vec<(u32, DataId)>,
    /// The type id of each enum class the load's units use, by `<module>::<Enum>` (D16 of
    /// `data-enum-sealed`).
    enum_ids: HashMap<String, u32>,
    /// The initializer hash of each value, which keys its storage.
    value_keys: ValueKeys,
    /// The units of the load, by name, with the symbols whose slots each refers to.
    units: Vec<(String, BTreeSet<String>)>,
    /// The layouts of the classes the load's units declare, by class (D18 of `classes`).
    layouts: HashMap<String, ClassLayout>,
    /// The offset cells the load's units declared, each with its unit, defined when the load
    /// is finalized: every layout of the load is known then, whatever the order of its units.
    cells: Vec<(DataId, OffsetCell, String)>,
    /// The base cells the load's units declared, each with its unit, defined when the load is
    /// finalized (D13 of `interfaces-and-inheritance`).
    base_cells: Vec<(DataId, BaseCell, String)>,
    /// The descriptors whose size the linker writes, each with its object's description and
    /// its unit, defined when the load is finalized.
    sized_descriptors: Vec<(DataId, DataDescription, SizedDescriptor, String)>,
    /// Whether `compile_unit` emits `TraceFieldTable` metadata beside descriptors (D4 of
    /// `cycle-reports`). Defaults to `false`.
    emit_trace_fields: bool,
    /// `DataId` of each class's `TraceFieldTable` defined in this load, by `<module>::<Class>`.
    trace_table_ids: HashMap<String, DataId>,
    /// Subclass `TraceFieldTable`s whose `base_offset` and `super_table` are patched at
    /// finalization once every layout and superclass table in the load is known.
    linked_trace_tables: Vec<(DataId, DataDescription, TraceTableRecord, String)>,
    /// The number of functions compiled by Cranelift in this load, cached ones excluded.
    compiled_functions: usize,
}

impl Linker {
    /// A linker with a new function table and value table, whose JIT resolves the runtime
    /// functions by name and every `<symbol>#slot` to the table's slot of `symbol`.
    pub fn new() -> Result<Self, BackendError> {
        Self::with_table(FunctionTable::new(), ValueTable::new())
    }

    /// A linker of a later load of the program whose tables are `table` and `values`: its new
    /// module resolves slots and storage through them, as [`Linker::new`]'s does.
    pub fn with_table(
        table: Arc<FunctionTable>,
        values: Arc<ValueTable>,
    ) -> Result<Self, BackendError> {
        let mut builder = JITBuilder::with_isa(isa()?, default_libcall_names());
        builder.symbols(
            crate::externals::entry_points()
                .map(|function| (function.name, function.address.as_ptr()))
                .chain([
                    (
                        STACK_LIMIT_SYMBOL,
                        std::ptr::addr_of!(STACK_LIMIT).cast::<u8>(),
                    ),
                    // The head of the shadow frames (D2 of `error-unwinding`).
                    (
                        prism_runtime::unwind::SHADOW_HEAD_SYMBOL,
                        std::ptr::addr_of!(prism_runtime::unwind::prism_rt_shadow_head)
                            .cast::<u8>(),
                    ),
                    // The descriptors of boxes, whose addresses tests compare with (D3 of
                    // `uniform-words`), inside their `SingleInterfaceDescriptor` records (D17 of
                    // `kotlin-collections`).
                    (
                        prism_runtime::LONG_DESCRIPTOR_SYMBOL,
                        (prism_runtime::long_descriptor() as *const prism_object::TypeDescriptor)
                            .cast::<u8>(),
                    ),
                    (
                        prism_runtime::DOUBLE_DESCRIPTOR_SYMBOL,
                        (prism_runtime::double_descriptor() as *const prism_object::TypeDescriptor)
                            .cast::<u8>(),
                    ),
                    // The descriptor of every string, which a literal's header names (D7 of
                    // `strings-as-objects`), with its `Comparable` directory.
                    (
                        prism_runtime::STRING_DESCRIPTOR_SYMBOL,
                        (prism_runtime::string_descriptor() as *const prism_object::TypeDescriptor)
                            .cast::<u8>(),
                    ),
                    // The descriptor of every static `KProperty` object emitted for `by`
                    // declarations (D4 of `property-delegation`), with its `KProperty` directory.
                    (
                        prism_runtime::KPROPERTY_DESCRIPTOR_SYMBOL,
                        (prism_runtime::kproperty_descriptor()
                            as *const prism_object::TypeDescriptor)
                            .cast::<u8>(),
                    ),
                    // The descriptor of compact `prism::RuntimeError` records, which generated
                    // `catch` clauses compare against to distinguish runtime errors from thrown
                    // `Throwable` objects (D4 of `exceptions-surface`).
                    (
                        prism_runtime::ERROR_DESCRIPTOR_SYMBOL,
                        (prism_runtime::error_descriptor() as *const prism_object::TypeDescriptor)
                            .cast::<u8>(),
                    ),
                    // The descriptors of 24-byte cells for captured reassigned `var`s (D6 of
                    // `shared-function-values`).
                    (
                        prism_runtime::SCALAR_CELL_DESCRIPTOR_SYMBOL,
                        (prism_runtime::scalar_cell_descriptor()
                            as *const prism_object::TypeDescriptor)
                            .cast::<u8>(),
                    ),
                    (
                        prism_runtime::WORD_CELL_DESCRIPTOR_SYMBOL,
                        (prism_runtime::word_cell_descriptor()
                            as *const prism_object::TypeDescriptor)
                            .cast::<u8>(),
                    ),
                    // The descriptor of 24-byte weak cells (`weak-references` D1).
                    (
                        prism_runtime::WEAK_CELL_DESCRIPTOR_SYMBOL,
                        (prism_runtime::weak_cell_descriptor()
                            as *const prism_object::TypeDescriptor)
                            .cast::<u8>(),
                    ),
                ]),
        );
        let resolved: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        let lookup_resolved = Arc::clone(&resolved);
        let lookup_table = Arc::clone(&table);
        builder.symbol_lookup_fn(Box::new(move |name| {
            let resolved = lookup_resolved
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(name)
                .copied();
            if let Some(address) = resolved {
                return Some(address as *const u8);
            }
            slot_owner(name)
                .map(|symbol| lookup_table.slot(symbol).cast::<u8>())
                .or_else(|| crate::externals::foreign_address(name))
        }));
        Ok(Self {
            table,
            values,
            module: JITModule::new(builder),
            large: large_function_isa()?,
            resolved,
            defined: Vec::new(),
            stored: Vec::new(),
            type_ids: Vec::new(),
            enum_ids: HashMap::new(),
            value_keys: ValueKeys::new(),
            units: Vec::new(),
            layouts: HashMap::new(),
            cells: Vec::new(),
            base_cells: Vec::new(),
            sized_descriptors: Vec::new(),
            emit_trace_fields: false,
            trace_table_ids: HashMap::new(),
            linked_trace_tables: Vec::new(),
            compiled_functions: 0,
        })
    }

    /// Controls whether units compiled by this linker emit `TraceFieldTable` property/capture
    /// metadata beside descriptors (D4 of `cycle-reports`). Off by default.
    pub fn set_emit_trace_fields(&mut self, on: bool) {
        self.emit_trace_fields = on;
    }

    /// Keys the storage of the values defined from now on by their initializers' hashes.
    pub fn set_value_keys(&mut self, keys: ValueKeys) {
        self.value_keys = keys;
    }

    /// The number of functions Cranelift compiled for this load: zero when every unit came
    /// from the build cache.
    pub fn compiled_functions(&self) -> usize {
        self.compiled_functions
    }

    /// Lowers `file`, which passed [`crate::check_file`], into its code unit, compiles its
    /// functions and defines them.
    pub fn add_file(&mut self, file: &MirFile) -> Result<(), BackendError> {
        let artifact = self.compile_unit(file, &file.module)?;
        self.define_checked(&file.module, &artifact)
    }

    /// Lowers the instance unit `instance`, which passed [`crate::check_instances`], under its
    /// symbol, compiles its function, which gets its own slot, and its glue (D3 of
    /// `monomorphization`), and defines them.
    pub fn add_instance(&mut self, instance: &InstanceUnit) -> Result<(), BackendError> {
        let artifact = self.compile_instance(instance)?;
        self.define_checked(&instance.symbol, &artifact)
    }

    /// The artifact of the instance unit `instance`, compiled but not defined.
    pub fn compile_instance(
        &mut self,
        instance: &InstanceUnit,
    ) -> Result<UnitArtifact, BackendError> {
        self.compile_unit(&instance.file, &instance.symbol)
    }

    /// Defines `artifact`, round-tripping it through its encoding first in debug builds, so
    /// that every test exercises the codec (D8 of `instance-cache`).
    fn define_checked(&mut self, unit: &str, artifact: &UnitArtifact) -> Result<(), BackendError> {
        #[cfg(debug_assertions)]
        if let Some(bytes) = artifact.encode() {
            let decoded = UnitArtifact::decode(&bytes).expect("an encoded artifact decodes");
            assert_eq!(
                &decoded, artifact,
                "an artifact round-trips through its encoding"
            );
            return self.define_artifact(unit, &decoded);
        }
        self.define_artifact(unit, artifact)
    }

    /// Lowers `file` into its code unit under the unit name `unit_name` and compiles each of
    /// its functions with Cranelift, with the large-function ISA when [`is_large`] holds, into
    /// a relocatable artifact. Nothing is defined in the module: its symbols are declared, and
    /// the relocations name their targets by those declarations' names.
    pub fn compile_unit(
        &mut self,
        file: &MirFile,
        unit_name: &str,
    ) -> Result<UnitArtifact, BackendError> {
        let mut recording = RecordingModule {
            inner: &mut self.module,
            data: Vec::new(),
        };
        let unit =
            CodeUnit::lower_named_with(file, unit_name, &mut recording, self.emit_trace_fields)?;
        let data = std::mem::take(&mut recording.data);
        let mut artifact = ArtifactBuilder::new(&self.module);
        let mut context = self.module.make_context();
        let glue = unit.glue.into_iter().map(|function| (function, false));
        for (function, has_slot) in unit
            .functions
            .into_iter()
            .map(|function| (function, true))
            .chain(glue)
        {
            context.func = function.function;
            let compiled = compile_function(self.module.isa(), &*self.large, &mut context)
                .map_err(|error| {
                    BackendError::new(format!("compiling {}: {:?}", function.symbol, error))
                })?;
            self.compiled_functions += 1;
            artifact.function(
                function.id,
                has_slot,
                function.contract,
                compiled,
                &context.func,
            )?;
            self.module.clear_context(&mut context);
        }
        for (id, description) in &data {
            artifact.data(*id, description)?;
        }
        artifact.finish(
            unit.values,
            unit.layouts,
            unit.offset_cells,
            unit.base_cells,
            unit.sized_descriptors,
            unit.trace_tables,
            unit.type_claims,
            unit.type_ids,
        )
    }

    /// Defines every function and data object of `artifact`, the unit `unit`, in the load:
    /// declares each of its symbols with its linkage and signature, maps its relocations back to
    /// the module's ids, and defines the code and data from their bytes. Each function with a
    /// slot is given the slot its contract selects ([`FunctionTable::slot_for`]), and each value
    /// the storage its key selects; they are filled and made current by [`Linker::link`], or by
    /// applying [`Linker::prepare`]'s reload.
    ///
    /// A descriptor that asks for a type id ([`UnitArtifact::type_ids`]) is given the id the
    /// runtime's registry has for its fingerprint, whose tag is written into the bytes
    /// defined here, never into the artifact (D14 of `uniform-words`): this is the one path of
    /// fresh and cached units, so both get the id the same way. The registry learns which
    /// descriptor describes the id when the load becomes current.
    pub fn define_artifact(
        &mut self,
        unit: &str,
        artifact: &UnitArtifact,
    ) -> Result<(), BackendError> {
        let mut ids: HashMap<&str, FuncOrDataId> = HashMap::new();
        for declaration in &artifact.declarations {
            let id = match declaration {
                Declaration::Function {
                    name,
                    linkage,
                    signature,
                } => FuncOrDataId::Func(self.module.declare_function(name, *linkage, signature)?),
                Declaration::Data {
                    name,
                    linkage,
                    writable,
                    tls,
                } => FuncOrDataId::Data(self.module.declare_data(name, *linkage, *writable, *tls)?),
            };
            ids.insert(declaration.name(), id);
        }
        let function_id = |name: &str| match ids.get(name) {
            Some(FuncOrDataId::Func(id)) => Ok(*id),
            _ => Err(BackendError::new(format!(
                "{} is not a declared function",
                name
            ))),
        };
        let data_id = |name: &str| match ids.get(name) {
            Some(FuncOrDataId::Data(id)) => Ok(*id),
            _ => Err(BackendError::new(format!(
                "{} is not a declared data object",
                name
            ))),
        };
        // The ids of classes and interfaces the unit holds are claimed first, so that a unit
        // whose ids collide runs no code (D7 of `interfaces-and-inheritance`).
        for (id, name) in &artifact.type_claims {
            if let Err(owner) = prism_runtime::type_registry::claim(*id, name) {
                return Err(BackendError::new(format!(
                    "the types {} and {} have the same id {:#018x}, derived from their names: rename one of them",
                    owner, name, id
                )));
            }
        }
        let mut asking: BTreeSet<&str> = artifact.type_ids.iter().map(String::as_str).collect();
        let mut references: BTreeSet<String> = BTreeSet::new();
        for function in &artifact.functions {
            let id = function_id(&function.name)?;
            let relocations = function
                .relocations
                .iter()
                .map(|relocation| {
                    let name = match &relocation.target {
                        RelocationTarget::Function(name) => {
                            ModuleRelocTarget::user(0, function_id(name)?.as_u32())
                        }
                        RelocationTarget::Data(name) => {
                            if let Some(symbol) = slot_owner(name) {
                                references.insert(symbol.to_string());
                            }
                            ModuleRelocTarget::user(1, data_id(name)?.as_u32())
                        }
                        RelocationTarget::LibCall(name) => {
                            ModuleRelocTarget::LibCall(name.parse().map_err(|()| {
                                BackendError::new(format!("unknown library call {}", name))
                            })?)
                        }
                        RelocationTarget::FunctionOffset(name, offset) => {
                            ModuleRelocTarget::FunctionOffset(function_id(name)?, *offset)
                        }
                    };
                    Ok(ModuleReloc {
                        offset: relocation.offset,
                        kind: relocation.kind,
                        name,
                        addend: relocation.addend,
                    })
                })
                .collect::<Result<Vec<ModuleReloc>, BackendError>>()?;
            self.module
                .define_function_bytes(id, function.alignment, &function.code, &relocations)
                .map_err(|error| {
                    BackendError::new(format!("defining {}: {:?}", function.name, error))
                })?;
            // Glue is called directly within its unit and has no slot.
            if function.has_slot {
                // The mapping changes only when the load is applied, so the symbol's slot is
                // still the one a split retires.
                let previous = self.table.slot(&function.name);
                let (slot, change) = self.table.slot_for(&function.name, function.contract);
                if change == SlotChange::Split {
                    self.resolve(slot_symbol(&function.name), slot as usize);
                }
                self.defined.push(DefinedFunction {
                    symbol: function.name.clone(),
                    id,
                    slot,
                    contract: function.contract,
                    change,
                    retired: (change == SlotChange::Split).then_some(previous),
                });
            }
        }
        let sized: HashMap<&str, &SizedDescriptor> = artifact
            .sized_descriptors
            .iter()
            .map(|descriptor| (descriptor.name.as_str(), descriptor))
            .collect();
        let mut trace_table_records: HashMap<&str, &TraceTableRecord> = HashMap::new();
        for record in &artifact.trace_tables {
            let id = data_id(&record.name)?;
            self.trace_table_ids.insert(record.class.clone(), id);
            if record.base.is_some() {
                trace_table_records.insert(record.name.as_str(), record);
            }
        }
        for object in &artifact.data {
            let id = data_id(&object.name)?;
            let mut description = DataDescription::new();
            match &object.contents {
                DataContents::Bytes(bytes) if asking.remove(object.name.as_str()) => {
                    let (type_id, tagged) = tagged_descriptor(&object.name, bytes)?;
                    self.type_ids.push((type_id, id));
                    if let Some(name) = enum_class_of_descriptor(&object.name) {
                        self.enum_ids.insert(name.to_string(), type_id);
                    }
                    description.define(tagged.into_boxed_slice());
                }
                DataContents::Bytes(bytes) => description.define(bytes.clone().into_boxed_slice()),
                DataContents::Zeros(size) => description.define_zeroinit(*size),
            }
            if let Some(alignment) = object.alignment {
                description.set_align(alignment);
            }
            for relocation in &object.relocations {
                match &relocation.target {
                    RelocationTarget::Function(name) => {
                        let target = description.import_function(ModuleRelocTarget::user(
                            0,
                            function_id(name)?.as_u32(),
                        ));
                        description.write_function_addr(relocation.offset, target);
                    }
                    RelocationTarget::Data(name) => {
                        if let Some(symbol) = slot_owner(name) {
                            references.insert(symbol.to_string());
                        }
                        let target = description.import_global_value(ModuleRelocTarget::user(
                            1,
                            data_id(name)?.as_u32(),
                        ));
                        description.write_data_addr(relocation.offset, target, relocation.addend);
                    }
                    RelocationTarget::LibCall(_) | RelocationTarget::FunctionOffset(..) => {
                        return Err(BackendError::new(format!(
                            "a relocation of data object {} names no function or data object",
                            object.name
                        )))
                    }
                }
            }
            // A descriptor below another unit's class is defined with its size when every
            // layout of the load is known (D13 of `interfaces-and-inheritance`).
            if let Some(descriptor) = sized.get(object.name.as_str()) {
                self.sized_descriptors.push((
                    id,
                    description,
                    (*descriptor).clone(),
                    unit.to_string(),
                ));
                continue;
            }
            if let Some(record) = trace_table_records.get(object.name.as_str()) {
                self.linked_trace_tables.push((
                    id,
                    description,
                    (*record).clone(),
                    unit.to_string(),
                ));
                continue;
            }
            self.module.define_data(id, &description)?;
        }
        if let Some(name) = artifact.sized_descriptors.iter().find(|descriptor| {
            !artifact
                .data
                .iter()
                .any(|object| object.name == descriptor.name)
        }) {
            return Err(BackendError::new(format!(
                "the unit {} sizes the descriptor {}, which it does not define",
                unit, name.name
            )));
        }
        if let Some(name) = asking.first() {
            return Err(BackendError::new(format!(
                "{} asks for a type id and is not a type descriptor of the unit {}",
                name, unit
            )));
        }
        // The layouts the unit gives, and the cells it asks the load to fill (D18 of
        // `classes`).
        for layout in &artifact.layouts {
            self.layouts.insert(layout.class.clone(), layout.clone());
        }
        for cell in &artifact.offset_cells {
            self.cells
                .push((data_id(&cell.name)?, cell.clone(), unit.to_string()));
        }
        for cell in &artifact.base_cells {
            self.base_cells
                .push((data_id(&cell.name)?, cell.clone(), unit.to_string()));
        }
        for value in &artifact.values {
            let key = value_key(
                &value.symbol,
                &value.type_fingerprint,
                self.value_keys.get(&value.symbol),
            );
            let stored = self.values.storage_for(value, key);
            self.resolve(format!("{}#storage", value.symbol), stored.storage);
            self.resolve(format!("{}#state", value.symbol), stored.state);
            self.stored.push((value.symbol.clone(), stored));
        }
        self.units.push((unit.to_string(), references));
        Ok(())
    }

    /// The layout of `class`, `<module>::<Class>`: of this load, or the running program's.
    fn class_layout(&self, class: &str) -> Option<ClassLayout> {
        match self.layouts.get(class) {
            Some(layout) => Some(layout.clone()),
            None => self.table.layout(class),
        }
    }

    /// Where the own part of a subclass of `class` starts in its objects' contents: the size
    /// of `class`'s contents rounded up to 8, which is its own part's size after its own base,
    /// down its hierarchy (D13 of `interfaces-and-inheritance`). `unit` asks for it, for the
    /// error when no unit of the program gives a layout of the hierarchy.
    fn base_of(&self, class: &str, unit: &str) -> Result<u32, BackendError> {
        let mut current = class.to_string();
        let mut chain: Vec<String> = Vec::new();
        let mut sizes: Vec<u32> = Vec::new();
        loop {
            let layout = self.class_layout(&current).ok_or_else(|| {
                BackendError::new(format!(
                    "the unit {} extends the class {}, whose layout no unit of the program gives",
                    unit, current
                ))
            })?;
            sizes.push(layout.size);
            chain.push(current.clone());
            match layout.base {
                Some(base) if chain.contains(&base) => {
                    return Err(BackendError::new(format!(
                        "the layouts of {} form a cycle of superclasses",
                        class
                    )))
                }
                // The own part of `current` starts at its base's size rounded up to 8.
                Some(base) => {
                    current = base;
                }
                None => break,
            }
        }
        // From the root down, each own part starts at the size above it rounded up to 8.
        let total = sizes
            .iter()
            .rev()
            .fold(0, |above, size| round_up_to_eight(above) + size);
        Ok(round_up_to_eight(total))
    }

    /// Resolves `name` to `address` in this load, ahead of the table.
    fn resolve(&self, name: String, address: usize) {
        self.resolved
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(name, address);
    }

    /// Finalizes the load, resolving every slot, value and runtime symbol, and gives the writes
    /// that make it current.
    fn finalize(&mut self) -> Result<ReloadWrites, BackendError> {
        // Each base cell holds where the own part of a subclass of its class starts: the size
        // of the class's contents, rounded up to 8, from the layouts of its hierarchy (D13 of
        // `interfaces-and-inheritance`).
        for (id, cell, unit) in std::mem::take(&mut self.base_cells) {
            let base = self.base_of(&cell.class, &unit)?;
            let mut description = DataDescription::new();
            description.define(base.to_le_bytes().to_vec().into_boxed_slice());
            description.set_align(4);
            self.module.define_data(id, &description)?;
        }
        // A descriptor below another unit's class is sized as its base plus its own part.
        for (id, mut description, descriptor, unit) in std::mem::take(&mut self.sized_descriptors) {
            let size = u64::from(self.base_of(&descriptor.base, &unit)? + descriptor.size).max(1);
            match &mut description.init {
                cranelift_module::Init::Bytes { contents } => {
                    let at = descriptor.offset as usize;
                    contents
                        .get_mut(at..at + 8)
                        .ok_or_else(|| {
                            BackendError::new(format!(
                                "the size of the descriptor {} is outside it",
                                descriptor.name
                            ))
                        })?
                        .copy_from_slice(&size.to_le_bytes());
                }
                _ => {
                    return Err(BackendError::new(format!(
                        "the descriptor {} has no bytes",
                        descriptor.name
                    )))
                }
            }
            self.module.define_data(id, &description)?;
        }
        // A subclass's `TraceFieldTable` below another unit's class: patch `base_offset` from
        // the base class's layout and link `super_table` when the base class also carries one.
        for (id, mut description, record, unit) in std::mem::take(&mut self.linked_trace_tables) {
            let base_name = record
                .base
                .as_deref()
                .expect("linked trace tables have a foreign base");
            let base_offset = self.base_of(base_name, &unit)?;
            match &mut description.init {
                cranelift_module::Init::Bytes { contents } => {
                    let at = prism_object::TRACE_FIELD_TABLE_BASE_OFFSET_OFFSET;
                    contents
                        .get_mut(at..at + 4)
                        .ok_or_else(|| {
                            BackendError::new(format!(
                                "the trace table {} is too short for base_offset",
                                record.name
                            ))
                        })?
                        .copy_from_slice(&base_offset.to_le_bytes());
                    if !self.trace_table_ids.contains_key(base_name) {
                        if let Some(super_addr) = self.table.trace_table(base_name) {
                            contents[0..8].copy_from_slice(&(super_addr as u64).to_le_bytes());
                        }
                    }
                }
                _ => {
                    return Err(BackendError::new(format!(
                        "the trace table {} has no bytes",
                        record.name
                    )))
                }
            }
            if let Some(&super_id) = self.trace_table_ids.get(base_name) {
                let target =
                    description.import_global_value(ModuleRelocTarget::user(1, super_id.as_u32()));
                description.write_data_addr(
                    prism_object::TRACE_FIELD_TABLE_SUPER_TABLE_OFFSET as u32,
                    target,
                    0,
                );
            }
            self.module.define_data(id, &description)?;
        }
        // Each offset cell holds the offset its property has in the layout of the unit that
        // declares the class: one of this load, or the running program's (D18 of `classes`),
        // after the base of the class when it has one.
        for (id, cell, unit) in std::mem::take(&mut self.cells) {
            let layout = match self.layouts.get(&cell.class) {
                Some(layout) => Some(layout.clone()),
                None => self.table.layout(&cell.class),
            };
            let base = match layout.as_ref().and_then(|layout| layout.base.clone()) {
                Some(base) => self.base_of(&base, &unit)?,
                None => 0,
            };
            let offset = layout
                .as_ref()
                .and_then(|layout| {
                    layout
                        .offsets
                        .iter()
                        .find(|(property, _)| *property == cell.property)
                })
                .map(|(_, offset)| *offset + base)
                .ok_or_else(|| {
                    BackendError::new(format!(
                        "the unit {} reads the property '{}' of the class {}, whose layout no unit of the program gives",
                        unit, cell.property, cell.class
                    ))
                })?;
            let mut description = DataDescription::new();
            description.define(offset.to_le_bytes().to_vec().into_boxed_slice());
            description.set_align(4);
            self.module.define_data(id, &description)?;
        }
        self.module.finalize_definitions()?;
        let mut writes = ReloadWrites::new(Arc::clone(&self.table), Arc::clone(&self.values));
        for layout in self.layouts.values() {
            writes.layout(layout.clone());
        }
        for (name, id) in &self.enum_ids {
            writes.enum_id(name.clone(), *id);
        }
        for function in &self.defined {
            let address = self.module.get_finalized_function(function.id);
            writes.slot(
                function.symbol.clone(),
                function.slot,
                address,
                function.contract,
            );
        }
        for (symbol, stored) in &self.stored {
            writes.value(symbol.clone(), *stored);
        }
        for (type_id, data) in &self.type_ids {
            let (address, _) = self.module.get_finalized_data(*data);
            writes.descriptor(*type_id, address.cast());
        }
        for (class, data) in &self.trace_table_ids {
            let (address, _) = self.module.get_finalized_data(*data);
            writes.trace_table(class.clone(), address as usize);
        }
        Ok(writes)
    }

    /// Finalizes the first load of a program and makes it current: writes the address of each
    /// defined function into its slot and maps every symbol and value of the load.
    pub fn link(mut self) -> Result<Program, BackendError> {
        let writes = self.finalize()?;
        let published = writes.descriptors();
        writes.apply();
        let units = std::mem::take(&mut self.units);
        let live = LiveProgram::new(self.table, self.values, self.module, units, published);
        Ok(Program::new(live))
    }

    /// Finalizes a later load over the program's tables without writing any slot: the reload
    /// it gives is applied on the program thread ([`PreparedReload`]).
    pub fn prepare(mut self) -> Result<PreparedReload, BackendError> {
        // The classes whose objects the running program lays out otherwise (D20 of
        // `classes`), in name order.
        let mut changed_layouts: Vec<String> = self
            .layouts
            .values()
            .filter(|layout| {
                self.table
                    .layout(&layout.class)
                    .is_some_and(|live| live.fingerprint != layout.fingerprint)
            })
            .map(|layout| layout.class.clone())
            .collect();
        changed_layouts.sort();
        // The classes whose tables the reload changes (D20 of `interfaces-and-inheritance`):
        // another superclass, position, filler or entry, or a filler whose contract changes,
        // which splits its slot; a class whose layout changes is named once, for its layout.
        let split: BTreeSet<&str> = self
            .defined
            .iter()
            .filter(|function| function.change == SlotChange::Split)
            .map(|function| function.symbol.as_str())
            .collect();
        let mut changed_tables: BTreeSet<String> = BTreeSet::new();
        for live in self.table.layouts() {
            let current = self.layouts.get(&live.class).unwrap_or(&live);
            let retabled = self.layouts.contains_key(&live.class) && current.tables != live.tables;
            let reconvened = current
                .fillers
                .iter()
                .any(|filler| split.contains(filler.as_str()));
            if (retabled || reconvened) && !changed_layouts.contains(&live.class) {
                changed_tables.insert(live.class.clone());
            }
        }
        let changed_tables: Vec<String> = changed_tables.into_iter().collect();
        // The enum classes whose entries the reload changes (D16 of `data-enum-sealed`): their
        // descriptors' fingerprints cover the entries in order, so another list is another
        // id. The program holds ordinals that the new code would read as other entries.
        let mut changed_enums: Vec<String> = self
            .enum_ids
            .iter()
            .filter(|(name, id)| self.table.enum_id(name).is_some_and(|live| live != **id))
            .map(|(name, _)| name.clone())
            .collect();
        changed_enums.sort();
        let writes = self.finalize()?;
        // A restart function splits only with its composable, whose
        // own note says so (D8 of `compose-hot-reload`).
        let splits = self
            .defined
            .iter()
            .filter(|function| function.change == SlotChange::Split)
            .filter(|function| {
                !function.symbol.ends_with("#restart")
                    && !function.symbol.ends_with("#root-content")
            })
            .map(|function| {
                let kind = if function.symbol.contains("#closure") {
                    SlotKind::Closure
                } else {
                    SlotKind::Function
                };
                (function.symbol.clone(), kind)
            })
            .collect();
        let retired = self
            .defined
            .iter()
            .filter_map(|function| function.retired)
            .map(|slot| slot as usize)
            .collect();
        let renames = self.renamed_overloads();
        Ok(PreparedReload::new(
            writes,
            splits,
            renames,
            retired,
            self.module,
            self.units,
            changed_layouts,
            changed_tables,
            changed_enums,
        ))
    }

    /// The functions this load names anew because their name became overloaded, or stopped
    /// being (D14 of `overloads`): each pair is the symbol that had the code and the symbol
    /// the load defines in its place, of the same contract, the old one no longer defined.
    /// Code already running keeps calling the old symbol's slot.
    fn renamed_overloads(&self) -> Vec<(String, String)> {
        let defined: std::collections::HashSet<&str> = self
            .defined
            .iter()
            .map(|function| function.symbol.as_str())
            .collect();
        let mut renames = Vec::new();
        for function in &self.defined {
            if function.change != SlotChange::New || function.symbol.contains('#') {
                continue;
            }
            let Some(contract) = function.contract else {
                continue;
            };
            match overload_base(&function.symbol) {
                Some(base) => {
                    if !defined.contains(base) && self.table.contract(base) == Some(contract) {
                        renames.push((base.to_string(), function.symbol.clone()));
                    }
                }
                None => {
                    let previous = self.table.overloads_of(&function.symbol).into_iter().find(
                        |(symbol, other)| !defined.contains(symbol.as_str()) && *other == contract,
                    );
                    if let Some((symbol, _)) = previous {
                        renames.push((symbol, function.symbol.clone()));
                    }
                }
            }
        }
        renames
    }
}

/// The bytes to define for the type descriptor `name`, which asks for a type id and whose
/// bytes in its artifact are `bytes`: the same bytes with the tag of the id the runtime's
/// registry has for the descriptor's fingerprint, and that id (D14 of `uniform-words`). The
/// artifact's own bytes are not touched, and their tag word must be 0: an id is the process's.
/// The enum class `<module>::<Enum>` whose descriptor the data object `name`,
/// `<unit>#enum(<module>::<Enum>)`, is (D9 of `data-enum-sealed`).
fn enum_class_of_descriptor(name: &str) -> Option<&str> {
    let (_, rest) = name.split_once("#enum(")?;
    rest.strip_suffix(')')
}

fn tagged_descriptor(name: &str, bytes: &[u8]) -> Result<(u32, Vec<u8>), BackendError> {
    use prism_runtime::TypeDescriptor;
    const FINGERPRINT: usize = std::mem::offset_of!(TypeDescriptor, fingerprint);
    const TAG: usize = std::mem::offset_of!(TypeDescriptor, tag);
    // An enum class's descriptor is followed by its table (D9 of `data-enum-sealed`).
    if bytes.len() < std::mem::size_of::<TypeDescriptor>() {
        return Err(BackendError::new(format!(
            "{} asks for a type id and is not a type descriptor: it has {} bytes",
            name,
            bytes.len()
        )));
    }
    if bytes[TAG..][..4] != [0; 4] {
        return Err(BackendError::new(format!(
            "{} asks for a type id and already has a tag in its artifact",
            name
        )));
    }
    let fingerprint: [u8; 32] = bytes[FINGERPRINT..][..32]
        .try_into()
        .expect("a fingerprint is 32 bytes");
    let type_id = prism_runtime::type_registry::type_id(&fingerprint);
    let mut tagged = bytes.to_vec();
    tagged[TAG..][..4].copy_from_slice(&prism_runtime::word_layout::tag(type_id).to_le_bytes());
    Ok((type_id, tagged))
}

/// A module that forwards every declaration to `inner` and records the data objects a unit
/// defines instead of defining them, so that [`Linker::compile_unit`] can put them in the unit's
/// artifact.
struct RecordingModule<'m> {
    inner: &'m mut JITModule,
    data: Vec<(DataId, DataDescription)>,
}

impl Module for RecordingModule<'_> {
    fn isa(&self) -> &dyn TargetIsa {
        self.inner.isa()
    }

    fn declarations(&self) -> &ModuleDeclarations {
        self.inner.declarations()
    }

    fn declare_function(
        &mut self,
        name: &str,
        linkage: Linkage,
        signature: &ir::Signature,
    ) -> ModuleResult<FuncId> {
        self.inner.declare_function(name, linkage, signature)
    }

    fn declare_anonymous_function(&mut self, signature: &ir::Signature) -> ModuleResult<FuncId> {
        self.inner.declare_anonymous_function(signature)
    }

    fn declare_data(
        &mut self,
        name: &str,
        linkage: Linkage,
        writable: bool,
        tls: bool,
    ) -> ModuleResult<DataId> {
        self.inner.declare_data(name, linkage, writable, tls)
    }

    fn declare_anonymous_data(&mut self, writable: bool, tls: bool) -> ModuleResult<DataId> {
        self.inner.declare_anonymous_data(writable, tls)
    }

    fn define_function_with_control_plane(
        &mut self,
        _: FuncId,
        _: &mut Context,
        _: &mut ControlPlane,
    ) -> ModuleResult<()> {
        Err(compiled_into_artifact())
    }

    fn define_function_bytes(
        &mut self,
        _: FuncId,
        _: u64,
        _: &[u8],
        _: &[ModuleReloc],
    ) -> ModuleResult<()> {
        Err(compiled_into_artifact())
    }

    fn define_data(&mut self, id: DataId, data: &DataDescription) -> ModuleResult<()> {
        self.data.push((id, data.clone()));
        Ok(())
    }
}

/// The error of defining a function while a unit is lowered: [`CodeUnit::lower_named`] never
/// does, since a unit's functions are compiled into its artifact.
fn compiled_into_artifact() -> cranelift_module::ModuleError {
    cranelift_module::ModuleError::InvalidImportDefinition(
        "a unit's functions are compiled into its artifact".to_string(),
    )
}

/// Builds a [`UnitArtifact`] from compiled functions and recorded data, naming every id the
/// unit refers to by its declaration in `module`.
struct ArtifactBuilder<'m> {
    module: &'m JITModule,
    declarations: Vec<Declaration>,
    declared: HashMap<FuncOrDataId, ()>,
    functions: Vec<CompiledFunction>,
    data: Vec<DataObject>,
}

impl<'m> ArtifactBuilder<'m> {
    fn new(module: &'m JITModule) -> Self {
        Self {
            module,
            declarations: Vec::new(),
            declared: HashMap::new(),
            functions: Vec::new(),
            data: Vec::new(),
        }
    }

    /// The name of the function `id`, declared in the artifact.
    fn function_name(&mut self, id: FuncId) -> Result<String, BackendError> {
        let declaration = self.module.declarations().get_function_decl(id);
        let name = declaration
            .name
            .clone()
            .ok_or_else(|| BackendError::new("an anonymous function"))?;
        if self.declared.insert(FuncOrDataId::Func(id), ()).is_none() {
            self.declarations.push(Declaration::Function {
                name: name.clone(),
                linkage: declaration.linkage,
                signature: declaration.signature.clone(),
            });
        }
        Ok(name)
    }

    /// The name of the data object `id`, declared in the artifact.
    fn data_name(&mut self, id: DataId) -> Result<String, BackendError> {
        let declaration = self.module.declarations().get_data_decl(id);
        let name = declaration
            .name
            .clone()
            .ok_or_else(|| BackendError::new("an anonymous data object"))?;
        if self.declared.insert(FuncOrDataId::Data(id), ()).is_none() {
            self.declarations.push(Declaration::Data {
                name: name.clone(),
                linkage: declaration.linkage,
                writable: declaration.writable,
                tls: declaration.tls,
            });
        }
        Ok(name)
    }

    /// The symbolic target of the module's relocation target `target`.
    fn target(&mut self, target: &ModuleRelocTarget) -> Result<RelocationTarget, BackendError> {
        Ok(match target {
            ModuleRelocTarget::User {
                namespace: 0,
                index,
            } => RelocationTarget::Function(self.function_name(FuncId::from_u32(*index))?),
            ModuleRelocTarget::User {
                namespace: 1,
                index,
            } => RelocationTarget::Data(self.data_name(DataId::from_u32(*index))?),
            ModuleRelocTarget::LibCall(libcall) => RelocationTarget::LibCall(libcall.to_string()),
            ModuleRelocTarget::FunctionOffset(id, offset) => {
                RelocationTarget::FunctionOffset(self.function_name(*id)?, *offset)
            }
            ModuleRelocTarget::User { .. } | ModuleRelocTarget::KnownSymbol(_) => {
                return Err(BackendError::new(format!(
                    "a relocation to {} has no name",
                    target
                )))
            }
        })
    }

    /// Records the compiled function `id`, whose IR is `function`.
    fn function(
        &mut self,
        id: FuncId,
        has_slot: bool,
        contract: Option<ContentHash>,
        compiled: CompiledCode,
        function: &ir::Function,
    ) -> Result<(), BackendError> {
        let name = self.function_name(id)?;
        let relocations = compiled
            .relocations
            .iter()
            .map(|relocation| {
                let module_relocation = ModuleReloc::from_mach_reloc(relocation, function, id);
                Ok(Relocation {
                    offset: module_relocation.offset,
                    kind: module_relocation.kind,
                    addend: module_relocation.addend,
                    target: self.target(&module_relocation.name)?,
                })
            })
            .collect::<Result<Vec<Relocation>, BackendError>>()?;
        self.functions.push(CompiledFunction {
            name,
            has_slot,
            contract,
            alignment: compiled.alignment,
            code: compiled.code,
            relocations,
        });
        Ok(())
    }

    /// Records the data object `id` the unit defined as `description`.
    fn data(&mut self, id: DataId, description: &DataDescription) -> Result<(), BackendError> {
        let name = self.data_name(id)?;
        let contents = match &description.init {
            Init::Bytes { contents } => DataContents::Bytes(contents.to_vec()),
            Init::Zeros { size } => DataContents::Zeros(*size),
            Init::Uninitialized => {
                return Err(BackendError::new(format!("{} is not initialized", name)))
            }
        };
        let pointer = self.module.isa().pointer_bytes();
        let pointer_reloc = if pointer == 8 {
            Reloc::Abs8
        } else {
            Reloc::Abs4
        };
        let relocations = description
            .all_relocs(pointer_reloc)
            .map(|relocation| {
                Ok(Relocation {
                    offset: relocation.offset,
                    kind: relocation.kind,
                    addend: relocation.addend,
                    target: self.target(&relocation.name)?,
                })
            })
            .collect::<Result<Vec<Relocation>, BackendError>>()?;
        self.data.push(DataObject {
            name,
            alignment: description.align,
            contents,
            relocations,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        mut self,
        values: Vec<ValueRecord>,
        layouts: Vec<ClassLayout>,
        cells: Vec<(DataId, OffsetCell)>,
        base_cells: Vec<(DataId, BaseCell)>,
        sized_descriptors: Vec<SizedDescriptor>,
        trace_tables: Vec<TraceTableRecord>,
        type_claims: Vec<(u64, String)>,
        type_ids: Vec<String>,
    ) -> Result<UnitArtifact, BackendError> {
        // A cell is declared by its unit and defined by the load.
        let mut offset_cells = Vec::with_capacity(cells.len());
        for (id, cell) in cells {
            self.data_name(id)?;
            offset_cells.push(cell);
        }
        let mut cells_of_bases = Vec::with_capacity(base_cells.len());
        for (id, cell) in base_cells {
            self.data_name(id)?;
            cells_of_bases.push(cell);
        }
        Ok(UnitArtifact {
            declarations: self.declarations,
            functions: self.functions,
            data: self.data,
            values,
            // The enum classes' descriptors (D9 of `data-enum-sealed`).
            type_ids,
            type_claims,
            layouts,
            offset_cells,
            base_cells: cells_of_bases,
            sized_descriptors,
            trace_tables,
        })
    }
}

/// One function's machine code, compiled but not defined.
pub struct CompiledCode {
    pub alignment: u64,
    pub code: Vec<u8>,
    pub relocations: Vec<FinalizedMachReloc>,
}

/// The bytes of machine code compiled in this process, for measurements (`PRISM_CODE_STATS`).
static COMPILED_BYTES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The bytes of machine code Cranelift compiled in this process so far.
pub fn compiled_code_bytes() -> u64 {
    COMPILED_BYTES.load(std::sync::atomic::Ordering::Relaxed)
}

/// Compiles the function in `context` with `normal`, or with `large`, the single-pass
/// allocator's ISA, when it is large ([`crate::isa::is_large`]), so that compiling one function
/// stays linear in its size however large it is.
#[allow(clippy::result_large_err)]
pub fn compile_function(
    normal: &dyn TargetIsa,
    large: &dyn TargetIsa,
    context: &mut Context,
) -> Result<CompiledCode, cranelift_module::ModuleError> {
    let isa = if is_large(&context.func) {
        large
    } else {
        normal
    };
    context
        .compile(isa, &mut ControlPlane::default())
        .map_err(|error| cranelift_module::ModuleError::Compilation(error.inner))?;
    let compiled = context
        .compiled_code()
        .expect("a function just compiled has code");
    COMPILED_BYTES.fetch_add(
        compiled.code_buffer().len() as u64,
        std::sync::atomic::Ordering::Relaxed,
    );
    Ok(CompiledCode {
        alignment: u64::from(compiled.buffer.alignment),
        code: compiled.code_buffer().to_vec(),
        relocations: compiled.buffer.relocs().to_vec(),
    })
}

/// Compiles the function in `context` ([`compile_function`]) and defines it as `id` in
/// `module` from its bytes. The error is the module's own, as `Module::define_function`'s.
#[allow(clippy::result_large_err)]
pub fn define_function<M: Module>(
    module: &mut M,
    large: &dyn TargetIsa,
    id: FuncId,
    context: &mut Context,
) -> ModuleResult<()> {
    let compiled = compile_function(module.isa(), large, context)?;
    let relocations: Vec<ModuleReloc> = compiled
        .relocations
        .iter()
        .map(|relocation| ModuleReloc::from_mach_reloc(relocation, &context.func, id))
        .collect();
    module.define_function_bytes(id, compiled.alignment, &compiled.code, &relocations)
}

/// `value` rounded up to a multiple of 8.
fn round_up_to_eight(value: u32) -> u32 {
    value.div_ceil(8) * 8
}
