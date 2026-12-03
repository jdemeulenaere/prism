//! One file's code unit (D3 of `codegen-core`): the functions lowered from the file's elaborated
//! MIR alone, its data objects, and its imports of runtime functions and of the slots of the
//! function table.
//!
//! A unit refers to the functions and top-level values of other files, and to its own, only
//! through the slots `<symbol>#slot`, imported as data symbols that the linker resolves. Its own
//! data (the file name and the details of runtime errors, the storage and state of its top-level
//! values) is named after its module, so the units of a program never collide. Each closure of
//! the unit has a descriptor, `<closure symbol>#descriptor`, the type descriptor of its
//! objects followed by its closure table, whose first word is relocated to the closure's slot
//! (D3 of `closures`, D1 of `shared-function-values`), and one that captures nothing has a
//! static object, `<closure symbol>#object`.
//!
//! A top-level value's storage and state belong to the program, not to the unit (D8 of
//! `hot-reload`): the unit imports `<value>#storage` and `<value>#state` as data symbols, which
//! the linker resolves to the program's value table, and lists each value it accesses with its
//! size, alignment and type fingerprint ([`ValueRecord`]). Each function with a slot records the
//! contract of its code ([`crate::contract`]), which decides whether a reload repoints its slot.

use crate::artifact::{
    BaseCell, ClassLayout, OffsetCell, SizedDescriptor, TraceTableRecord, ValueRecord,
};
use crate::contract::{accessor_contract, slot_contract, TypeFingerprints};
use crate::error::BackendError;
use crate::glue::{GlueKind, GlueTable};
use crate::layout::{EnvironmentKind, EnvironmentLayout, LayoutTable, Shape};
use crate::lower::BodyLowering;
use crate::representation::{body_signature, closure_signature, representation, Representation};
use crate::supported::is_compiled;
use crate::symbols::{
    accessor_symbol, descriptor_symbol, function_symbol, initializer_symbol, slot_symbol,
    state_symbol, storage_symbol, symbols_of,
};
use cranelift_codegen::ir::{
    self, condcodes::IntCC, types, AbiParam, Function, InstBuilder, MemFlagsData, UserFuncName,
};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};
use prism_abi::{ContentHash, DeterministicHasher};
use prism_mir::{BodyId, BodyOwner, MirFile};
use prism_runtime::{
    RuntimeType, KPROPERTY_DESCRIPTOR_SYMBOL, STACK_LIMIT_SYMBOL, STRING_DESCRIPTOR_SYMBOL,
};
use prism_typed_tree::{ArenaId, DeclarationPath, NominalId, Type};
use std::collections::HashMap;
use std::rc::Rc;

/// A function of a unit, lowered to Cranelift IR and declared in the module, not yet compiled.
pub struct LoweredFunction {
    pub symbol: String,
    pub id: FuncId,
    pub function: Function,
    /// The contract of its code, for a function with a slot; `None` for glue (D5 of
    /// `hot-reload`).
    pub contract: Option<ContentHash>,
}

/// The code unit of one file, or of one instance of a generic (D3 of `monomorphization`).
pub struct CodeUnit {
    /// The file's module path, or the module of the instance's generic.
    pub module: String,
    /// The unit's name, which prefixes its data and glue: the module for a file's unit, the
    /// instance's symbol for an instance's.
    pub name: String,
    /// Its functions, in body order, each top-level value's accessor after its initializer.
    /// Each has a slot in the function table.
    pub functions: Vec<LoweredFunction>,
    /// The drop and clone glue its functions call, in order of their symbols: local to the unit,
    /// with no slot (D9 of `runtime-strings-and-drops`).
    pub glue: Vec<LoweredFunction>,
    /// The top-level values whose storage it imports, in body order (D8 of `hot-reload`).
    pub values: Vec<ValueRecord>,
    /// The layout of each class the unit's file declares, in class order (D18 of `classes`).
    pub layouts: Vec<ClassLayout>,
    /// The offset cells the unit declared, in order of their names.
    pub offset_cells: Vec<(DataId, OffsetCell)>,
    /// The base cells the unit declared, in order of their names (D13 of
    /// `interfaces-and-inheritance`).
    pub base_cells: Vec<(DataId, BaseCell)>,
    /// The descriptors whose size the linker writes, in order of their names.
    pub sized_descriptors: Vec<SizedDescriptor>,
    /// The `TraceFieldTable` data objects emitted for the unit's classes when cycle reporting
    /// is enabled (D4 of `cycle-reports`). Empty when off.
    pub trace_tables: Vec<TraceTableRecord>,
    /// The ids of the classes and interfaces the unit's code and tables hold, with their
    /// types' names, in id order (D7 of `interfaces-and-inheritance`).
    pub type_claims: Vec<(u64, String)>,
    /// The data objects that are descriptors asking for a type id, by name (D14 of
    /// `uniform-words`): the enum classes' (D9 of `data-enum-sealed`).
    pub type_ids: Vec<String>,
}

/// The values of a top-level `val`'s initialization state byte (D18).
pub(crate) mod state {
    /// The state of zero-initialized storage.
    pub const UNINITIALIZED: i64 = 0;
    pub const INITIALIZING: i64 = 1;
    pub const INITIALIZED: i64 = 2;
    /// Dropped by the allocation check after `main` returned (D13 of `drop-and-clone-hooks`),
    /// written by the runtime.
    pub const DROPPED: i64 = prism_runtime::TOP_LEVEL_VALUE_DROPPED as i64;
}

// The state byte is zero-initialized data, which must read as uninitialized.
const _: () = assert!(state::UNINITIALIZED == 0);

impl CodeUnit {
    /// Lowers every compiled body of `file`, which passed [`crate::check_file`], into functions
    /// declared in `module`, and defines the unit's data objects there.
    pub fn lower<M: Module>(file: &MirFile, module: &mut M) -> Result<CodeUnit, BackendError> {
        Self::lower_named(file, &file.module, module)
    }

    /// [`CodeUnit::lower`] under the unit name `name`, which prefixes the unit's data and glue,
    /// so that the units of one module (its file's and its generics' instances) never collide.
    /// Runtime errors still report the file of `file`'s module.
    pub fn lower_named<M: Module>(
        file: &MirFile,
        name: &str,
        module: &mut M,
    ) -> Result<CodeUnit, BackendError> {
        Self::lower_named_with(file, name, module, false)
    }

    /// [`CodeUnit::lower_named`] with an explicit switch for emitting property/capture name
    /// metadata beside descriptors (`emit_trace_fields`, D4 of `cycle-reports`). When `false`,
    /// zero metadata bytes are emitted.
    pub fn lower_named_with<M: Module>(
        file: &MirFile,
        name: &str,
        module: &mut M,
        emit_trace_fields: bool,
    ) -> Result<CodeUnit, BackendError> {
        // The backend compiles composed MIR alone (D20 of `compose-transform`).
        if !file.phase.is_composed() {
            return Err(BackendError::new(format!(
                "{} reached the backend without being composed",
                file.module
            )));
        }
        let mut context = UnitContext::new(file, name, module, emit_trace_fields)?;
        let mut builder_context = FunctionBuilderContext::new();
        let mut functions = Vec::new();
        for (body_id, body) in file.bodies.iter() {
            if !is_compiled(body) {
                continue;
            }
            let symbol = context.symbol(body_id).to_string();
            // Restart functions are closures too (D19 of
            // `compose-transform`).
            let signature = if body.owner.is_closure() {
                closure_signature(body, context.call_conv, context.pointer)
            } else if body.owner.is_try() {
                crate::representation::try_signature(body, context.call_conv, context.pointer)
            } else {
                body_signature(body, context.call_conv, context.pointer)
            };
            let id = context.declare_function(&symbol, &signature)?;
            let environment = if body.owner.is_closure() {
                context
                    .environment_layout(body_id)
                    .ok()
                    .map(|layout| layout.kind)
            } else {
                None
            };
            // A restart function's contract covers its composable's (D8 of
            // `compose-hot-reload`, adopted by `compose-transform`).
            let restarted = match body.owner {
                BodyOwner::Restart { function } => Some(&file.bodies[function]),
                _ => None,
            };
            let contract = slot_contract(body, environment, restarted, &mut context.fingerprints);
            let mut function =
                Function::with_name_signature(UserFuncName::user(0, id.as_u32()), signature);
            // The count pass, on every body the backend lowers, instances included (D1 of
            // `count-optimizer`), in the run's counting mode.
            // The pass's decisions (lent locals and R3's last-use moves), read in place by the
            // lowering and shadow plan without copying the body; a counted file (`count_file`)
            // carries its own.
            // The runs of the body, which the pass and the lowering both read.
            let continued = prism_mir::counts::continued_blocks(body);
            let counts = if file.phase == prism_mir::MirPhase::Counted {
                prism_mir::counts::BodyCounts::default()
            } else {
                prism_mir::counts::body_counts_in(
                    file,
                    body_id,
                    &continued,
                    prism_mir::counts::run_mode(),
                    prism_mir::counts::run_decisions(),
                )
            };
            BodyLowering::lower(
                &mut context,
                body_id,
                body,
                counts,
                continued,
                &mut function,
                &mut builder_context,
            )?;
            functions.push(LoweredFunction {
                symbol,
                id,
                function,
                contract: Some(contract),
            });
            if let BodyOwner::Value(path) = &body.owner {
                // The value's type as written, which its accessor's contract covers.
                let written = body
                    .written_signature
                    .as_ref()
                    .and_then(|written| written.first());
                let accessor =
                    context.accessor(path, body.return_type(), written, &mut builder_context)?;
                functions.push(accessor);
            }
        }
        // The drop and trace glue of each open or abstract class, with slots, which the glue
        // of a subclass in another unit calls (D13 of `interfaces-and-inheritance`).
        if name == file.module {
            let extensible: Vec<NominalId> = file
                .types
                .class_ids()
                .filter(|id| !file.types.is_imported_class(id))
                .filter(|id| {
                    file.types
                        .class_hierarchy(id)
                        .is_some_and(|hierarchy| hierarchy.is_open || hierarchy.is_abstract)
                })
                .cloned()
                .collect();
            for id in extensible {
                for kind in [GlueKind::Drop, GlueKind::Trace] {
                    functions.push(context.class_glue_function(&id, kind, &mut builder_context)?);
                }
                if context.emit_trace_fields {
                    context.define_class_trace_table(&id)?;
                }
            }
            // The `equals`, `hashCode` and `toString` of the data classes the file declares,
            // generated from their layouts (D2 of `data-enum-sealed`).
            functions.extend(context.data_class_functions(&mut builder_context)?);
        }
        // The records name glue, which they queue: they are defined after the bodies, which ask
        // for them, and before the glue is lowered (D4 of `object-headers`).
        context.define_type_descriptors()?;
        let glue = context.lower_glue(&mut builder_context)?;
        // A file's unit gives the layouts of the classes the file declares; an instance's
        // unit gives none.
        let layouts = if name == file.module {
            context.class_layouts()?
        } else {
            Vec::new()
        };
        let mut offset_cells: Vec<(DataId, OffsetCell)> = std::mem::take(&mut context.offset_cells)
            .into_values()
            .collect();
        offset_cells.sort_by(|a, b| a.1.name.cmp(&b.1.name));
        let mut base_cells: Vec<(DataId, BaseCell)> = std::mem::take(&mut context.base_cells)
            .into_values()
            .collect();
        base_cells.sort_by(|a, b| a.1.name.cmp(&b.1.name));
        let mut sized_descriptors = std::mem::take(&mut context.sized_descriptors);
        sized_descriptors.sort_by(|a, b| a.name.cmp(&b.name));
        let mut trace_tables = std::mem::take(&mut context.trace_tables);
        trace_tables.sort_by(|a, b| a.class.cmp(&b.class));
        let type_claims = std::mem::take(&mut context.type_claims)
            .into_iter()
            .collect();
        let mut type_ids = std::mem::take(&mut context.type_ids);
        type_ids.sort();
        Ok(CodeUnit {
            type_claims,
            type_ids,
            module: file.module.clone(),
            name: name.to_string(),
            functions,
            glue,
            values: std::mem::take(&mut context.values),
            layouts,
            offset_cells,
            base_cells,
            sized_descriptors,
            trace_tables,
        })
    }
}

/// Strips synthetic suffixes (`#delegate`, `@capture`, `#delegate@capture`, `@super`,
/// `this@outer<n>`) from stored field/capture names for cycle-report paths (D3/D4 of
/// `cycle-reports`).
fn display_field_name(raw: &str) -> &str {
    if raw.starts_with("this@outer") {
        return "this";
    }
    raw.strip_suffix("#delegate@capture")
        .or_else(|| raw.strip_suffix("@capture"))
        .or_else(|| raw.strip_suffix("#delegate"))
        .or_else(|| raw.strip_suffix("@super"))
        .unwrap_or(raw)
}

/// Kotlin's `String.hashCode()` of `text`: `31 * h + unit` over its UTF-16 units.
pub(crate) fn kotlin_string_hash(text: &str) -> i32 {
    text.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// Whether a closure of environment `environment` is comparable: each capture is a pointer, a
/// share, an owned `Copy` value or a string, compared by `==` (D9 of `compose-transform`, D7 of
/// `composable-arguments-outlive`, D13 of `strings-as-objects`), or a word, compared as a kept
/// word is, by identity, a string and a box of a number by value (`compose`, "Parameters
/// That Can Be Kept"). A comparable closure's descriptor has an environment equality entry.
pub(crate) fn is_comparable_environment(
    environment: &crate::layout::EnvironmentLayout,
    types: &prism_typed_tree::TypeTable,
) -> bool {
    environment.kind != EnvironmentKind::Frame
        && environment.captures.iter().all(|field| {
            !field.owned
                || matches!(field.ty, Type::Rc(_))
                || matches!(&field.ty, Type::Nullable(inner) if matches!(**inner, Type::Rc(_)))
                || field.ty.is_word()
                || field.ty.is_string_value()
                || field.ty.is_function_value()
                || field.ty.is_array()
                || types.is_copy(&field.ty)
        })
}

/// The entries of a type descriptor that some code of a unit needs (D4 of `object-headers`,
/// D12 of `uniform-words`): the drop, trace and equality entries of the contents of a share it
/// constructs, the drop and equality entries of a value it keeps or remembers, the drop entry
/// alone of a value kept for readers, and none for a type it only tests a word for.
/// A unit's descriptor of a type has the union of what its code asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct DescriptorEntries {
    pub drop: bool,
    pub trace: bool,
    pub equals: bool,
}

impl DescriptorEntries {
    /// What a type a unit only tests a word for needs: nothing. No object points at such a
    /// record; the descriptors of objects are matched against it (D7 and D12 of
    /// `uniform-words`).
    pub const NONE: DescriptorEntries = DescriptorEntries {
        drop: false,
        trace: false,
        equals: false,
    };
    /// What the header of an object needs: how to drop its contents, how to trace them, and
    /// how to compare two, so that two shares held in words compare as they compare as shares
    /// (D12 of `uniform-words`).
    pub const OBJECT: DescriptorEntries = DescriptorEntries {
        drop: true,
        trace: true,
        equals: true,
    };
    /// What a slot of the compose runtime needs: how to drop its value and how to compare two.
    pub const SLOT: DescriptorEntries = DescriptorEntries {
        drop: true,
        trace: false,
        equals: true,
    };
    /// What a value the compose runtime only keeps and drops needs (`keepForReaders`, D13 of
    /// `library-state`): no equality glue is generated for it.
    pub const KEPT: DescriptorEntries = DescriptorEntries {
        drop: true,
        trace: false,
        equals: false,
    };

    fn union(self, other: DescriptorEntries) -> DescriptorEntries {
        DescriptorEntries {
            drop: self.drop || other.drop,
            trace: self.trace || other.trace,
            equals: self.equals || other.equals,
        }
    }
}

/// A type descriptor a unit declared and has not defined yet.
#[derive(Debug, Clone)]
struct PendingDescriptor {
    id: DataId,
    symbol: String,
    entries: DescriptorEntries,
    /// For the record of a slot whose type names a class or an interface
    /// ([`UnitContext::slot_descriptor`]), that type as written: the record is keyed by it,
    /// laid out by its representation and fingerprinted by it.
    written: bool,
}

// The layout of `prism_object::TypeDescriptor`, which generated records are written to byte by
// byte: a field that moves fails to compile here, and `lowering_tests` reads a record back as
// the struct.
const DESCRIPTOR_SIZE: usize = std::mem::size_of::<prism_runtime::TypeDescriptor>();
const DESCRIPTOR_SIZE_OFFSET: usize = std::mem::offset_of!(prism_runtime::TypeDescriptor, size);
const DESCRIPTOR_ALIGNMENT_OFFSET: usize =
    std::mem::offset_of!(prism_runtime::TypeDescriptor, alignment);
const DESCRIPTOR_FLAGS_OFFSET: usize = std::mem::offset_of!(prism_runtime::TypeDescriptor, flags);
const DESCRIPTOR_DROP_OFFSET: usize = std::mem::offset_of!(prism_runtime::TypeDescriptor, drop);
const DESCRIPTOR_TRACE_OFFSET: usize = std::mem::offset_of!(prism_runtime::TypeDescriptor, trace);
const DESCRIPTOR_EQUALS_OFFSET: usize = std::mem::offset_of!(prism_runtime::TypeDescriptor, equals);
const DESCRIPTOR_HASH_OFFSET: usize = std::mem::offset_of!(prism_runtime::TypeDescriptor, hash);
const DESCRIPTOR_TEXT_OFFSET: usize = std::mem::offset_of!(prism_runtime::TypeDescriptor, text);
const DESCRIPTOR_NAME_OFFSET: usize = std::mem::offset_of!(prism_runtime::TypeDescriptor, name);
const DESCRIPTOR_NAME_LENGTH_OFFSET: usize =
    std::mem::offset_of!(prism_runtime::TypeDescriptor, name_length);
const DESCRIPTOR_FINGERPRINT_OFFSET: usize =
    std::mem::offset_of!(prism_runtime::TypeDescriptor, fingerprint);
const DESCRIPTOR_TAG_OFFSET: usize = std::mem::offset_of!(prism_runtime::TypeDescriptor, tag);
const DESCRIPTOR_DIRECTORY_OFFSET: usize =
    std::mem::offset_of!(prism_runtime::TypeDescriptor, directory);
/// The descriptor's iteration entry (D11 of `state-objects`), which a loop's `iterationList`
/// reads.
pub(crate) const DESCRIPTOR_ITERATION_OFFSET: usize =
    std::mem::offset_of!(prism_runtime::TypeDescriptor, iteration);
const _: () = assert!(
    DESCRIPTOR_SIZE == 128
        && DESCRIPTOR_FINGERPRINT_OFFSET + 32 == 112
        && DESCRIPTOR_TAG_OFFSET == 112
        && DESCRIPTOR_ITERATION_OFFSET == 120
);

/// What lowering the bodies of one file shares: the module it declares into, and the unit's
/// data objects and imports, each declared once.
pub(crate) struct UnitContext<'m, M: Module> {
    pub module: &'m mut M,
    pub file: &'m MirFile,
    /// The unit's name (see [`CodeUnit::name`]).
    pub name: String,
    pub pointer: ir::Type,
    pub call_conv: CallConv,
    /// The layouts of the file's types, shared by its bodies.
    pub layouts: LayoutTable<'m>,
    /// The environment layout of each closure body of the unit's file, cached by [`BodyId`] so
    /// the unit computes each once across contract hashing, lowering, descriptors and glue.
    environment_layouts: Vec<Option<Rc<EnvironmentLayout>>>,
    /// The unit's drop and clone glue.
    pub glue: GlueTable,
    /// The file's path relative to the workspace root, which runtime errors report.
    file_name: (DataId, usize),
    texts: HashMap<String, DataId>,
    /// The static string object of each distinct literal (D7 of `strings-as-objects`).
    string_literals: HashMap<String, DataId>,
    /// Static `KProperty` objects defined for delegated declarations in this unit, keyed by
    /// `(declaring module, property id)` so generic instantiations from other modules never
    /// collide (D4 of `property-delegation`).
    kproperty_objects: HashMap<(String, u32), DataId>,
    /// The caller location record of each line and column the unit's calls of functions
    /// annotated `@TrackCaller` pass (D6 of `library-state`).
    caller_locations: HashMap<(u32, u32), DataId>,
    /// The location records of raise sites, apart from the caller locations, so that error
    /// paths change the numbering of no other data object (D5 of `error-returns`).
    error_locations: HashMap<(u32, u32), DataId>,
    runtime: HashMap<&'static str, FuncId>,
    slots: HashMap<String, DataId>,
    /// The descriptor of each closure body the unit builds a value of, indexed by [`BodyId`].
    descriptors: Vec<Option<DataId>>,
    /// The static object of each closure body that captures nothing, indexed by [`BodyId`].
    closure_objects: Vec<Option<DataId>>,
    /// The type descriptor of each type the unit constructs a share of, keeps or remembers,
    /// declared on first use with the entries asked for so far, and defined once the unit's
    /// bodies are lowered (D4 of `object-headers`).
    type_descriptors: HashMap<Type, PendingDescriptor>,
    /// Whether the unit's descriptors were defined: none may be asked for afterwards.
    type_descriptors_defined: bool,
    /// The holes table of each type the unit begins accesses to, `None` for a type without
    /// holes (see [`Self::access_holes`]).
    access_holes: HashMap<Type, Option<DataId>>,
    /// The symbol of each body of the file, by id, built once ([`symbols_of`]).
    symbols: Vec<String>,
    stack_limit: Option<DataId>,
    /// The imported head of the shadow frames (D2 of `error-unwinding`).
    pub(crate) shadow_head: Option<DataId>,
    /// The number of shadow tables the unit defined so far.
    pub(crate) shadow_tables: usize,
    /// The drop glue of each type a record was planned for ([`crate::shadow`]).
    pub(crate) record_glue: HashMap<Type, Option<crate::glue::Glue>>,
    /// The runtime's data the unit imports by symbol: the descriptors of boxes (D3 of
    /// `uniform-words`).
    runtime_data: HashMap<&'static str, DataId>,
    /// The fingerprints of the file's types, for contracts and value records.
    pub fingerprints: TypeFingerprints<'m>,
    /// The top-level values the unit imports the storage of.
    values: Vec<ValueRecord>,
    /// The offset cells the unit declared, by class and property (D18 of `classes`).
    offset_cells: HashMap<(NominalId, String), (DataId, OffsetCell)>,
    /// The base cells the unit declared, by superclass (D13 of `interfaces-and-inheritance`).
    base_cells: HashMap<NominalId, (DataId, BaseCell)>,
    /// The descriptors of the unit's classes whose size the linker writes.
    sized_descriptors: Vec<SizedDescriptor>,
    /// For the descriptor data objects that start with a class's directory, where in the
    /// object the descriptor starts (D8 of `interfaces-and-inheritance`).
    descriptor_offsets: HashMap<DataId, i64>,
    /// The ids the unit holds, with their types' names.
    pub type_claims: std::collections::BTreeMap<u64, String>,
    /// The descriptor of each enum class the unit's code uses, followed by its table (D9 of
    /// `data-enum-sealed`).
    enum_descriptors: HashMap<NominalId, DataId>,
    /// The names of the data objects that are descriptors asking for a type id, in order.
    type_ids: Vec<String>,
    /// Cached canonical function-type name, fingerprint, and lazily-defined fingerprint data per
    /// lowered function type (D1, D8 of `shared-function-values`).
    function_types: HashMap<Type, FunctionTypeInfo>,
    /// Number of function-type fingerprint data symbols defined so far.
    function_fingerprints: usize,
    /// Whether to emit [`prism_object::TraceFieldTable`] property/capture metadata beside
    /// descriptors (D4 of `cycle-reports`).
    emit_trace_fields: bool,
    /// Cached `TraceFieldTable` data ids for classes declared in this file.
    class_trace_tables: HashMap<NominalId, Option<DataId>>,
    /// Metadata records for class `TraceFieldTable`s exported to the linker.
    trace_tables: Vec<TraceTableRecord>,
    /// Deduplicated static UTF-8 name blobs for `TraceField::name`.
    field_name_data: HashMap<String, DataId>,
}

#[derive(Clone, Copy)]
struct FunctionTypeInfo {
    name_data: DataId,
    name_len: usize,
    fingerprint: [u8; 32],
    fingerprint_data: Option<DataId>,
}

impl<'m, M: Module> UnitContext<'m, M> {
    fn new(
        file: &'m MirFile,
        unit_name: &str,
        module: &'m mut M,
        emit_trace_fields: bool,
    ) -> Result<Self, BackendError> {
        let pointer = module.target_config().pointer_type();
        let call_conv = module.target_config().default_call_conv;
        let name = format!("{}.prism", file.module);
        let mut context = Self {
            module,
            file,
            name: unit_name.to_string(),
            pointer,
            call_conv,
            layouts: LayoutTable::new(&file.types, pointer),
            environment_layouts: vec![None; file.bodies.len()],
            glue: GlueTable::default(),
            file_name: (DataId::from_u32(0), 0),
            texts: HashMap::new(),
            string_literals: HashMap::new(),
            kproperty_objects: HashMap::new(),
            caller_locations: HashMap::new(),
            error_locations: HashMap::new(),
            runtime: HashMap::new(),
            slots: HashMap::new(),
            descriptors: vec![None; file.bodies.len()],
            closure_objects: vec![None; file.bodies.len()],
            type_descriptors: HashMap::new(),
            type_descriptors_defined: false,
            access_holes: HashMap::new(),
            symbols: symbols_of(file),
            stack_limit: None,
            shadow_head: None,
            shadow_tables: 0,
            record_glue: HashMap::new(),
            runtime_data: HashMap::new(),
            fingerprints: TypeFingerprints::new(&file.types),
            values: Vec::new(),
            offset_cells: HashMap::new(),
            base_cells: HashMap::new(),
            sized_descriptors: Vec::new(),
            descriptor_offsets: HashMap::new(),
            type_claims: std::collections::BTreeMap::new(),
            enum_descriptors: HashMap::new(),
            type_ids: Vec::new(),
            function_types: HashMap::new(),
            function_fingerprints: 0,
            emit_trace_fields,
            class_trace_tables: HashMap::new(),
            trace_tables: Vec::new(),
            field_name_data: HashMap::new(),
        };
        let id = context.define_bytes(&format!("{}#file", unit_name), name.as_bytes())?;
        context.file_name = (id, name.len());
        Ok(context)
    }

    /// The symbol of the body `body` of the unit's file.
    pub fn symbol(&self, body: BodyId) -> &str {
        &self.symbols[body.index()]
    }

    /// The environment layout of the closure body `body` of the unit's file, computed once per
    /// unit.
    pub fn environment_layout(
        &mut self,
        body: BodyId,
    ) -> Result<Rc<EnvironmentLayout>, BackendError> {
        if let Some(layout) = &self.environment_layouts[body.index()] {
            return Ok(Rc::clone(layout));
        }
        let layout = self
            .layouts
            .environment_layout(&self.file.bodies[body])
            .map_err(|construct| {
                BackendError::new(format!(
                    "no layout for a closure's environment: {}",
                    construct.description()
                ))
            })?;
        let layout = Rc::new(layout);
        self.environment_layouts[body.index()] = Some(Rc::clone(&layout));
        Ok(layout)
    }

    pub(crate) fn declare_function(
        &mut self,
        symbol: &str,
        signature: &ir::Signature,
    ) -> Result<FuncId, BackendError> {
        Ok(self
            .module
            .declare_function(symbol, Linkage::Export, signature)?)
    }

    /// Defines a read-only data object holding `bytes`.
    fn define_bytes(&mut self, name: &str, bytes: &[u8]) -> Result<DataId, BackendError> {
        let id = self
            .module
            .declare_data(name, Linkage::Local, false, false)?;
        let mut description = DataDescription::new();
        // A data object cannot be empty; a zero-length text keeps one unused byte.
        let contents = if bytes.is_empty() { &[0u8][..] } else { bytes };
        description.define(contents.to_vec().into_boxed_slice());
        self.module.define_data(id, &description)?;
        Ok(id)
    }

    /// Imports the writable data object `name`, which the linker resolves to storage of the
    /// program's value table.
    fn import_storage(&mut self, name: &str) -> Result<DataId, BackendError> {
        Ok(self
            .module
            .declare_data(name, Linkage::Import, true, false)?)
    }

    /// The caller location record of `line` and `column` in the unit's file, defined on first
    /// use (D6 of `library-state`): the file name's address and length, then the line and the
    /// column as 32-bit words, the layout of `prism_runtime::CallerLocation`.
    pub fn caller_location(&mut self, line: u32, column: u32) -> Result<DataId, BackendError> {
        self.location_record(line, column, false)
    }

    /// The location record of a raise site at `line` and `column`, laid out as a caller
    /// location, which also says where the error object was created (D4 of `error-returns`).
    pub fn error_location(&mut self, line: u32, column: u32) -> Result<DataId, BackendError> {
        self.location_record(line, column, true)
    }

    fn location_record(
        &mut self,
        line: u32,
        column: u32,
        error: bool,
    ) -> Result<DataId, BackendError> {
        let records = if error {
            &self.error_locations
        } else {
            &self.caller_locations
        };
        if let Some(id) = records.get(&(line, column)) {
            return Ok(*id);
        }
        let name = match error {
            true => format!("{}#error-location{}", self.name, records.len()),
            false => format!("{}#location{}", self.name, records.len()),
        };
        let id = self
            .module
            .declare_data(&name, Linkage::Local, false, false)?;
        let word = self.pointer.bytes() as usize;
        let (file, file_length) = self.file_name;
        let mut bytes = vec![0u8; 2 * word + 8];
        bytes[word..2 * word].copy_from_slice(&(file_length as u64).to_le_bytes()[..word]);
        bytes[2 * word..2 * word + 4].copy_from_slice(&line.to_le_bytes());
        bytes[2 * word + 4..2 * word + 8].copy_from_slice(&column.to_le_bytes());
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(u64::from(self.pointer.bytes()));
        let file = self.module.declare_data_in_data(file, &mut description);
        description.write_data_addr(0, file, 0);
        self.module.define_data(id, &description)?;
        match error {
            true => self.error_locations.insert((line, column), id),
            false => self.caller_locations.insert((line, column), id),
        };
        Ok(id)
    }

    /// The read-only data object holding `text`, defined on first use.
    pub fn text(&mut self, text: &str) -> Result<DataId, BackendError> {
        if let Some(id) = self.texts.get(text) {
            return Ok(*id);
        }
        let name = format!("{}#text{}", self.name, self.texts.len());
        let id = self.define_bytes(&name, text.as_bytes())?;
        self.texts.insert(text.to_string(), id);
        Ok(id)
    }

    /// The static string object of the literal `text`, defined on first use (D7 of
    /// `strings-as-objects`): a header whose count word has the static bit and whose
    /// descriptor word is the address of the runtime's `String` descriptor, then the contents
    /// the runtime would make for the text, its index included. It is writable, since a count
    /// taken on it writes its count word, which the static bit keeps from ever destroying it,
    /// and aligned as every object is. A string's reference is the object's address plus the
    /// header's size.
    pub fn string_literal(&mut self, text: &str) -> Result<DataId, BackendError> {
        if let Some(id) = self.string_literals.get(text) {
            return Ok(*id);
        }
        let name = format!("{}#string{}", self.name, self.string_literals.len());
        let id = self
            .module
            .declare_data(&name, Linkage::Local, true, false)?;
        let mut bytes = vec![0u8; prism_runtime::HEADER_SIZE];
        bytes[..8].copy_from_slice(&prism_runtime::STATIC_COUNT_WORD.to_le_bytes());
        bytes.extend_from_slice(&prism_runtime::literal_contents(text));
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(prism_runtime::OBJECT_ALIGNMENT as u64);
        let descriptor = self.runtime_data(STRING_DESCRIPTOR_SYMBOL)?;
        let descriptor = self
            .module
            .declare_data_in_data(descriptor, &mut description);
        description.write_data_addr(8, descriptor, 0);
        self.module.define_data(id, &description)?;
        self.string_literals.insert(text.to_string(), id);
        Ok(id)
    }

    /// The static `KProperty` object of the delegated declaration `(module, property_id)` named
    /// `property_name`, defined on first use (D4 of `property-delegation`): a 16-byte header with
    /// [`prism_runtime::STATIC_COUNT_WORD`] and the runtime's `KProperty` descriptor, followed by
    /// the static string reference of `property_name`. Writable for static refcounting and aligned
    /// as every object is; its reference is its address plus [`prism_runtime::HEADER_SIZE`].
    pub fn kproperty_object(
        &mut self,
        module: &str,
        property_id: u32,
        property_name: &str,
    ) -> Result<DataId, BackendError> {
        let key = (module.to_string(), property_id);
        if let Some(id) = self.kproperty_objects.get(&key) {
            return Ok(*id);
        }
        let string = self.string_literal(property_name)?;
        let symbol = format!("{}#kprop{}", self.name, self.kproperty_objects.len());
        let id = self
            .module
            .declare_data(&symbol, Linkage::Local, true, false)?;
        let mut bytes = vec![0u8; prism_runtime::HEADER_SIZE + 8];
        bytes[..8].copy_from_slice(&prism_runtime::STATIC_COUNT_WORD.to_le_bytes());
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(prism_runtime::OBJECT_ALIGNMENT as u64);
        let descriptor = self.runtime_data(KPROPERTY_DESCRIPTOR_SYMBOL)?;
        let descriptor = self
            .module
            .declare_data_in_data(descriptor, &mut description);
        description.write_data_addr(8, descriptor, 0);
        let string = self.module.declare_data_in_data(string, &mut description);
        description.write_data_addr(
            prism_runtime::HEADER_SIZE as u32,
            string,
            prism_runtime::HEADER_SIZE as i64,
        );
        self.module.define_data(id, &description)?;
        self.kproperty_objects.insert(key, id);
        Ok(id)
    }

    /// The holes table of an access to a value of `ty`, defined on first use: a count, then the
    /// offset and size of each guarded field the value holds by value, through fields and
    /// nullables but not through boxes, lists or enum payloads, outermost only (see the
    /// runtime's `access` module). `None` when it holds none. Leaving a hole out only makes
    /// accesses conflict more, so the walk stops where it cannot see.
    pub fn access_holes(&mut self, ty: &Type) -> Result<Option<DataId>, BackendError> {
        if let Some(id) = self.access_holes.get(ty) {
            return Ok(*id);
        }
        let mut holes = Vec::new();
        self.collect_holes(ty, 0, &mut holes)?;
        let id = if holes.is_empty() {
            None
        } else {
            let mut bytes = Vec::with_capacity(4 + 8 * holes.len());
            bytes.extend_from_slice(&(holes.len() as u32).to_le_bytes());
            for (offset, size) in &holes {
                bytes.extend_from_slice(&offset.to_le_bytes());
                bytes.extend_from_slice(&size.to_le_bytes());
            }
            let name = format!("{}#holes{}", self.name, self.access_holes.len());
            Some(self.define_bytes(&name, &bytes)?)
        };
        self.access_holes.insert(ty.clone(), id);
        Ok(id)
    }

    fn collect_holes(
        &self,
        ty: &Type,
        offset: u32,
        holes: &mut Vec<(u32, u32)>,
    ) -> Result<(), BackendError> {
        let layout = self.layouts.layout(ty).map_err(|construct| {
            BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
        })?;
        match (&layout.shape, ty) {
            (crate::layout::Shape::Struct { fields }, Type::Struct { id, .. }) => {
                for (index, field) in fields.iter().enumerate() {
                    if self.file.types.is_guarded_field(id, index) {
                        let size = self
                            .layouts
                            .layout(&field.ty)
                            .map_err(|construct| {
                                BackendError::new(format!(
                                    "no layout for {}: {}",
                                    field.ty,
                                    construct.description()
                                ))
                            })?
                            .size;
                        if size > 0 {
                            holes.push((offset + field.offset, size));
                        }
                    } else {
                        self.collect_holes(&field.ty, offset + field.offset, holes)?;
                    }
                }
            }
            (crate::layout::Shape::Nullable { payload }, _) => {
                self.collect_holes(&payload.ty, offset + payload.offset, holes)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// The runtime function `name`, imported with the signature its table entry records.
    pub fn runtime_function(&mut self, name: &'static str) -> Result<FuncId, BackendError> {
        if let Some(id) = self.runtime.get(name) {
            return Ok(*id);
        }
        let function = crate::externals::entry_point(name)
            .ok_or_else(|| BackendError::new(format!("no runtime function {}", name)))?;
        let mut signature = ir::Signature::new(self.call_conv);
        let machine = |ty: RuntimeType| match ty {
            RuntimeType::I8 => types::I8,
            RuntimeType::I16 => types::I16,
            RuntimeType::I32 => types::I32,
            RuntimeType::I64 => types::I64,
            RuntimeType::F32 => types::F32,
            RuntimeType::F64 => types::F64,
            RuntimeType::Pointer => self.pointer,
        };
        for parameter in function.parameters {
            signature
                .params
                .push(crate::representation::abi_param(machine(*parameter)));
        }
        if let Some(result) = function.result {
            signature
                .returns
                .push(crate::representation::abi_param(machine(result)));
        }
        // The register forms of the protected call give the callee's result after the error
        // (D7 of `error-unwinding`).
        if prism_runtime::unwind::PAIR_RESULT_ENTRIES.contains(&name) {
            signature.returns.push(ir::AbiParam::new(types::I64));
        }
        let id = self
            .module
            .declare_function(name, Linkage::Import, &signature)?;
        self.runtime.insert(name, id);
        Ok(id)
    }

    /// The runtime's static data `symbol`, imported: the descriptor of the boxes of a number
    /// type, whose address a test compares with a header's descriptor word (D3 of
    /// `uniform-words`).
    pub fn runtime_data(&mut self, symbol: &'static str) -> Result<DataId, BackendError> {
        if let Some(id) = self.runtime_data.get(symbol) {
            return Ok(*id);
        }
        let id = self
            .module
            .declare_data(symbol, Linkage::Import, false, false)?;
        self.runtime_data.insert(symbol, id);
        Ok(id)
    }

    /// The imported runtime static holding the stack limit (D27).
    pub fn stack_limit(&mut self) -> Result<DataId, BackendError> {
        if let Some(id) = self.stack_limit {
            return Ok(id);
        }
        let id = self
            .module
            .declare_data(STACK_LIMIT_SYMBOL, Linkage::Import, false, false)?;
        self.stack_limit = Some(id);
        Ok(id)
    }

    /// The imported slot of the function table holding the address of `symbol`.
    pub fn slot(&mut self, symbol: &str) -> Result<DataId, BackendError> {
        if let Some(id) = self.slots.get(symbol) {
            return Ok(*id);
        }
        let id = self
            .module
            .declare_data(&slot_symbol(symbol), Linkage::Import, true, false)?;
        self.slots.insert(symbol.to_string(), id);
        Ok(id)
    }

    /// The offset cell of the stored property `property` of the class `class`, which another
    /// unit declares: `<unit>#offset(<class>.<property>)`, declared on first use (D18 of
    /// `classes`). The unit's code loads the property's offset from it; the load that links
    /// the unit defines it from the layout of the unit that declares the class, so this
    /// unit's code holds nothing of that layout.
    pub fn offset_cell(
        &mut self,
        class: &NominalId,
        property: &str,
    ) -> Result<DataId, BackendError> {
        let key = (class.clone(), property.to_string());
        if let Some((id, _)) = self.offset_cells.get(&key) {
            return Ok(*id);
        }
        let class_symbol = format!("{}::{}", class.module, class.name);
        let name = format!("{}#offset({}.{})", self.name, class_symbol, property);
        let id = self
            .module
            .declare_data(&name, Linkage::Local, false, false)?;
        let cell = OffsetCell {
            name,
            class: class_symbol,
            property: property.to_string(),
        };
        self.offset_cells.insert(key, (id, cell));
        Ok(id)
    }

    /// The base cell of the superclass `base`, which another unit declares: `<unit>#base(<base>)`,
    /// declared on first use (D13 of `interfaces-and-inheritance`). It holds the size of
    /// `base`'s contents rounded up to 8, where the own parts of this unit's subclasses of it
    /// start; the load that links the unit defines it from the layouts of `base`'s hierarchy,
    /// so no code of this unit depends on `base`'s private properties.
    pub fn base_cell(&mut self, base: &NominalId) -> Result<DataId, BackendError> {
        if let Some((id, _)) = self.base_cells.get(base) {
            return Ok(*id);
        }
        let class = format!("{}::{}", base.module, base.name);
        let name = format!("{}#base({})", self.name, class);
        let id = self
            .module
            .declare_data(&name, Linkage::Local, false, false)?;
        self.base_cells
            .insert(base.clone(), (id, BaseCell { name, class }));
        Ok(id)
    }

    /// The layout of each class the unit's file declares, in class order (D18 and D19 of
    /// `classes`): the offset of each stored property by name, and the layout fingerprint,
    /// over the size and alignment of the contents and the name, the mutability, the offset
    /// and the type fingerprint of each stored property in storage order. The name and the
    /// mutability are part of it, as they are of a struct's type fingerprint: two properties
    /// of one type that swap their names swap what every offset cell holds, and a `val` made
    /// a `var` is assigned by new code while code that is still running reads it in place,
    /// unguarded. Neither may be applied to a program that holds objects (D20). A subclass's
    /// fingerprint also covers its superclass's id.
    fn class_layouts(&mut self) -> Result<Vec<ClassLayout>, BackendError> {
        let mut layouts = Vec::new();
        let classes: Vec<NominalId> = self
            .file
            .types
            .class_ids()
            .filter(|id| id.module == self.file.module)
            .filter(|id| {
                self.file
                    .types
                    .class(id)
                    .is_some_and(|class| !class.imported)
            })
            .cloned()
            .collect();
        for id in classes {
            let contents = Type::Struct {
                id: id.clone(),
                arguments: Vec::new(),
            };
            let layout = self.layouts.layout(&contents).map_err(|construct| {
                BackendError::new(format!(
                    "no layout for the class {}: {}",
                    id.name,
                    construct.description()
                ))
            })?;
            let Shape::Struct { fields } = &layout.shape else {
                return Err(BackendError::new(format!(
                    "the contents of the class {} are not a struct",
                    id.name
                )));
            };
            let mut hasher = DeterministicHasher::new();
            hasher.write_str("class layout");
            hasher.write_u64(u64::from(layout.size));
            hasher.write_u64(u64::from(layout.align));
            // A subclass's own part starts after its superclass's contents: the superclass is
            // part of its layout (D13 of `interfaces-and-inheritance`).
            if let Some(superclass) = self.file.types.superclass(&id) {
                hasher.write_str("superclass");
                hasher.write_u64(crate::tables::type_id(superclass));
            }
            hasher.write_u64(fields.len() as u64);
            let mut offsets = Vec::with_capacity(fields.len());
            // By name, so that a class of many properties costs linear time.
            let declared: HashMap<&str, (bool, bool)> = self
                .file
                .types
                .struct_fields(&id)
                .unwrap_or(&[])
                .iter()
                .enumerate()
                .map(|(index, (name, is_var, _))| {
                    (
                        name.as_str(),
                        (*is_var, self.file.types.is_weak_property(&id, index)),
                    )
                })
                .collect();
            for field in fields {
                let (is_var, is_weak) = declared
                    .get(field.name.as_str())
                    .copied()
                    .unwrap_or((false, false));
                hasher.write_str(&field.name);
                hasher.write_u8(u8::from(is_var) | (u8::from(is_weak) << 1));
                hasher.write_u64(u64::from(field.offset));
                hasher.write_bytes(&self.fingerprints.fingerprint(&field.ty).0);
                offsets.push((field.name.clone(), field.offset));
            }
            // The offsets of a class below another unit's count from its base cell (D13).
            let base = self
                .file
                .types
                .foreign_base(&id)
                .map(|base| format!("{}::{}", base.module, base.name));
            if let Some(base) = &base {
                hasher.write_str("base");
                hasher.write_str(base);
            }
            let (tables, fillers) = crate::tables::tables_fingerprint(&self.file.types, &id);
            layouts.push(ClassLayout {
                class: format!("{}::{}", id.module, id.name),
                fingerprint: hasher.finish(),
                offsets,
                base,
                size: layout.size,
                tables,
                fillers,
            });
        }
        Ok(layouts)
    }

    /// The type descriptor of `ty` in this unit, `<unit>#type(<type>)`, declared on first use
    /// (D3 and D4 of `object-headers`): the one record that describes the type to the runtime,
    /// in the header of the objects the unit makes and as the slot type of the values it keeps
    /// or remembers. `entries` are the entries the caller's code needs; the record is defined
    /// once, after the unit's bodies, with the union of what was asked for
    /// ([`Self::define_type_descriptors`]).
    pub fn type_descriptor(
        &mut self,
        ty: &Type,
        entries: DescriptorEntries,
    ) -> Result<DataId, BackendError> {
        self.descriptor_of(ty, entries, false)
    }

    /// The record of a remembered value's slot whose type is `written`, as the program wrote
    /// it: [`Self::type_descriptor`] of its representation, except that a type naming a class
    /// or an interface gets a record of its own, `<unit>#slot(<type>)`, whose fingerprint
    /// covers what the representation forgets, an interface's identity and the type
    /// arguments (`MutableState<Int>` and `MutableState<String>` are both a word), so that a
    /// reload that changes them resets the slot (`compose`, "State Whose Type Changed Is
    /// Reset").
    pub fn slot_descriptor(
        &mut self,
        written: &Type,
        entries: DescriptorEntries,
    ) -> Result<DataId, BackendError> {
        self.descriptor_of(written, entries, written.mentions_class())
    }

    fn descriptor_of(
        &mut self,
        ty: &Type,
        entries: DescriptorEntries,
        written: bool,
    ) -> Result<DataId, BackendError> {
        if let Some(pending) = self.type_descriptors.get_mut(ty) {
            pending.entries = pending.entries.union(entries);
            return Ok(pending.id);
        }
        if self.type_descriptors_defined {
            return Err(BackendError::new(format!(
                "a type descriptor of {} asked for after the unit's descriptors were defined",
                ty
            )));
        }
        let symbol = if written {
            format!("{}#slot({})", self.name, ty.qualified())
        } else {
            format!("{}#type({})", self.name, crate::glue::qualified_name(ty))
        };
        let id = self
            .module
            .declare_data(&symbol, Linkage::Local, false, false)?;
        // A class's descriptor follows its directory (D8 of `interfaces-and-inheritance`).
        if let Some(tables) = self.own_class_tables(ty) {
            self.descriptor_offsets
                .insert(id, tables.directory_size() as i64);
        }
        self.type_descriptors.insert(
            ty.clone(),
            PendingDescriptor {
                id,
                symbol,
                entries,
                written,
            },
        );
        Ok(id)
    }

    /// The descriptor of the enum class `id`, `<unit>#enum(<module>::<Name>)`, followed by the
    /// enum class's static table (`prism_object::enum_table`), defined on first use (D9 of
    /// `data-enum-sealed`). It asks for a type id: every unit that uses the enum class defines
    /// one, of one fingerprint, so all of them get the enum class's one id, and its table is
    /// read by generated code (names, hashes) and by the runtime (a word's text and hash,
    /// `valueOf`). Nothing in it depends on the entries' properties.
    pub fn enum_descriptor(&mut self, id: &NominalId) -> Result<DataId, BackendError> {
        if let Some(data) = self.enum_descriptors.get(id) {
            return Ok(*data);
        }
        let symbol = format!("{}#enum({}::{})", self.name, id.module, id.name);
        let data = self
            .module
            .declare_data(&symbol, Linkage::Local, false, false)?;
        let entries: Vec<String> = self
            .file
            .types
            .enum_entries(id)
            .into_iter()
            .map(str::to_string)
            .collect();
        let qualified = self
            .file
            .types
            .enum_class(id)
            .map(|record| record.qualified_name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| id.name.clone());
        let name = format!("{}::{}", id.module, id.name);
        let text = self.text(&name)?;
        let fingerprint = self.fingerprints.fingerprint(&Type::EnumClass(id.clone()));
        let table = prism_object::enum_table::OFFSET;
        let count = entries.len();
        let mut bytes = vec![0u8; table + prism_object::enum_table::size(count)];
        bytes[DESCRIPTOR_SIZE_OFFSET..][..8].copy_from_slice(&4u64.to_le_bytes());
        bytes[DESCRIPTOR_ALIGNMENT_OFFSET..][..4].copy_from_slice(&4u32.to_le_bytes());
        let flags = prism_runtime::NO_CYCLE_FLAG | prism_object::ENUM_FLAG;
        bytes[DESCRIPTOR_FLAGS_OFFSET..][..4].copy_from_slice(&flags.to_le_bytes());
        bytes[DESCRIPTOR_NAME_LENGTH_OFFSET..][..8]
            .copy_from_slice(&(name.len() as u64).to_le_bytes());
        bytes[DESCRIPTOR_FINGERPRINT_OFFSET..][..32].copy_from_slice(&fingerprint.0);
        bytes[table + prism_object::enum_table::COUNT..][..4]
            .copy_from_slice(&(count as u32).to_le_bytes());
        for (index, entry) in entries.iter().enumerate() {
            let hash = kotlin_string_hash(&format!("{}.{}", qualified, entry));
            let at = table + prism_object::enum_table::hashes(count) + 4 * index;
            bytes[at..][..4].copy_from_slice(&hash.to_le_bytes());
        }
        let mut literals = Vec::with_capacity(count + 1);
        literals.push((
            table + prism_object::enum_table::QUALIFIED_NAME,
            self.string_literal(&qualified)?,
        ));
        for (index, entry) in entries.iter().enumerate() {
            literals.push((
                table + prism_object::enum_table::NAMES + 8 * index,
                self.string_literal(entry)?,
            ));
        }
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(8);
        let text = self.module.declare_data_in_data(text, &mut description);
        description.write_data_addr(DESCRIPTOR_NAME_OFFSET as u32, text, 0);
        for (offset, literal) in literals {
            let literal = self.module.declare_data_in_data(literal, &mut description);
            description.write_data_addr(offset as u32, literal, prism_runtime::HEADER_SIZE as i64);
        }
        self.module.define_data(data, &description)?;
        self.type_ids.push(symbol);
        self.enum_descriptors.insert(id.clone(), data);
        Ok(data)
    }

    /// The tables of the class whose contents are `ty`, when this unit declares it.
    fn own_class_tables(&self, ty: &Type) -> Option<crate::tables::ClassTables> {
        let Type::Struct { id, .. } = ty else {
            return None;
        };
        let class = self.file.types.class(id)?;
        if class.imported {
            return None;
        }
        Some(crate::tables::class_tables(&self.file.types, id))
    }

    /// The id of the class or interface `id`, which the unit's code or tables hold: claimed in
    /// its artifact.
    pub fn claimed_type_id(&mut self, id: &NominalId) -> u64 {
        let value = crate::tables::type_id(id);
        self.type_claims
            .insert(value, format!("{}::{}", id.module, id.name));
        value
    }

    /// Where in the data object `id` its descriptor starts: after a class's directory, at 0
    /// for any other.
    pub fn descriptor_offset(&self, id: DataId) -> i64 {
        self.descriptor_offsets.get(&id).copied().unwrap_or(0)
    }

    /// The table of the class `class` for the interface `interface`, `<unit>#table(<class> as
    /// <interface>)`: one slot address per member of the interface (D8 of
    /// `interfaces-and-inheritance`).
    fn define_interface_table(
        &mut self,
        class: &NominalId,
        interface: &NominalId,
        members: &[(String, crate::tables::Filler)],
    ) -> Result<DataId, BackendError> {
        let symbol = format!(
            "{}#table({}::{} as {}::{})",
            self.name, class.module, class.name, interface.module, interface.name
        );
        let id = self
            .module
            .declare_data(&symbol, Linkage::Local, false, false)?;
        let mut description = DataDescription::new();
        description.define(vec![0u8; 8 * members.len().max(1)].into_boxed_slice());
        description.set_align(8);
        for (index, (_, filler)) in members.iter().enumerate() {
            if let crate::tables::Filler::Slot(symbol) = filler {
                let slot = self.slot(symbol)?;
                let slot = self.module.declare_data_in_data(slot, &mut description);
                description.write_data_addr(8 * index as u32, slot, 0);
            }
        }
        self.module.define_data(id, &description)?;
        Ok(id)
    }

    /// Defines every type descriptor the unit's bodies asked for, in order of their symbols,
    /// laid out as `prism_object::TypeDescriptor` (D3 of `object-headers`): the size at 0, the
    /// alignment at 8 and the flags at 12; the drop, trace and equality entries at 16, 24 and
    /// 32, each null when the type has none or nothing asked for it; three reserved null
    /// words; the name's address and length at 64 and 72; the type fingerprint at 80. Glue the
    /// entries name is queued here, so this runs before the unit's glue is lowered.
    fn define_type_descriptors(&mut self) -> Result<(), BackendError> {
        self.type_descriptors_defined = true;
        let mut pending: Vec<(Type, PendingDescriptor)> = self
            .type_descriptors
            .iter()
            .map(|(ty, pending)| (ty.clone(), pending.clone()))
            .collect();
        pending.sort_by(|a, b| a.1.symbol.cmp(&b.1.symbol));
        for (ty, pending) in pending {
            if pending.written {
                // Named as written too, so that a slot dump says what the program remembers.
                let fingerprint = self.fingerprints.written_fingerprint(&ty);
                let name = ty.qualified();
                self.define_type_descriptor(&ty.lowered_classes(), &pending, fingerprint, name)?;
            } else {
                let fingerprint = self.fingerprints.fingerprint(&ty);
                let name = crate::glue::qualified_name(&ty);
                self.define_type_descriptor(&ty, &pending, fingerprint, name)?;
            }
        }
        Ok(())
    }

    fn define_type_descriptor(
        &mut self,
        ty: &Type,
        pending: &PendingDescriptor,
        fingerprint: ContentHash,
        name: String,
    ) -> Result<(), BackendError> {
        // The contents of a class (D19 of `classes`): the record of its objects, which are
        // compared by identity, so it has no equality entry. One of another unit's class is
        // only matched against: the unit knows neither its size nor its glue.
        let class = match ty {
            Type::Struct { id, .. } => self.file.types.class(id).cloned(),
            _ => None,
        };
        let imported_class = class.as_ref().is_some_and(|class| class.imported);
        let (size, alignment) = if imported_class {
            (0, 0)
        } else {
            let layout = self.layouts.layout(ty).map_err(|construct| {
                BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
            })?;
            // Every value has an address, so a zero-sized one is described by one byte, as
            // its storage is everywhere else.
            (u64::from(layout.storage_size()), layout.align)
        };
        let text = self.text(&name)?;
        // A kept reference is its address: one word, no drop, compared by it, never through its
        // referent (D8 of `composable-arguments-outlive`).
        let identity = crate::representation::is_identity_type(ty);
        let mut entries = pending.entries;
        if class.is_some() {
            entries.equals = false;
        }
        if imported_class {
            entries = DescriptorEntries::NONE;
        }
        // Only a record that was asked for it names, and so queues, drop glue: a type the
        // unit only tests a word for gets none (D12 of `uniform-words`).
        let drop = if identity || !entries.drop {
            None
        } else {
            match self.glue(GlueKind::Drop, ty)? {
                Some(crate::glue::Glue::Runtime(function)) => {
                    Some(self.runtime_function(function)?)
                }
                Some(crate::glue::Glue::Generated(id)) => Some(id),
                None => None,
            }
        };
        // The trace entry, for a type that can hold a share (D8 of `object-headers`).
        // Only a record that was asked for it names, and so queues, trace glue.
        let trace = if entries.trace && !identity {
            match self.glue(GlueKind::Trace, ty)? {
                Some(crate::glue::Glue::Generated(id)) => Some(id),
                _ => None,
            }
        } else {
            None
        };
        // A share of an object compares by identity, a data class of values by its `equals`:
        // what a kept argument is compared by (D8 of `data-enum-sealed`).
        let shared = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        let kept_by_identity = match shared {
            Type::Rc(contents) => match contents.as_ref() {
                Type::Struct { id, .. } if self.file.types.is_class(id) => !self
                    .file
                    .types
                    .class(id)
                    .and_then(|class| class.data.as_ref())
                    .is_some_and(|data| data.only_val_properties),
                _ => false,
            },
            _ => false,
        };
        let equals = if !entries.equals {
            None
        } else if matches!(shared, Type::Any) {
            // A kept word, which an interface value is, compares by identity, a string and a
            // box of a number by value, as Compose's strong skipping compares a value of an
            // unstable type (`compose`, "Parameters That Can Be Kept").
            Some(self.runtime_function(crate::word::IDENTICAL_AT)?)
        } else if identity || kept_by_identity {
            // A kept reference, and a share compared by identity, compare their word: the
            // runtime's glue of 8-byte values, which no unit generates again.
            Some(self.runtime_function(crate::glue::IDENTITY_EQUALS)?)
        } else {
            // The runtime's own equality where the type has one (a scalar's, a function
            // type's, a `String`'s, a word's: no unit generates glue for them), and otherwise
            // the unit's equality glue, which every type has.
            match self.equality(ty)? {
                crate::glue::Glue::Runtime(function) => Some(self.runtime_function(function)?),
                crate::glue::Glue::Generated(id) => Some(id),
            }
        };
        // Bit 0: no value of the type can be part of a reference cycle (D3). Bit 3: a class.
        let mut flags: u32 = if imported_class || crate::glue::holds_reference(ty, &self.file.types)
        {
            0
        } else {
            prism_runtime::NO_CYCLE_FLAG
        };
        if class.is_some() {
            flags |= prism_runtime::CLASS_FLAG;
        }
        // The adapters of a class that overrides a member of `Any` (D15 of
        // `interfaces-and-inheritance`); bit 2: its equality entry takes any word.
        let mut adapters = Vec::new();
        if let (Some(_), false, Type::Struct { id, .. }) = (&class, imported_class, ty) {
            for member in crate::adapters::AnyMember::ALL {
                let key = prism_typed_tree::hierarchy::ANY_MEMBERS[member.position()];
                if matches!(
                    self.file.types.implementation(id, key),
                    prism_typed_tree::hierarchy::Implementation::Declared(_)
                ) {
                    adapters.push((member, self.adapter(member)?));
                    if member == crate::adapters::AnyMember::Equals {
                        flags |= prism_object::EQUALS_TAKES_WORD_FLAG;
                    }
                }
            }
        }
        let word = self.pointer.bytes() as usize;
        debug_assert_eq!(word, 8, "type descriptors are laid out for 64-bit targets");
        // A class's tables around its descriptor (D8 of `interfaces-and-inheritance`).
        let tables = if imported_class {
            None
        } else {
            self.own_class_tables(ty)
        };
        let prefix = tables.as_ref().map_or(0, |tables| tables.directory_size());
        let tables_size = tables.as_ref().map_or(0, |tables| {
            let deep = tables
                .ancestors
                .len()
                .saturating_sub(prism_object::DISPLAY_LENGTH);
            prism_object::CLASS_TABLE_OFFSET - prism_object::TABLES_OFFSET
                + 8 * tables.table.len()
                + 8 * deep
        });
        // A class below another unit's: the linker writes the size, the base of that class
        // plus the own part's (D13 of `interfaces-and-inheritance`).
        if let (Some(_), false, Type::Struct { id, .. }) = (&class, imported_class, ty) {
            if let Some(base) = self.file.types.foreign_base(id) {
                let layout = self.layouts.layout(ty).map_err(|construct| {
                    BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
                })?;
                self.sized_descriptors.push(SizedDescriptor {
                    name: pending.symbol.clone(),
                    offset: (prefix + DESCRIPTOR_SIZE_OFFSET) as u32,
                    base: format!("{}::{}", base.module, base.name),
                    size: layout.size,
                });
            }
        }
        let trace_field_table = if self.emit_trace_fields && entries.trace {
            match (&class, imported_class, ty) {
                (Some(_), false, Type::Struct { id, .. }) => self.define_class_trace_table(id)?,
                (None, false, Type::Struct { .. }) => {
                    self.define_struct_trace_table(ty, &pending.symbol)?
                }
                _ => None,
            }
        } else {
            None
        };
        if trace_field_table.is_some() {
            flags |= prism_object::FIELD_NAMES_FLAG;
        }
        let trace_fields_tail = if trace_field_table.is_some() { 8 } else { 0 };
        let mut bytes = vec![0u8; prefix + DESCRIPTOR_SIZE + tables_size + trace_fields_tail];
        {
            let descriptor = &mut bytes[prefix..prefix + DESCRIPTOR_SIZE];
            descriptor[DESCRIPTOR_SIZE_OFFSET..][..8].copy_from_slice(&size.to_le_bytes());
            descriptor[DESCRIPTOR_ALIGNMENT_OFFSET..][..4]
                .copy_from_slice(&alignment.to_le_bytes());
            descriptor[DESCRIPTOR_FLAGS_OFFSET..][..4].copy_from_slice(&flags.to_le_bytes());
            descriptor[DESCRIPTOR_NAME_LENGTH_OFFSET..][..8]
                .copy_from_slice(&(name.len() as u64).to_le_bytes());
            descriptor[DESCRIPTOR_FINGERPRINT_OFFSET..][..32].copy_from_slice(&fingerprint.0);
        }
        let mut interface_tables = Vec::new();
        if let Some(tables) = &tables {
            let directory = tables.directory_word();
            bytes[prefix + DESCRIPTOR_DIRECTORY_OFFSET..][..8]
                .copy_from_slice(&directory.to_le_bytes());
            let after = prefix + prism_object::TABLES_OFFSET;
            let depth = (tables.ancestors.len() - 1) as u32;
            bytes[after..][..4].copy_from_slice(&depth.to_le_bytes());
            bytes[after + 4..][..4].copy_from_slice(&(tables.table.len() as u32).to_le_bytes());
            for (index, ancestor) in tables.ancestors.iter().enumerate() {
                let id = self.claimed_type_id(ancestor).to_le_bytes();
                let at = if index < prism_object::DISPLAY_LENGTH {
                    prefix + prism_object::DISPLAY_OFFSET + 8 * index
                } else {
                    prefix
                        + prism_object::CLASS_TABLE_OFFSET
                        + 8 * tables.table.len()
                        + 8 * (index - prism_object::DISPLAY_LENGTH)
                };
                bytes[at..][..8].copy_from_slice(&id);
            }
            for (entry, interface) in tables.directory.iter().enumerate() {
                if let Some(interface) = interface {
                    let at = prefix - prism_object::DIRECTORY_ENTRY_SIZE * (entry + 1);
                    let value = self.claimed_type_id(interface);
                    bytes[at..][..8].copy_from_slice(&value.to_le_bytes());
                }
            }
            let class = match ty {
                Type::Struct { id, .. } => id.clone(),
                _ => unreachable!("tables are a class's"),
            };
            for (interface, members) in &tables.interface_tables {
                let table = self.define_interface_table(&class, interface, members)?;
                interface_tables.push((interface.clone(), table));
            }
        }
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(u64::from(self.pointer.bytes()));
        let at = |offset: usize| (prefix + offset) as u32;
        if let Some(drop) = drop {
            let drop = self.module.declare_func_in_data(drop, &mut description);
            description.write_function_addr(at(DESCRIPTOR_DROP_OFFSET), drop);
        }
        if let Some(trace) = trace {
            let trace = self.module.declare_func_in_data(trace, &mut description);
            description.write_function_addr(at(DESCRIPTOR_TRACE_OFFSET), trace);
        }
        if let Some(equals) = equals {
            let equals = self.module.declare_func_in_data(equals, &mut description);
            description.write_function_addr(at(DESCRIPTOR_EQUALS_OFFSET), equals);
        }
        for (member, adapter) in adapters {
            let offset = match member {
                crate::adapters::AnyMember::Equals => DESCRIPTOR_EQUALS_OFFSET,
                crate::adapters::AnyMember::HashCode => DESCRIPTOR_HASH_OFFSET,
                crate::adapters::AnyMember::ToString => DESCRIPTOR_TEXT_OFFSET,
            };
            let adapter = self.module.declare_func_in_data(adapter, &mut description);
            description.write_function_addr(at(offset), adapter);
        }
        let text = self.module.declare_data_in_data(text, &mut description);
        description.write_data_addr(at(DESCRIPTOR_NAME_OFFSET), text, 0);
        // The slot of the member that gives the list a loop over the class's objects walks
        // (D11 of `state-objects`); null for every other type.
        if let (Some(_), false, Type::Struct { id, .. }) = (&class, imported_class, ty) {
            if let Some(symbol) = crate::tables::iteration_list_symbol(&self.file.types, id) {
                let slot = self.slot(&symbol)?;
                let slot = self.module.declare_data_in_data(slot, &mut description);
                description.write_data_addr(at(DESCRIPTOR_ITERATION_OFFSET), slot, 0);
            }
        }
        if let Some(tables) = &tables {
            for (position, (_, filler)) in tables.table.iter().enumerate() {
                if let crate::tables::Filler::Slot(symbol) = filler {
                    let slot = self.slot(symbol)?;
                    let slot = self.module.declare_data_in_data(slot, &mut description);
                    description.write_data_addr(
                        at(prism_object::CLASS_TABLE_OFFSET + 8 * position),
                        slot,
                        0,
                    );
                }
            }
            for (entry, interface) in tables.directory.iter().enumerate() {
                let Some(interface) = interface else {
                    continue;
                };
                let table = interface_tables
                    .iter()
                    .find(|(known, _)| known == interface)
                    .map(|(_, table)| *table)
                    .expect("a table for each interface of the directory");
                let table = self.module.declare_data_in_data(table, &mut description);
                let offset = prefix - prism_object::DIRECTORY_ENTRY_SIZE * (entry + 1) + 8;
                description.write_data_addr(offset as u32, table, 0);
            }
        }
        if let Some(table_id) = trace_field_table {
            let table = self.module.declare_data_in_data(table_id, &mut description);
            description.write_data_addr(at(DESCRIPTOR_SIZE + tables_size), table, 0);
        }
        self.module.define_data(pending.id, &description)?;
        Ok(())
    }

    /// The descriptor of the closure `body` of the unit's file, defined on first use (D1 and
    /// D9 of `shared-function-values`): the type descriptor of its objects, then its closure
    /// table (`prism_object::closure`). The table's first word is the address of the closure's
    /// slot, written as a relocation to the imported `<closure symbol>#slot` so that a
    /// repointed slot is followed by every value built before.
    ///
    /// A closure whose captures the table's records describe names the runtime's entries: its
    /// drop entry when a capture is counted, its trace entry when one can be in a cycle, its
    /// equality entry when the closure is comparable. One that holds a value the records
    /// cannot describe names the unit's own `#drop-environment` and `#equals-environment`,
    /// direct code addresses, so that an object keeps the glue of the layout it was built
    /// with. A closure that only borrows has no entry at all.
    ///
    /// `written` is the function type of the value being built and `span` where its lambda is
    /// written: the name and the creation site of the objects the closure builds on the heap,
    /// which the leak report prints.
    pub fn descriptor(
        &mut self,
        body: BodyId,
        written: Option<&Type>,
        span: prism_ast::Span,
    ) -> Result<DataId, BackendError> {
        use prism_runtime::closure;
        if let Some(id) = self.descriptors[body.index()] {
            return Ok(id);
        }
        let symbol = self.symbol(body).to_string();
        let slot = self.slot(&symbol)?;
        let environment = self.environment_layout(body)?;
        let records = environment.records.as_ref();
        let record_count = records.map_or(0, Vec::len);
        let mut flags = prism_runtime::CLOSURE_FLAG;
        let cyclic = match records {
            Some(records) => records.iter().any(|record| {
                matches!(
                    record.kind,
                    closure::CAPTURE_OBJECT | closure::CAPTURE_FUNCTION | closure::CAPTURE_WORD
                )
            }),
            // What the records cannot describe may hold anything.
            None => true,
        };
        if !cyclic {
            flags |= prism_runtime::NO_CYCLE_FLAG;
        }
        let heap = environment.kind == EnvironmentKind::Allocated;
        let trace_field_table = if self.emit_trace_fields && heap && cyclic && records.is_some() {
            self.define_closure_trace_table(body, &symbol, &environment)?
        } else {
            None
        };
        if trace_field_table.is_some() {
            flags |= prism_object::FIELD_NAMES_FLAG;
        }
        let trace_fields_tail = if trace_field_table.is_some() { 8 } else { 0 };
        let mut bytes = vec![0u8; closure::descriptor_size(record_count) + trace_fields_tail];
        bytes[DESCRIPTOR_SIZE_OFFSET..][..8]
            .copy_from_slice(&u64::from(environment.size).to_le_bytes());
        bytes[DESCRIPTOR_ALIGNMENT_OFFSET..][..4]
            .copy_from_slice(&environment.align.max(8).to_le_bytes());
        bytes[DESCRIPTOR_FLAGS_OFFSET..][..4].copy_from_slice(&flags.to_le_bytes());
        // Populate the canonical function-type fingerprint and display name for every closure
        // descriptor (static, frame, and heap) so `is`/`as`, cast diagnostics, `toString()`, and
        // leak reports see one uniform descriptor (D1, D8 of `shared-function-values`). Prefer the
        // body's un-erased written signature (`written_signature[0]`) when present so interface
        // and generic class parameter/return identities are preserved.
        let descriptor_type = self.file.bodies[body]
            .written_signature
            .as_deref()
            .and_then(|signature| signature.first())
            .filter(|ty| matches!(ty, Type::Fn { .. }))
            .cloned();
        let function_info = match descriptor_type.as_ref().or(written) {
            Some(ty) => Some(self.function_type_info(ty)?),
            None => None,
        };
        if let Some(info) = function_info {
            bytes[DESCRIPTOR_FINGERPRINT_OFFSET..][..32].copy_from_slice(&info.fingerprint);
            bytes[DESCRIPTOR_NAME_LENGTH_OFFSET..][..8]
                .copy_from_slice(&(info.name_len as u64).to_le_bytes());
        }
        let mut table_flags = 0u32;
        if environment.kind == EnvironmentKind::Frame {
            table_flags |= closure::BORROWING;
        }
        if records.is_some() {
            table_flags |= closure::DESCRIBED;
        }
        if self.file.bodies[body].is_part {
            table_flags |= closure::PART;
        }
        let table = closure::TABLE_OFFSET;
        bytes[table + 16..][..4].copy_from_slice(&table_flags.to_le_bytes());
        bytes[table + 20..][..4].copy_from_slice(&(record_count as u32).to_le_bytes());
        for (index, record) in records.into_iter().flatten().enumerate() {
            let at = closure::CAPTURES_OFFSET + 8 * index;
            bytes[at..][..4].copy_from_slice(&record.kind.to_le_bytes());
            bytes[at + 4..][..4].copy_from_slice(&record.offset.to_le_bytes());
        }
        let id =
            self.module
                .declare_data(&descriptor_symbol(&symbol), Linkage::Local, false, false)?;
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(8);
        let slot_global = self.module.declare_data_in_data(slot, &mut description);
        description.write_data_addr(closure::SLOT_OFFSET as u32, slot_global, 0);
        if let Some(info) = function_info {
            let text = self
                .module
                .declare_data_in_data(info.name_data, &mut description);
            description.write_data_addr(DESCRIPTOR_NAME_OFFSET as u32, text, 0);
        }
        if heap {
            let site = self.caller_location(span.line, span.column)?;
            let site = self.module.declare_data_in_data(site, &mut description);
            description.write_data_addr(table as u32 + 8, site, 0);
        }
        let comparable = environment.captures.is_empty()
            || is_comparable_environment(&environment, &self.file.types);
        let (drop, trace, equals) = match records {
            Some(_) => (
                match environment.counts() {
                    true => Some(self.runtime_function("prism_rt_closure_drop")?),
                    false => None,
                },
                match cyclic {
                    true => Some(self.runtime_function("prism_rt_closure_trace")?),
                    false => None,
                },
                match comparable {
                    true => Some(self.runtime_function("prism_rt_closure_equals")?),
                    false => None,
                },
            ),
            None => (
                match environment.needs_drop {
                    true => Some(self.environment_drop(body)?),
                    false => None,
                },
                None,
                match comparable {
                    true => Some(self.environment_equality(body)?),
                    false => None,
                },
            ),
        };
        let hash = Some(self.runtime_function("prism_rt_closure_hash")?);
        let text = Some(self.runtime_function("prism_rt_closure_text")?);
        for (entry, offset) in [
            (drop, DESCRIPTOR_DROP_OFFSET),
            (trace, DESCRIPTOR_TRACE_OFFSET),
            (equals, DESCRIPTOR_EQUALS_OFFSET),
            (hash, DESCRIPTOR_HASH_OFFSET),
            (text, DESCRIPTOR_TEXT_OFFSET),
        ] {
            if let Some(entry) = entry {
                let entry = self.module.declare_func_in_data(entry, &mut description);
                description.write_function_addr(offset as u32, entry);
            }
        }
        if let Some(table_id) = trace_field_table {
            let table = self.module.declare_data_in_data(table_id, &mut description);
            description.write_data_addr(closure::descriptor_size(record_count) as u32, table, 0);
        }
        self.module.define_data(id, &description)?;
        self.descriptors[body.index()] = Some(id);
        Ok(id)
    }

    /// Static read-only UTF-8 bytes of a field or capture name, deduplicated per unit.
    fn field_name_data(&mut self, name: &str) -> Result<DataId, BackendError> {
        if let Some(&id) = self.field_name_data.get(name) {
            return Ok(id);
        }
        let index = self.field_name_data.len();
        let symbol = format!("{}#field_name#{}", self.name, index);
        let id = self.define_bytes(&symbol, name.as_bytes())?;
        self.field_name_data.insert(name.to_string(), id);
        Ok(id)
    }

    /// Maps a traced field type to its `TraceField` slot kind and optional `sub_trace` glue
    /// function, matching `glue.rs::trace_value` exactly. Returns `None` when `ty` holds no
    /// traced reference.
    fn trace_slot_for_type(
        &mut self,
        ty: &Type,
        is_class_property: bool,
    ) -> Result<Option<(u32, Option<FuncId>)>, BackendError> {
        if !crate::glue::needs_trace(ty, &self.file.types) {
            return Ok(None);
        }
        let result = match ty {
            Type::Rc(_) | Type::WordArray => (prism_object::TRACE_SLOT_POINTER, None),
            Type::Fn { .. } => (
                if is_class_property {
                    prism_object::TRACE_SLOT_POINTER
                } else {
                    prism_object::TRACE_SLOT_FUNCTION_OUTSIDE
                },
                None,
            ),
            ty if ty.is_word() => (prism_object::TRACE_SLOT_WORD, None),
            Type::Nullable(inner) if crate::representation::is_pointer(inner) => {
                match inner.as_ref() {
                    Type::Rc(_) | Type::WordArray => (prism_object::TRACE_SLOT_POINTER, None),
                    Type::Fn { .. } => (
                        if is_class_property {
                            prism_object::TRACE_SLOT_POINTER
                        } else {
                            prism_object::TRACE_SLOT_FUNCTION_OUTSIDE
                        },
                        None,
                    ),
                    _ => {
                        let sub = match self.glue(GlueKind::Trace, ty)? {
                            Some(crate::glue::Glue::Generated(id)) => Some(id),
                            _ => None,
                        };
                        (prism_object::TRACE_SLOT_GLUE, sub)
                    }
                }
            }
            _ => {
                let sub = match self.glue(GlueKind::Trace, ty)? {
                    Some(crate::glue::Glue::Generated(id)) => Some(id),
                    _ => None,
                };
                (prism_object::TRACE_SLOT_GLUE, sub)
            }
        };
        Ok(Some(result))
    }

    /// Emits a `TraceFieldTable` data object under `symbol` with optional `super_trace_slot`
    /// relocation and `fields` records.
    fn emit_trace_field_table(
        &mut self,
        symbol: &str,
        super_trace_slot: Option<DataId>,
        fields: &[(String, u32, u32, Option<FuncId>)],
    ) -> Result<DataId, BackendError> {
        let header = prism_object::TRACE_FIELD_TABLE_HEADER_SIZE;
        let rec_size = prism_object::TRACE_FIELD_SIZE;
        let mut bytes = vec![0u8; header + rec_size * fields.len()];
        bytes[prism_object::TRACE_FIELD_TABLE_FIELD_COUNT_OFFSET..][..4]
            .copy_from_slice(&(fields.len() as u32).to_le_bytes());
        for (i, (name, offset, flags, _)) in fields.iter().enumerate() {
            let at = header + rec_size * i;
            bytes[at + 8..][..8].copy_from_slice(&(name.len() as u64).to_le_bytes());
            bytes[at + 16..][..4].copy_from_slice(&offset.to_le_bytes());
            bytes[at + 20..][..4].copy_from_slice(&flags.to_le_bytes());
        }
        let id = self
            .module
            .declare_data(symbol, Linkage::Local, false, false)?;
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(8);
        if let Some(slot_id) = super_trace_slot {
            let slot_ref = self.module.declare_data_in_data(slot_id, &mut description);
            description.write_data_addr(
                prism_object::TRACE_FIELD_TABLE_SUPER_TRACE_SLOT_OFFSET as u32,
                slot_ref,
                0,
            );
        }
        for (i, (name, _, _, sub_trace)) in fields.iter().enumerate() {
            let at = header + rec_size * i;
            if !name.is_empty() {
                let name_id = self.field_name_data(name)?;
                let name_ref = self.module.declare_data_in_data(name_id, &mut description);
                description.write_data_addr(at as u32, name_ref, 0);
            }
            if let Some(func_id) = *sub_trace {
                let func_ref = self.module.declare_func_in_data(func_id, &mut description);
                description.write_function_addr((at + 24) as u32, func_ref);
            }
        }
        self.module.define_data(id, &description)?;
        Ok(id)
    }

    /// Emits (once per class) the `TraceFieldTable` of a class declared in this file, collecting
    /// all traced fields across its same-unit superclass chain and linking to its foreign base
    /// class if any (D4 of `cycle-reports`).
    fn define_class_trace_table(&mut self, id: &NominalId) -> Result<Option<DataId>, BackendError> {
        if let Some(&cached) = self.class_trace_tables.get(id) {
            return Ok(cached);
        }
        // Walk same-unit ancestors outermost-first.
        let mut chain = Vec::new();
        let mut current = Some(id.clone());
        while let Some(class_id) = current {
            if self.file.types.is_imported_class(&class_id) {
                break;
            }
            chain.push(class_id.clone());
            current = self.file.types.superclass(&class_id).cloned();
        }
        chain.reverse();
        let foreign_base = self.file.types.foreign_base(id);

        let mut specs: Vec<(String, u32, u32, Option<FuncId>)> = Vec::new();
        for ancestor in &chain {
            let layout = self
                .layouts
                .layout(&Type::plain_struct(ancestor.clone()))
                .map_err(|construct| {
                    BackendError::new(format!(
                        "no layout for {}::{}: {}",
                        ancestor.module,
                        ancestor.name,
                        construct.description()
                    ))
                })?;
            let Shape::Struct { fields } = &layout.shape else {
                continue;
            };
            let fields = fields.clone();
            let weak_candidates = self
                .file
                .types
                .class(ancestor)
                .map(|c| c.weak_candidates.clone())
                .unwrap_or_default();
            for (index, field) in fields.iter().enumerate() {
                if self.file.types.is_weak_property(ancestor, index) {
                    continue;
                }
                if let Some((slot_kind, sub_trace)) = self.trace_slot_for_type(&field.ty, true)? {
                    let mut flags = slot_kind;
                    if weak_candidates.get(index).copied().unwrap_or(false) {
                        flags |= prism_object::TRACE_FIELD_NULLABLE_REF;
                    }
                    let display = display_field_name(&field.name).to_string();
                    specs.push((display, field.offset, flags, sub_trace));
                }
            }
        }

        if specs.is_empty() && foreign_base.is_none() {
            self.class_trace_tables.insert(id.clone(), None);
            return Ok(None);
        }
        let super_trace_slot = match &foreign_base {
            Some(base) => {
                let sym = crate::glue::class_glue_symbol(base, GlueKind::Trace);
                Some(self.slot(&sym)?)
            }
            None => None,
        };
        let table_symbol = format!("{}#trace_fields({}::{})", self.name, id.module, id.name);
        let data_id = self.emit_trace_field_table(&table_symbol, super_trace_slot, &specs)?;
        self.trace_tables.push(TraceTableRecord {
            class: format!("{}::{}", id.module, id.name),
            name: table_symbol,
            base: foreign_base.map(|b| format!("{}::{}", b.module, b.name)),
        });
        self.class_trace_tables.insert(id.clone(), Some(data_id));
        Ok(Some(data_id))
    }

    /// Emits the `TraceFieldTable` of a non-class struct descriptor (`Rc<Struct>`).
    fn define_struct_trace_table(
        &mut self,
        ty: &Type,
        descriptor_symbol: &str,
    ) -> Result<Option<DataId>, BackendError> {
        let layout = self.layouts.layout(ty).map_err(|construct| {
            BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
        })?;
        let Shape::Struct { fields } = &layout.shape else {
            return Ok(None);
        };
        let fields = fields.clone();
        let mut specs: Vec<(String, u32, u32, Option<FuncId>)> = Vec::new();
        for field in &fields {
            if let Some((slot_kind, sub_trace)) = self.trace_slot_for_type(&field.ty, false)? {
                let display = display_field_name(&field.name).to_string();
                specs.push((display, field.offset, slot_kind, sub_trace));
            }
        }
        if specs.is_empty() {
            return Ok(None);
        }
        let table_symbol = format!("{}#trace_fields", descriptor_symbol);
        let data_id = self.emit_trace_field_table(&table_symbol, None, &specs)?;
        Ok(Some(data_id))
    }

    /// Emits the `TraceFieldTable` of a described heap closure, matching `prism_rt_closure_trace`
    /// capture-for-capture and marking `this`-captures with [`prism_object::TRACE_FIELD_THIS_CAPTURE`].
    fn define_closure_trace_table(
        &mut self,
        body: BodyId,
        closure_symbol: &str,
        environment: &EnvironmentLayout,
    ) -> Result<Option<DataId>, BackendError> {
        use prism_runtime::closure;
        let Some(records) = environment.records.as_ref() else {
            return Ok(None);
        };
        let mir_body = &self.file.bodies[body];
        let mut specs: Vec<(String, u32, u32, Option<FuncId>)> = Vec::new();
        for record in records {
            let slot_kind = match record.kind {
                closure::CAPTURE_STRING | closure::CAPTURE_OBJECT | closure::CAPTURE_FUNCTION => {
                    prism_object::TRACE_SLOT_POINTER
                }
                closure::CAPTURE_WORD => prism_object::TRACE_SLOT_WORD,
                _ => continue,
            };
            let raw_name = environment
                .captures
                .iter()
                .position(|c| c.offset == record.offset)
                .and_then(|index| {
                    let local = prism_mir::LocalId((mir_body.argument_count + 1 + index) as u32);
                    mir_body.locals[local].name.as_deref()
                })
                .unwrap_or("");
            let display = display_field_name(raw_name);
            let mut flags = slot_kind;
            if display == "this" {
                flags |= prism_object::TRACE_FIELD_THIS_CAPTURE;
            }
            specs.push((display.to_string(), record.offset, flags, None));
        }
        if specs.is_empty() {
            return Ok(None);
        }
        let table_symbol = format!("{}#trace_fields", closure_symbol);
        let data_id = self.emit_trace_field_table(&table_symbol, None, &specs)?;
        Ok(Some(data_id))
    }

    /// Cached canonical display name and 32-byte fingerprint for a function type (D1, D8 of
    /// `shared-function-values`). Keyed by the unwrapped MIR type so repeated closures of the
    /// same type pay one hash-table lookup.
    fn function_type_info(&mut self, ty: &Type) -> Result<FunctionTypeInfo, BackendError> {
        let unwrapped = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        if let Some(&info) = self.function_types.get(unwrapped) {
            return Ok(info);
        }
        let canonical = canonical_function_type(unwrapped);
        let fingerprint = self.fingerprints.function_type_fingerprint(&canonical).0;
        let name = self.file.types.written_classes(&canonical).to_string();
        let name_len = name.len();
        let name_data = self.text(&name)?;
        let info = FunctionTypeInfo {
            name_data,
            name_len,
            fingerprint,
            fingerprint_data: None,
        };
        self.function_types.insert(unwrapped.clone(), info);
        Ok(info)
    }

    /// A read-only 32-byte data object holding the canonical fingerprint of function type `ty`,
    /// defined once per distinct function type in this unit, for `prism_rt_word_is_function`.
    pub fn function_fingerprint_data(&mut self, ty: &Type) -> Result<DataId, BackendError> {
        let unwrapped = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        let info = self.function_type_info(unwrapped)?;
        if let Some(id) = info.fingerprint_data {
            return Ok(id);
        }
        let index = self.function_fingerprints;
        self.function_fingerprints += 1;
        let symbol = format!("{}#fn-fp-{}", self.name, index);
        let id = self.define_bytes(&symbol, &info.fingerprint)?;
        if let Some(entry) = self.function_types.get_mut(unwrapped) {
            entry.fingerprint_data = Some(id);
        }
        Ok(id)
    }

    /// The static object of the closure `body`, which captures nothing, `<closure
    /// symbol>#object`, defined on first use (D2 of `shared-function-values`): a header whose
    /// count word has the static bit and whose descriptor word is the address of the closure's
    /// descriptor, then one unused word, so that the object's reference, its address plus the
    /// header's size, lies in the object. It is writable, since a count taken on it writes its
    /// count word, and aligned as every object is.
    pub fn closure_object(
        &mut self,
        body: BodyId,
        written: Option<&Type>,
        span: prism_ast::Span,
    ) -> Result<DataId, BackendError> {
        if let Some(id) = self.closure_objects[body.index()] {
            return Ok(id);
        }
        let descriptor = self.descriptor(body, written, span)?;
        let name = format!("{}#object", self.symbol(body));
        let id = self
            .module
            .declare_data(&name, Linkage::Local, true, false)?;
        let mut bytes = vec![0u8; prism_runtime::HEADER_SIZE + 8];
        bytes[..8].copy_from_slice(&prism_runtime::STATIC_COUNT_WORD.to_le_bytes());
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(prism_runtime::OBJECT_ALIGNMENT as u64);
        let descriptor = self
            .module
            .declare_data_in_data(descriptor, &mut description);
        description.write_data_addr(8, descriptor, 0);
        self.module.define_data(id, &description)?;
        self.closure_objects[body.index()] = Some(id);
        Ok(id)
    }

    /// The generated accessor of the top-level `val` `path` of type `ty` (D18): it returns the
    /// address of the value's storage, running the initializer through its slot on the first
    /// call, a null pointer when called again while the initializer runs, and 1 after the
    /// allocation check dropped the value (D13 of `drop-and-clone-hooks`). A value in memory
    /// is built in place: the storage's address is the initializer's result address (D17 of
    /// `codegen-aggregates`). A value that owns storage is never dropped, but registered with the
    /// runtime with its drop glue once initialized, so the allocation check can release it before
    /// it reports what is still live (D12 and D13 of `runtime-strings-and-drops`).
    fn accessor(
        &mut self,
        path: &DeclarationPath,
        ty: &Type,
        written: Option<&Type>,
        builder_context: &mut FunctionBuilderContext,
    ) -> Result<LoweredFunction, BackendError> {
        let layout = self.layouts.layout(ty).map_err(|construct| {
            BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
        })?;
        let storage = self.import_storage(&storage_symbol(path))?;
        let state = self.import_storage(&state_symbol(path))?;
        let type_fingerprint = self.fingerprints.fingerprint(ty);
        self.values.push(ValueRecord {
            symbol: function_symbol(path),
            size: layout.storage_size(),
            align: layout.align,
            type_fingerprint,
        });
        let contract = accessor_contract(written.unwrap_or(ty), &mut self.fingerprints);
        let initializer = self.slot(&initializer_symbol(path))?;
        let symbol = accessor_symbol(path);
        let mut accessor_signature = ir::Signature::new(self.call_conv);
        accessor_signature.returns.push(AbiParam::new(self.pointer));
        let id = self.declare_function(&symbol, &accessor_signature)?;
        let mut function =
            Function::with_name_signature(UserFuncName::user(0, id.as_u32()), accessor_signature);
        let value_representation = representation(ty, self.pointer);
        let drop_glue = self.glue(GlueKind::Drop, ty)?;
        let register = match drop_glue {
            Some(_) => Some(self.runtime_function("prism_rt_register_top_level_value")?),
            None => None,
        };
        let begin_program = self.runtime_function("prism_compose_begin_program")?;
        let end_program = self.runtime_function("prism_compose_end_program")?;
        {
            let pointer = self.pointer;
            let mut builder = FunctionBuilder::new(&mut function, builder_context);
            let flags = MemFlagsData::trusted();
            let entry = builder.create_block();
            let not_initialized = builder.create_block();
            let reentered = builder.create_block();
            let initialize = builder.create_block();
            let done = builder.create_block();
            builder.set_cold_block(reentered);
            builder.set_cold_block(initialize);

            builder.switch_to_block(entry);
            let storage_address = data_address(&mut builder, storage, pointer);
            let state_address = data_address(&mut builder, state, pointer);
            let current = builder.ins().load(types::I8, flags, state_address, 0);
            let initialized = builder
                .ins()
                .icmp_imm_s(IntCC::Equal, current, state::INITIALIZED);
            builder
                .ins()
                .brif(initialized, done, &[], not_initialized, &[]);

            // Initializing, or dropped by the allocation check: the reader raises the error.
            builder.switch_to_block(not_initialized);
            let uninitialized =
                builder
                    .ins()
                    .icmp_imm_s(IntCC::Equal, current, state::UNINITIALIZED);
            builder
                .ins()
                .brif(uninitialized, initialize, &[], reentered, &[]);

            // 0 while the initializer runs, 1 once the allocation check dropped the value: never
            // an address.
            builder.switch_to_block(reentered);
            let dropped = builder
                .ins()
                .icmp_imm_s(IntCC::Equal, current, state::DROPPED);
            let unavailable = builder.ins().uextend(pointer, dropped);
            builder.ins().return_(&[unavailable]);

            builder.switch_to_block(initialize);
            let marker = builder.ins().iconst(types::I8, state::INITIALIZING);
            builder.ins().store(flags, marker, state_address, 0);
            // The initializer is program code: the states it creates belong to the program,
            // even when it first runs during a pass (D11 of `state-handles`, D6 of
            // `library-state`). The runtime opens that scope only once compose is in use, and
            // says whether it did.
            let begin_program = self
                .module
                .declare_func_in_func(begin_program, builder.func);
            let begin_call = builder.ins().call(begin_program, &[]);
            let pushed = builder.inst_results(begin_call)[0];
            let slot_address = data_address(&mut builder, initializer, pointer);
            let target = builder.ins().load(pointer, flags, slot_address, 0);
            let results = {
                // The initializer is called through the protected call, the shape a `try`
                // takes (D10 and D22 of `error-unwinding`): when it raised, the program-code
                // window ends, the value stays uninitialized, so that the next read runs the
                // initializer again, and the error is raised again in the reader.
                let float = matches!(
                    value_representation,
                    Some(Representation::Scalar(machine)) if machine.is_float()
                );
                let (word, result) = if float {
                    let (word, address) = crate::errors::protected_call_through_memory(
                        &mut builder,
                        self,
                        target,
                        &[],
                    )?;
                    (word, Some(address))
                } else {
                    let argument = match value_representation {
                        Some(Representation::Memory) => storage_address,
                        _ => builder.ins().iconst(pointer, 0),
                    };
                    let (word, result) =
                        crate::errors::protected_call(&mut builder, self, target, &[argument])?;
                    (word, Some(result))
                };
                let failed = builder.create_block();
                let succeeded = builder.create_block();
                builder.set_cold_block(failed);
                builder.ins().brif(word, failed, &[], succeeded, &[]);
                builder.switch_to_block(failed);
                let end = self.module.declare_func_in_func(end_program, builder.func);
                builder.ins().call(end, &[pushed]);
                let marker = builder.ins().iconst(types::I8, state::UNINITIALIZED);
                builder.ins().store(flags, marker, state_address, 0);
                crate::errors::unwind(&mut builder, self, word)?;
                builder.switch_to_block(succeeded);
                match (value_representation, result) {
                    (Some(Representation::Scalar(machine)), Some(result)) if float => {
                        vec![builder.ins().load(machine, flags, result, 16)]
                    }
                    (Some(Representation::Scalar(machine)), Some(result)) => {
                        vec![if machine.bits() < 64 {
                            builder.ins().ireduce(machine, result)
                        } else {
                            result
                        }]
                    }
                    _ => Vec::new(),
                }
            };
            if let (Some(Representation::Scalar(_)), Some(value)) =
                (value_representation, results.first())
            {
                builder.ins().store(flags, *value, storage_address, 0);
            }
            if let (Some(glue), Some(register)) = (drop_glue, register) {
                let glue = self.glue_reference(glue, builder.func)?;
                let glue_address = builder.ins().func_addr(pointer, glue);
                let register = self.module.declare_func_in_func(register, builder.func);
                builder
                    .ins()
                    .call(register, &[storage_address, glue_address, state_address]);
            }
            let end_program = self.module.declare_func_in_func(end_program, builder.func);
            builder.ins().call(end_program, &[pushed]);
            let marker = builder.ins().iconst(types::I8, state::INITIALIZED);
            builder.ins().store(flags, marker, state_address, 0);
            builder.ins().jump(done, &[]);

            builder.switch_to_block(done);
            builder.ins().return_(&[storage_address]);
            builder.seal_all_blocks();
            builder.finalize(self.module.target_config());
        }
        Ok(LoweredFunction {
            symbol,
            id,
            function,
            contract: Some(contract),
        })
    }
}

/// The address of the data object `id` in the function being built.
pub(crate) fn data_address(
    builder: &mut FunctionBuilder,
    id: DataId,
    pointer: ir::Type,
) -> ir::Value {
    let global = data_global(builder.func, id);
    builder.ins().symbol_value(pointer, global)
}

/// The global value of the data object `id` in `function`. The reference is never colocated:
/// the JIT does not promise that code and data are within reach of a PC-relative address, so
/// every data address is absolute (or, on x86-64, loaded from a GOT).
pub(crate) fn data_global(function: &mut Function, id: DataId) -> ir::GlobalValue {
    let name = function.declare_imported_user_function(ir::UserExternalName {
        namespace: 1,
        index: id.as_u32(),
    });
    function.create_global_value(ir::GlobalValueData::Symbol {
        name: ir::ExternalName::user(name),
        offset: ir::immediates::Imm64::new(0),
        colocated: false,
        tls: false,
    })
}

/// Canonicalizes a function type for runtime type tests (`is`/`as`) and `toString()` (D1, D8 of
/// `shared-function-values`): normalizes parameter kinds (`Plain` vs `Escaping`) to `Plain` and
/// clears `receiver` (`A.(B) -> C` and `(A, B) -> C` share one runtime representation).
fn canonical_function_type(ty: &Type) -> Type {
    match ty {
        Type::Nullable(inner) => Type::Nullable(Box::new(canonical_function_type(inner))),
        Type::Reference { mutable, inner } => Type::Reference {
            mutable: *mutable,
            inner: Box::new(canonical_function_type(inner)),
        },
        Type::Heap(inner) => Type::Heap(Box::new(canonical_function_type(inner))),
        Type::Rc(inner) => Type::Rc(Box::new(canonical_function_type(inner))),
        Type::Struct { id, arguments } => Type::Struct {
            id: id.clone(),
            arguments: arguments.iter().map(canonical_function_type).collect(),
        },
        Type::Enum { id, arguments } => Type::Enum {
            id: id.clone(),
            arguments: arguments.iter().map(canonical_function_type).collect(),
        },
        Type::Class { id, arguments } => Type::Class {
            id: id.clone(),
            arguments: arguments.iter().map(canonical_function_type).collect(),
        },
        Type::Interface { id, arguments } => Type::Interface {
            id: id.clone(),
            arguments: arguments.iter().map(canonical_function_type).collect(),
        },
        Type::Fn {
            is_compose,
            params,
            ret,
            ..
        } => Type::Fn {
            is_compose: *is_compose,
            receiver: false,
            params: params.iter().map(canonical_function_type).collect(),
            ret: Box::new(canonical_function_type(ret)),
        },
        other => other.clone(),
    }
}
